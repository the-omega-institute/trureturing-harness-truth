using System.Collections.Immutable;

namespace StrataLint.Engine;

/// <summary>
/// An independently selected set of Lean module paths and its source-derived
/// utility inputs and repository import closure. Report consumers construct this value from
/// their explicit request targets; a report cannot enlarge its own scope.
/// </summary>
internal sealed class LeanReportScope
{
    private LeanReportScope(RepositorySnapshot sourceSnapshot, ImmutableArray<RepoPath> targets,
        ImmutableHashSet<RepoPath> paths)
    {
        SourceSnapshot = sourceSnapshot;
        Targets = targets;
        Paths = paths;
    }

    internal RepositorySnapshot SourceSnapshot { get; }

    internal ImmutableHashSet<RepoPath> Paths { get; }

    internal ImmutableArray<RepoPath> Targets { get; }

}
