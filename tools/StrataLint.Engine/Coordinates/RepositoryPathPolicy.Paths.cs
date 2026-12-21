using System.Text.RegularExpressions;

namespace StrataLint.Engine;

internal static partial class RepositoryPathPolicy
{

    private static bool TryDescribeSemanticPath(
        string path,
        out string gid,
        out string label,
        out string? reason)
    {
        gid = string.Empty;
        reason = null;
        if (path.StartsWith("D5/", StringComparison.Ordinal))
        {
            label = "formal";
            if (!path.EndsWith(".lean", StringComparison.Ordinal))
            {
                reason = "path is not a canonical semantic artifact";
                return true;
            }

            gid = path[..^5];
            return true;
        }

        if (path.StartsWith("Blueprint/", StringComparison.Ordinal))
        {
            label = "Blueprint";
            if (!path.StartsWith("Blueprint/D5/", StringComparison.Ordinal)
                || !path.EndsWith(".md", StringComparison.Ordinal))
            {
                reason = "path is not a canonical semantic artifact";
                return true;
            }

            gid = "D5/B/" + path["Blueprint/D5/".Length..^3];
            return true;
        }

        if (path.StartsWith("Evidence/", StringComparison.Ordinal))
        {
            label = "Evidence";
            if (!path.StartsWith("Evidence/D5/", StringComparison.Ordinal))
            {
                reason = "path is not a canonical semantic artifact";
                return true;
            }

            var relative = path["Evidence/D5/".Length..];
            var slash = relative.LastIndexOf('/');
            var prefix = slash < 0 ? string.Empty : relative[..(slash + 1)];
            var file = slash < 0 ? relative : relative[(slash + 1)..];
            var pieces = file.Split('.');
            if (pieces.Length != 3)
            {
                reason = "Evidence filename needs module.selector.kind";
                return true;
            }

            gid = $"D5/E/{prefix}{pieces[0]}.{pieces[1]}--{pieces[2]}";
            return true;
        }

        var chronicle = Regex.Match(
            path,
            "^Chronicle/([0-9]{4})/([0-9]{2})/([0-9]{2})-([A-Za-z0-9_.-]+)\\.md$",
            RegexOptions.CultureInvariant);
        if (path.StartsWith("Chronicle/", StringComparison.Ordinal))
        {
            label = "Chronicle";
            if (!chronicle.Success)
            {
                reason = "path is not a canonical semantic artifact";
                return true;
            }

            gid = $"D5/C/{chronicle.Groups[1].Value}-{chronicle.Groups[2].Value}-{chronicle.Groups[3].Value}/{chronicle.Groups[4].Value}";
            return true;
        }

        if (path.StartsWith("Library/", StringComparison.Ordinal))
        {
            label = "Library";
            var rootNote = Regex.Match(
                path,
                "^Library/notes/([A-Za-z0-9_.-]+)\\.md$",
                RegexOptions.CultureInvariant);
            if (rootNote.Success)
            {
                gid = "D5/L/" + rootNote.Groups[1].Value;
                return true;
            }

            var splitNote = Regex.Match(
                path,
                "^Library/([A-Z][A-Za-z0-9]*)/([A-Za-z0-9_.-]+)\\.md$",
                RegexOptions.CultureInvariant);
            if (!splitNote.Success)
            {
                reason = "path is not a canonical semantic artifact";
                return true;
            }

            gid = $"D5/L/{splitNote.Groups[1].Value}/{splitNote.Groups[2].Value}";
            return true;
        }

        if (path.StartsWith("Papers/", StringComparison.Ordinal))
        {
            label = "Papers";
            if (path.StartsWith("Papers/recipes/", StringComparison.Ordinal)
                && path.EndsWith(".yaml", StringComparison.Ordinal))
            {
                gid = "D5/P/" + path["Papers/recipes/".Length..^5];
                return true;
            }

            var frozen = Regex.Match(
                path,
                "^Papers/frozen/(D5-P[0-9]{3})/manifest\\.sha256$",
                RegexOptions.CultureInvariant);
            if (frozen.Success)
            {
                gid = $"D5/P/{frozen.Groups[1].Value}--frozen";
                return true;
            }

            reason = "path is not a canonical semantic artifact";
            return true;
        }

        label = string.Empty;
        return false;
    }
}
