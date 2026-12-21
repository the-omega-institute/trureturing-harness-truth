using StrataLint.Runtime;
using System.Collections.Immutable;
using System.Runtime.ExceptionServices;
using System.Runtime.InteropServices;
using System.Text;
using System.Security.Cryptography;

namespace StrataLint.Engine;

internal static class GitRepositorySnapshotReader
{
    private const int MaximumGitOutputBytes = 64 * 1024 * 1024;
    private static readonly UTF8Encoding StrictUtf8 = new(false, true);

    internal static RawRepositorySnapshot ReadRevisionProjection(string revision,
        GitStreamReader<GitRepositoryTreeEntry[]> readTree,
        GitStreamReader<IReadOnlyDictionary<string, GitRepositoryBlob>> runGitStreaming,
        Func<string, bool> readContents,
        Action<string, ReadOnlyMemory<byte>>? observeContentDigest = null, string? repositoryRoot = null)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(revision);
        ArgumentNullException.ThrowIfNull(readContents);
        var tree = GitRepositoryTreeStream.Read(revision, readTree)
            .OrderBy(static entry => entry.Path, StringComparer.Ordinal).ToArray();
        foreach (var entry in tree)
            if (!IsSupportedMode(entry.Mode) || entry.ObjectType != "blob" || entry.Size is null)
                throw new InvalidOperationException($"protected base has non-regular entry {entry.Path} ({entry.Mode} {entry.ObjectType})");

        var retainedPaths = tree.Where(entry => entry.Path == ToolsRelease.PinPath || readContents(entry.Path)
            || entry.Mode == "120000" || FileMapDocuments.IsPolicyPath(entry.Path))
            .Select(static entry => entry.Path).ToHashSet(StringComparer.Ordinal);
        var retainedObjects = tree.Where(entry => retainedPaths.Contains(entry.Path))
            .Select(static entry => entry.ObjectId).ToHashSet(StringComparer.Ordinal);
        var objects = tree.Where(entry => observeContentDigest is not null || retainedObjects.Contains(entry.ObjectId))
            .DistinctBy(static entry => entry.ObjectId, StringComparer.Ordinal).ToArray();
        IReadOnlyDictionary<string, GitRepositoryBlob> blobs = new Dictionary<string, GitRepositoryBlob>(StringComparer.Ordinal);
        if (objects.Length > 0)
        {
            var input = StrictUtf8.GetBytes(string.Concat(objects.Select(static entry => entry.ObjectId + "\n")));
            var result = runGitStreaming(["cat-file", "--batch"], MaximumGitOutputBytes, input,
                (stream, cancellation) => ParseBatchStream(objects, retainedObjects,
                    observeContentDigest is not null, stream, cancellation));
            EnsureSuccess(new ProcessOutput(result.ExitCode, [], result.StandardError));
            blobs = result.StandardOutput;
        }

        var entries = tree.Select(entry => new RawRepositoryEntry(entry.Path,
            retainedPaths.Contains(entry.Path) ? blobs[entry.ObjectId].Bytes : [],
            (entry.ObjectId.Length == 40 ? "git-sha1:" : "git-sha256:") + entry.ObjectId,
            retainedPaths.Contains(entry.Path))).ToArray();
        var links = tree.Where(static entry => entry.Mode == "120000")
            .Select(static entry => entry.Path).ToHashSet(StringComparer.Ordinal);
        FileMapSymlinkPolicy.ValidateSnapshot(entries, links, tree.Select(static entry => entry.Path).ToArray());
        if (observeContentDigest is not null)
            foreach (var entry in tree) observeContentDigest(entry.Path, blobs[entry.ObjectId].ContentHash);
        var inventory = tree.Select(entry => new RepositoryPathInventoryEntry(entry.Path, entry.Mode,
            links.Contains(entry.Path) ? "symlink" : "regular", entry.Mode,
            links.Contains(entry.Path) ? StrictUtf8.GetString(blobs[entry.ObjectId].Bytes.AsSpan()) : null)).ToImmutableArray();
        var snapshot = RawRepositorySnapshot.Create(entries, inventory);
        return repositoryRoot is null ? snapshot : ToolsRelease.AtRevision(repositoryRoot, snapshot,
            static _ => true, readContents, observeContentDigest);
    }

    private static async Task<IReadOnlyDictionary<string, GitRepositoryBlob>> ParseBatchStream(
        IReadOnlyList<GitRepositoryTreeEntry> expected, ISet<string> retain, bool computeHashes,
        Stream output, CancellationToken cancellation)
    {
        var blobs = new Dictionary<string, GitRepositoryBlob>(StringComparer.Ordinal);
        using var buffered = new BufferedStream(output, 64 * 1024);
        var single = new byte[1];
        var buffer = new byte[64 * 1024];
        foreach (var entry in expected)
        {
            var header = new List<byte>(128);
            while (true)
            {
                if (await buffered.ReadAsync(single, cancellation).ConfigureAwait(false) != 1)
                    throw InvalidBatchOutput(entry.ObjectId);
                if (single[0] == (byte)'\n') break;
                if (header.Count >= 256) throw InvalidBatchOutput(entry.ObjectId);
                header.Add(single[0]);
            }
            var fields = StrictUtf8.GetString(CollectionsMarshal.AsSpan(header)).Split(' ', StringSplitOptions.RemoveEmptyEntries);
            if (fields.Length != 3 || fields[0] != entry.ObjectId || fields[1] != "blob"
                || !long.TryParse(fields[2], System.Globalization.NumberStyles.None,
                    System.Globalization.CultureInfo.InvariantCulture, out var size) || size != entry.Size)
                throw InvalidBatchOutput(entry.ObjectId);

            var bytes = ImmutableArray<byte>.Empty;
            byte[] contentHash = [];
            try
            {
                if (retain.Contains(entry.ObjectId))
                {
                    if (size > int.MaxValue)
                        throw new InvalidOperationException($"revision file exceeds the supported body size: {entry.Path}");
                    var body = new byte[(int)size];
                    await buffered.ReadExactlyAsync(body, cancellation).ConfigureAwait(false);
                    bytes = ImmutableCollectionsMarshal.AsImmutableArray(body);
                    if (computeHashes) contentHash = SHA256.HashData(body);
                }
                else
                {
                    using var hash = computeHashes ? IncrementalHash.CreateHash(HashAlgorithmName.SHA256) : null;
                    var remaining = size;
                    while (remaining > 0)
                    {
                        var count = (int)Math.Min(remaining, buffer.Length);
                        await buffered.ReadExactlyAsync(buffer.AsMemory(0, count), cancellation).ConfigureAwait(false);
                        hash?.AppendData(buffer, 0, count);
                        remaining -= count;
                    }
                    if (hash is not null) contentHash = hash.GetHashAndReset();
                }
            }
            catch (EndOfStreamException) { throw InvalidBatchOutput(entry.ObjectId); }
            if (await buffered.ReadAsync(single, cancellation).ConfigureAwait(false) != 1 || single[0] != (byte)'\n')
                throw InvalidBatchOutput(entry.ObjectId);
            blobs.Add(entry.ObjectId, new GitRepositoryBlob(bytes, contentHash));
        }
        if (await buffered.ReadAsync(single, cancellation).ConfigureAwait(false) != 0)
            throw new InvalidOperationException("git cat-file --batch emitted trailing data");
        return blobs;
    }

    internal static RawRepositorySnapshot ReadRevision(
        string revision,
        Func<IReadOnlyList<string>, int, ReadOnlyMemory<byte>, ProcessOutput> runGit,
        GitStreamReader<GitRepositoryTreeEntry[]> readTree,
        IReadOnlyList<string>? paths = null, string? repositoryRoot = null, bool includeInventory = false)
    {
        ArgumentException.ThrowIfNullOrWhiteSpace(revision);
        ArgumentNullException.ThrowIfNull(runGit);
        var all = GitRepositoryTreeStream.Read(revision, readTree);
        bool Selected(string path) => paths is null || paths.Any(selection => MatchesRevisionSelection(path, selection));
        var tree = paths is null ? all : all.Where(entry => Selected(entry.Path) || entry.Path == ToolsRelease.PinPath).ToArray();
        if (paths is not null && tree.Any(static entry => entry.Mode == "120000"))
            tree = tree.Concat(all.Where(entry => FileMapDocuments.IsPolicyPath(entry.Path)))
                .DistinctBy(static entry => entry.Path, StringComparer.Ordinal).ToArray();
        var blobs = new Dictionary<string, ImmutableArray<byte>>(StringComparer.Ordinal);
        var entries = ReadRevisionEntries(tree, runGit, blobs).ToList();
        if (paths is not null)
        {
            var retained = tree.Select(static entry => entry.Path).ToHashSet(StringComparer.Ordinal);
            var links = tree.Where(static entry => entry.Mode == "120000").Select(static entry => entry.Path)
                .ToHashSet(StringComparer.Ordinal);
            // Include complete target directories, even when the selection already
            // retained part of them. Chains are rejected by the same policy below.
            var referents = entries.Where(entry => links.Contains(entry.Path))
                .Select(static entry => FileMapSymlinkPolicy.Referent(entry.Path, entry.Bytes.AsSpan()))
                .OfType<string>().Distinct(StringComparer.Ordinal).ToArray();
            var extra = all.Where(entry => !retained.Contains(entry.Path) && referents.Any(referent =>
                entry.Path == referent || entry.Path.StartsWith(referent + "/", StringComparison.Ordinal))).ToArray();
            entries.AddRange(ReadRevisionEntries(extra, runGit, blobs));
            tree = [.. tree, .. extra];
        }
        FileMapSymlinkPolicy.ValidateSnapshot(entries,
            tree.Where(static entry => entry.Mode == "120000").Select(entry => entry.Path).ToHashSet(StringComparer.Ordinal),
            all.Select(static entry => entry.Path).ToArray());
        var inventory = includeInventory ? tree.Select(entry => new RepositoryPathInventoryEntry(entry.Path, entry.Mode,
            entry.Mode == "120000" ? "symlink" : "regular", entry.Mode, entry.Mode == "120000"
                ? StrictUtf8.GetString(blobs[entry.ObjectId].AsSpan()) : null)).ToImmutableArray() : default;
        var snapshot = RawRepositorySnapshot.Create(entries, inventory);
        return repositoryRoot is null ? snapshot : ToolsRelease.AtRevision(repositoryRoot, snapshot, Selected, static _ => true);
    }

    private static RawRepositoryEntry[] ReadRevisionEntries(IReadOnlyList<GitRepositoryTreeEntry> tree,
        Func<IReadOnlyList<string>, int, ReadOnlyMemory<byte>, ProcessOutput> runGit,
        IDictionary<string, ImmutableArray<byte>> blobs)
    {
        foreach (var entry in tree)
        {
            if (!IsSupportedMode(entry.Mode)
                || entry.ObjectType != "blob"
                || entry.Size is null)
            {
                throw new InvalidOperationException(
                    $"protected base has non-regular entry {entry.Path} ({entry.Mode} {entry.ObjectType})");
            }
        }

        var objects = tree
            .Where(entry => !blobs.ContainsKey(entry.ObjectId))
            .DistinctBy(static entry => entry.ObjectId, StringComparer.Ordinal)
            .ToArray();
        if (objects.Length > 0)
        {
            var input = StrictUtf8.GetBytes(
                string.Concat(objects.Select(static entry => entry.ObjectId + "\n")));
            var objectResult = runGit(
                ["cat-file", "--batch"],
                BatchOutputLimit(objects),
                input);
            EnsureSuccess(objectResult);
            foreach (var (id, bytes) in ParseBatchObjects(objects, objectResult.StandardOutput)) blobs.Add(id, bytes);
        }
        return tree.Select(entry => new RawRepositoryEntry(
            entry.Path,
            blobs[entry.ObjectId],
            (entry.ObjectId.Length == 40 ? "git-sha1:" : "git-sha256:") + entry.ObjectId)).ToArray();
    }

    private static bool MatchesRevisionSelection(string path, string selection)
    {
        if (selection.StartsWith(":(glob)", StringComparison.Ordinal))
            return FileMapGlob.CreateForAdmissionPlane(selection[7..]).IsMatch(path);
        if (selection.StartsWith(":(literal)", StringComparison.Ordinal))
            selection = selection[10..];
        if (selection.EndsWith('/'))
            return path.StartsWith(selection, StringComparison.Ordinal);
        return path == selection || path.StartsWith(selection + "/", StringComparison.Ordinal);
    }

    private static bool IsSupportedMode(string mode) => mode is "100644" or "100755" or "120000";

    private static void EnsureSuccess(ProcessOutput result)
    {
        if (result.ExitCode == 0)
        {
            return;
        }

        throw new InvalidOperationException(
            StrictUtf8.GetString(result.StandardError).Trim() is { Length: > 0 } error
                ? error
                : "git command failed");
    }

    private static int BatchOutputLimit(IEnumerable<GitRepositoryTreeEntry> entries)
    {
        long maximum = 0;
        foreach (var entry in entries)
        {
            var size = entry.Size!.Value;
            var overhead = entry.ObjectId.Length + 64;
            if (size > int.MaxValue || maximum > int.MaxValue - size - overhead)
            {
                throw new InvalidOperationException("revision snapshot exceeds the supported batch size");
            }

            maximum += size + overhead;
        }

        return (int)maximum;
    }

    private static IReadOnlyDictionary<string, ImmutableArray<byte>> ParseBatchObjects(
        IReadOnlyList<GitRepositoryTreeEntry> expected,
        byte[] output)
    {
        var blobs = new Dictionary<string, ImmutableArray<byte>>(StringComparer.Ordinal);
        var offset = 0;
        foreach (var entry in expected)
        {
            var headerEnd = Array.IndexOf(output, (byte)'\n', offset);
            if (headerEnd < offset)
            {
                throw InvalidBatchOutput(entry.ObjectId);
            }

            var header = StrictUtf8.GetString(output.AsSpan(offset, headerEnd - offset));
            var fields = header.Split(' ', StringSplitOptions.RemoveEmptyEntries);
            if (fields.Length != 3
                || !string.Equals(fields[0], entry.ObjectId, StringComparison.Ordinal)
                || !string.Equals(fields[1], "blob", StringComparison.Ordinal)
                || !long.TryParse(
                    fields[2],
                    System.Globalization.NumberStyles.None,
                    System.Globalization.CultureInfo.InvariantCulture,
                    out var size)
                || size != entry.Size
                || size > int.MaxValue)
            {
                throw InvalidBatchOutput(entry.ObjectId);
            }

            var contentStart = headerEnd + 1;
            if (size > output.Length - contentStart - 1)
            {
                throw InvalidBatchOutput(entry.ObjectId);
            }

            var contentEnd = contentStart + (int)size;
            if (output[contentEnd] != (byte)'\n')
            {
                throw InvalidBatchOutput(entry.ObjectId);
            }

            blobs.Add(
                entry.ObjectId,
                ImmutableArray.CreateRange(output.AsSpan(contentStart, (int)size).ToArray()));
            offset = contentEnd + 1;
        }

        if (offset != output.Length)
        {
            throw new InvalidOperationException("git cat-file --batch emitted trailing data");
        }

        return blobs;
    }

    private static InvalidOperationException InvalidBatchOutput(string objectId) =>
        new($"git cat-file --batch emitted invalid data for object {objectId}");

}

internal sealed record GitRepositoryTreeEntry(
    string Mode,
    string ObjectType,
    string ObjectId,
    string Path,
    long? Size);

internal sealed record GitRepositoryBlob(ImmutableArray<byte> Bytes, ReadOnlyMemory<byte> ContentHash);

internal delegate StreamedProcessOutput<T> GitStreamReader<T>(IReadOnlyList<string> arguments,
    int maximumErrorBytes, ReadOnlyMemory<byte> standardInput,
    Func<Stream, CancellationToken, Task<T>> readStandardOutput);
