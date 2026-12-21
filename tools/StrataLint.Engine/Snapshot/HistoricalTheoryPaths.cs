namespace StrataLint.Engine;

internal static class HistoricalTheoryPaths
{
    internal const string TheoryRootPath = "docs/develop/theory/";

    internal static bool IsOpaque(RepoPath path) =>
        path.Value.StartsWith(TheoryRootPath, StringComparison.Ordinal)
        || path.Value.StartsWith("Meta/Digestion/atoms/sha256/", StringComparison.Ordinal)
            && FrozenHashSyntax.IsSha256("sha256:" + path.Value["Meta/Digestion/atoms/sha256/".Length..]);
}
