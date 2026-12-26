using StrataLint.Engine;
using Trureturing.Truth;

namespace StrataLint.Cli;

/// Published projection inputs for the release named by the report merger.
internal sealed class TruthReleaseBase
{
    internal string DirectoryPath { get; }
    internal IReadOnlySet<string> Changes { get; }

    private TruthReleaseBase(string directory, IReadOnlySet<string> changes)
    {
        DirectoryPath = directory;
        Changes = changes;
    }

    internal static TruthReleaseBase? Open(string? directory, string producerCommit, string revision, IRepositoryGateway repository)
    {
        if (directory is null) return null;
        var publication = TruthReleasePublicationReader.Read(File.ReadAllBytes(
            Path.Combine(directory, TruthReleaseBundleWriter.PublicationFileName)));
        if (publication.ProducerCommit != producerCommit) return null;
        var changes = repository.ChangedPathsBetween(publication.SourceCommit, revision);
        return changes is null ? null : new TruthReleaseBase(directory, changes);
    }
}
