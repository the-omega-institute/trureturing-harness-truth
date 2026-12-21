using System.Collections.Immutable;
using System.Text.Json;
using StrataLint.Engine;
using StrataLint.Scribe;

namespace StrataLint.Cli;

internal sealed record FrozenRevisionIdentity(string Revision, string CommitOid, string TreeOid);

internal interface IRepositoryGateway
{

    FrozenRevisionIdentity ResolveCurrentRevision();

    RawRepositorySnapshot ReadRevision(string revision);

    RawRepositorySnapshot ReadRevisionProjection(string revision, Func<string, bool> readContents,
        Action<string, ReadOnlyMemory<byte>>? observeContentDigest = null)
    {
        var snapshot = ReadRevision(revision);
        if (observeContentDigest is not null && snapshot.Entries.Any(static entry => !entry.ContentWasRead))
            throw new InvalidOperationException("Full provenance requires original bodies, not unread placeholders.");
        foreach (var entry in snapshot.Entries)
            observeContentDigest?.Invoke(entry.Path, System.Security.Cryptography.SHA256.HashData(entry.Bytes.AsSpan()));
        return ProjectBodies(snapshot, readContents);
    }

    private static RawRepositorySnapshot ProjectBodies(RawRepositorySnapshot snapshot, Func<string, bool> readContents)
    {
        ArgumentNullException.ThrowIfNull(readContents);
        var links = snapshot.PathInventory.IsDefault ? new HashSet<string>(StringComparer.Ordinal)
            : snapshot.PathInventory.Where(static entry => entry.State == "symlink")
                .Select(static entry => entry.Path).ToHashSet(StringComparer.Ordinal);
        return RawRepositorySnapshot.Create(snapshot.Entries.Select(entry =>
            readContents(entry.Path) || links.Contains(entry.Path) || FileMapDocuments.IsPolicyPath(entry.Path)
                ? entry : entry with { Bytes = [], ContentWasRead = false }), snapshot.PathInventory);
    }

    IReadOnlySet<string>? ChangedPathsBetween(string fromCommit, string toCommit) => null;

}
