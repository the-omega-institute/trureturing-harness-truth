using System.Collections.Immutable;
using System.Text.RegularExpressions;

namespace StrataLint.Engine;

[FindingEdgeProvider(15)]
internal static partial class RepositoryPathPolicy
{
    internal const string AssumptionRegistryPath = "D5/X_Assumptions/REGISTRY.md";

    internal static bool TryResolve(RepoPath path, out Gid? gid)
    {
        gid = null;
        return TryDescribeSemanticPath(path.Value, out var gidText, out _, out var reason)
            && reason is null
            && Gid.TryParse(gidText, out gid)
            && gid.Path == path;
    }
}
