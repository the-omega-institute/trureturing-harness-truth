using System.Collections.Immutable;
using System.Text.Json;

namespace StrataLint.Engine;

internal static class LeanImportClosure
{

    internal static string ModuleName(RepoPath path)
    {
        var value = path.Value;
        // Implementation and Interface packages have separate source roots.
        // Module identity is independent of content/tooling ownership.
        const string inspectorRoot = "tools/lean-inspector/";
        const string interfaceRoot = "tools/lean-inspector-interface/";
        if (value.StartsWith(inspectorRoot, StringComparison.Ordinal))
            value = value[inspectorRoot.Length..];
        else if (value.StartsWith(interfaceRoot, StringComparison.Ordinal))
            value = value[interfaceRoot.Length..];
        return value.EndsWith(".lean", StringComparison.Ordinal)
            ? value[..^5].Replace('/', '.')
            : value.Replace('/', '.');
    }
}
