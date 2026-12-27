#!/bin/sh
launcher="$(/usr/bin/dirname "$0")/../verification/launch.sh"
answers=.chrono-harness/template-answers.yml
branch=integration/template-promotion
template=chrono-harness/chrono-harness-template

# A copied workflow can receive a push before the first local setup.
case ${GITHUB_EVENT_NAME:-} in
    push) destination=${GITHUB_REF:-} ;;
    pull_request) destination=refs/heads/${GITHUB_BASE_REF:-} ;;
    *) destination= ;;
esac
if [ "${GITHUB_ACTIONS:-}" = true ] && [ "$destination" = "refs/heads/$branch" ]; then
    grep -Fxq "repository: \"${GITHUB_REPOSITORY:?missing repository}\"" "$answers" || {
        echo 'Run harness-setup and commit the host binding before using this branch.' >&2
        exit 1
    }
fi

# prepare-template binds the new host before --installed generates its workflow.
# Only the template's own initial registration transfers to the new owner.
bind_template_branches() {
    config=.chrono-harness/ci/github.json
    # An already bound checkout owns every branch it selects, including a namesake.
    git grep -q "^repository: \"$template\"$" HEAD -- "$answers" || {
        result=$?
        [ "$result" = 1 ] && return 0
        return "$result"
    }
    owner=$(jq -er '.repository | select(type == "string" and test("^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$"))' .chrono-harness/pr.json) || return $?
    origin=$(git remote get-url origin) || return $?
    case ${origin%.git} in
        "https://github.com/$owner"|"git@github.com:$owner"|"ssh://git@github.com/$owner") ;;
        *) echo 'Template binding differs from origin. Run harness-setup.' >&2; return 1 ;;
    esac
    # Actions binds pr.json only. Local setup also migrates the tracked answers.
    if [ "${GITHUB_ACTIONS:-}" = true ]; then
        [ "$owner" = "${GITHUB_REPOSITORY:-}" ] || {
            echo 'Template binding differs from the Actions repository.' >&2
            return 1
        }
        git diff --quiet HEAD -- "$answers" || {
            result=$?
            echo 'Could not verify unchanged template answers in Actions.' >&2
            return "$result"
        }
        return 0
    fi
    grep -Fxq "repository: \"$owner\"" "$answers" || {
        echo 'Template answers differ from the bound host.' >&2
        return 1
    }
    [ "$owner" != "$template" ] || return 0
    [ ! -L "$config" ] && [ -f "$config" ] || return 1
    staged=$(mktemp "$config.XXXXXXXX") || return $?
    if jq -e --arg template "$template" --arg branch "$branch" '
        def bind: if . == ["dev", "main", $branch, ":default"] then . - [$branch] else . end;
        if .template_branch_binding.template_repository != $template then
            error("unexpected template repository")
        else
            (.collection.push_branches, .collection.pull_request_branches) |= bind |
            if .full_contexts.worktree_origin.promotions.main == $branch then
                del(.full_contexts.worktree_origin.promotions.main) |
                if .full_contexts.worktree_origin.promotions == {} then
                    del(.full_contexts.worktree_origin.promotions)
                else . end
            else . end
        end
    ' "$config" >"$staged"; then
        if cmp -s "$staged" "$config"; then
            rm -f "$staged"
            return 0
        fi
        if git diff --quiet HEAD -- "$config" && mv "$staged" "$config"; then
            return 0
        fi
        echo 'Preserve local CI edits before binding the template.' >&2
    fi
    rm -f "$staged"
    return 1
}

if [ "$#" -eq 1 ] && [ "$1" = --installed ]; then
    bind_template_branches || exit $?
fi
case "${GITHUB_ACTIONS:-}:$#:${1:-}" in
    true:0:|true:1:--install) ;;
    *) exec /bin/sh "$launcher" ci-bootstrap "$0" "$@" ;;
esac

# Resolve the same selection as local setup before binding registered tools.
github_path=${GITHUB_PATH:?missing Actions path file}
bootstrap_paths=$(mktemp "${RUNNER_TEMP:?missing Actions temporary directory}/template-bootstrap-paths.XXXXXXXX") || exit $?
trap 'rm -f -- "$bootstrap_paths"' EXIT
install_tools() {
    installer=.chrono-harness/install-tools.sh
    if command -v mise >/dev/null; then
        mise trust || exit $?
        /bin/sh "$installer" || exit $?
    else
        GITHUB_PATH=$bootstrap_paths /bin/sh "$launcher" chrono-host-bootstrap ci-hosted-delegate-v1 "$installer" || exit $?
        # Only pass on the verified mise directory. Binding supplies the registered bin path.
        IFS= read -r mise_directory < "$bootstrap_paths" || exit $?
        PATH=$mise_directory:$PATH
        export PATH
        printf '%s\n' "$mise_directory" > "$bootstrap_paths" || exit $?
    fi
}

if [ "${1:-}" = --install ]; then
    install_tools
    cat "$bootstrap_paths" >> "$github_path"
    exit $?
fi

# Dispatch can run against a different candidate. It keeps the original single step.
unset GH_TOKEN
case ${GITHUB_EVENT_NAME:-} in
    push|pull_request) ;;
    *) install_tools ;;
esac
GITHUB_PATH=$bootstrap_paths /bin/sh "$launcher" ci-bootstrap "$0" || exit $?
if [ -x .chrono-harness/bin/verus ]; then
    mise install rust || exit $?
fi
cat "$bootstrap_paths" >> "$github_path"
