# Trureturing Truth publisher

The [content repository](https://github.com/the-omega-institute/trureturing) supplies the selected source commit, report modules, Scribe resources and pinned native programs. Run `.github/scripts/truth_release/build.sh` from the content checkout with the release asset directory as its argument. The publisher reads its own Git HEAD for the producer commit. The protected workflow owns OCI authentication, attestations and the public mirror.

The two public assets are the Truth archive and its publication record. Pages reads the structured graph, matches declarations to the raw report and checks the five manifest entries. The snapshot keeps the required `dag_md_sha256` field as the SHA-256 of zero bytes. There is no Markdown output.

Set `TRUTH_RELEASE_NATIVE_EXPORTER` to the pinned Rust exporter for the graph, topology, documents, declaration export, Blueprint reuse, snapshot and bundle. Set `TRUTH_RELEASE_NATIVE_CLOSURE` and `TRUTH_RELEASE_NATIVE_ASSEMBLER` to the selected Lean deposit binary. A missing exporter or closure reader stops issuance.

### Scribe cache contract

Use a stable content checkout and Rust 1.95.0 from the exporter setup. The [build entry](.github/scripts/truth_release/build.sh) restores the issuer and compiles the dependency-free [driver](tools/truth-build/src/main.rs). The report runs before the required source profile check. Without a nonempty `TRUTH_RELEASE_SCRIBE_CACHE`, Make receives no cache identity or receipt path.

For cache use, the selected paths must be clean. Git must return matching complete records in its line and NUL formats. Only the original line records followed by the SDK version line go to `git hash-object --stdin`. Failures stop before Make. After a successful pack, issuance and local preparation, a nonempty receipt in the current temporary directory permits `scribe_cache_ready=true` on `GITHUB_OUTPUT`. The caller controls verification and remote saves. A later failure can leave a local pack, with no save signal.

The registered strict Verus check covers the production transitions and byte checks. Process execution, Git and SDK observations, file I/O and the Scribe writer remain external. Run the driver tests with `cargo +1.95.0 test --offline --locked --manifest-path tools/truth-build/Cargo.toml` and a private `CARGO_TARGET_DIR`.

The C# command and publication scripts come from [trureturing-tools at 0e56e6f](https://github.com/the-omega-institute/trureturing-tools/tree/0e56e6f036766abb85218fbe74b00b111200ee5e) under [LICENSE](LICENSE). The host runs `truth-release` to issue the bundle, `publish.py prepare` to package the assets and `publish.py oci` to publish them. New release manifests identify `the-omega-institute/trureturing-harness-truth` and its checked-out commit. Keep the managed and native writers pinned together.

The publisher references the Scribe project in a separate checkout under `scribe/`. That project supplies the Engine and Truth dependencies. The host pins the same Scribe revision for the managed projects and the native exporter. For a fresh local checkout, run the following commands from the publisher root.

```sh
git init scribe
git -C scribe fetch --depth 1 https://github.com/the-omega-institute/trureturing-harness-scribe.git 391b9093ccac687d0f720619e55a4fb026e0c6db
git -C scribe checkout --detach FETCH_HEAD
dotnet restore --locked-mode tools/StrataLint.Cli/StrataLint.Cli.csproj
dotnet build --no-restore -c Release tools/StrataLint.Cli/StrataLint.Cli.csproj
```

For the report suite, use Python 3.11 or later with the host's pinned Inspector directory on `PYTHONPATH` and the Lean deposit executable in `TRUTH_RELEASE_NATIVE_ASSEMBLER`. Run `python3 -B .github/scripts/truth_release/test_report.py`.

## Chrono Harness setup

For several repositories, choose a Worktree installer and pinned worker that support `--scope`. On a trusted primary, run `CHRONO_WORKTREE_SCOPE=/absolute/scope.json mise run harness-setup`. Keep the file local and under your control. With no selection a fresh installation maintains this clone alone.

Start with `{"schema":"chrono-worktree-scope/v1","roots":["/work/projects"],"owners":[]}` and replace the example directory. This records inventory only. To authorize maintenance, [register trusted primary checkouts](https://github.com/chrono-harness/chrono-harness-worktree#readme) and include their linked checkout locations. Review `maintenance_scope`, errors and each owner's original receipt. Uninstall before changing the scope or returning to single-clone maintenance.

[简体中文](README.zh-CN.md)

Choose **Use this template → Create a new repository** on GitHub, clone your new repository and install mise. From the repository root, run:

```sh
mise trust
mise run harness-setup
```

Setup installs a user timer on local primary checkouts. Every two hours, Worktree checks managed checkouts. Once a checkout has been idle for six hours and meets the other safety conditions, Worktree preserves changes on a local `retained/` branch before removing it. CI and linked checkouts skip installation.

Use `CHRONO_WORKTREE_TIMER=off mise run harness-setup` to skip timer installation. To stop an existing timer, run `mise exec -- chrono-worktree host-maintenance-uninstall --host-root . --label-prefix chrono.worktree` from the primary checkout. Keep the variable set on subsequent setup runs.

When setup needs GitHub release metadata, it uses the supplied CI credentials or your existing `gh` login for github.com. Check it with `gh auth status --hostname github.com`. Without credentials, public queries share GitHub's anonymous rate limit. Keep tokens out of template answers and version files.

Setup reads the GitHub repository and default branch from `origin`. Run `mise current` to see the installed tools. Open `AGENTS.md` or `CLAUDE.md` for this project's working instructions. The project starts in English. You can [switch the generated guides and GitHub forms to Simplified Chinese](.chrono-harness/TEMPLATE.md#language).

The template's `main` branch pins each component to a specific stable release. Its `dev` branch installs previews. Setup verifies the SHA-256 for your platform. You can also save a different channel or an exact version per tool. [Version selection](.chrono-harness/TEMPLATE.md#tool-versions) · [Component release roadmap](https://github.com/chrono-harness/chrono-harness-main/issues/15)

A host can use a default branch such as `trunk`. The initial push reads the default branch from the GitHub event. Local setup generates case-sensitive branch filters for that branch, `dev` and `main`. On a new repository, start the registered worktree from the parentless default-branch commit and submit the generated workflow and host answers in its first pull request. Rerun setup after renaming the default branch. Pull requests check their merge commit. Landed pushes check the event's before and after commits.

When adding your first source file, register its path, owner and affected checks in [FILEMAP.json](.chrono-harness/FILEMAP.json). Follow the example of `.chrono-harness/verification/template_setup.rs` in the [file registration guide](.chrono-harness/TEMPLATE.md#project-files).

GitHub Actions dependencies receive daily update checks. [Configure Dependabot](.chrono-harness/TEMPLATE.md#dependency-updates)

All components are selected by default. See the [template guide](.chrono-harness/TEMPLATE.md) for installation, local rules and the issue roadmap. Existing projects can use the [Copier template](https://github.com/chrono-harness/chrono-harness-copier). [Component index](https://github.com/chrono-harness/chrono-harness-main)

Template maintainers update affected requirements in feature PRs. Find dependencies and release records by stable ID in the [product specification](spec/catalog.json) and [version policy](https://github.com/chrono-harness/chrono-harness-main/blob/dev/spec/versions.md).
