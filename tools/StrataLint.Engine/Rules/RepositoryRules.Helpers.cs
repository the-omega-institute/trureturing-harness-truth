using System.Collections.Immutable;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace StrataLint.Engine;

internal static partial class RepositoryRules
{

    internal static bool TryHeader(string text, out HeaderData header)
        => TryHeader(HeaderPattern.Match(text), out header);

    private static bool TryHeader(Match match, out HeaderData header)
    {
        if (!match.Success || string.IsNullOrWhiteSpace(match.Groups["digest"].Value))
        {
            header = HeaderData.Empty;
            return false;
        }

        header = new HeaderData(
            match.Groups["gid"].Value.Trim(),
            match.Groups["generality"].Value,
            match.Groups["mirrorB"].Value.Trim(),
            match.Groups["mirrorE"].Value.Trim(),
            match.Groups["anchors"].Value.Split(',', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries),
            match.Groups["utility"].Success ? match.Groups["utility"].Value : null)
        {
            BodyOffset = match.Length,
        };
        return true;
    }

    internal sealed record HeaderData(
        string Gid,
        string Generality,
        string MirrorB,
        string MirrorE,
        string[] Anchors,
        string? Utility)
    {
        internal int BodyOffset { get; init; }

        internal static HeaderData Empty { get; } = new(
            string.Empty,
            string.Empty,
            string.Empty,
            string.Empty,
            Array.Empty<string>(),
            null);
    }

}
