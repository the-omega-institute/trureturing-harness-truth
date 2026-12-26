using System.Collections.Immutable;
using System.Text.Json;
using StrataLint.Engine;
using StrataLint.Scribe;
using Trureturing.Truth;

namespace StrataLint.Cli;

internal static class TruthReleaseCommand
{
    private const string SourceRepository = "the-omega-institute/trureturing";
    private const string ProducerRepository = "the-omega-institute/trureturing-harness-truth";

    internal static ExplicitCommandResult Run(IRepositoryGateway repository,
        IReadOnlyList<string> arguments)
    {
        ArgumentNullException.ThrowIfNull(repository);
        ArgumentNullException.ThrowIfNull(arguments);
        if (!TryParseArguments(arguments, out var options, out var missingScribePack))
            return missingScribePack ? MissingScribePackUsage() : Usage();

        try
        {
            var suppliedDefinitions = ScribePackInput.ReadDefinitions(
                options.ScribePackPath, options.ScribePackDigest);
            TruthExportValidation.RequireGitObjectId(
                options.ProducerPackageCommit,
                "producer_package_commit");
            var identity = DagLedgerCommandPreparation.Ask(repository.ResolveCurrentRevision);
            var contentHashes = new Dictionary<string, ReadOnlyMemory<byte>>(StringComparer.Ordinal);
            var snapshot = Decode(DagLedgerCommandPreparation.Ask(
                () => repository.ReadRevisionProjection(identity.Revision, IsReleaseInput,
                    (path, hash) => contentHashes.Add(path, hash))));
            using var rawLeanReport = File.OpenRead(options.CandidateLeanReport);
            var report = RawLeanReportArtifact.ReadForPublication(rawLeanReport, snapshot, out var rawLeanReportDigest);
            var prior = TruthReleaseBase.Open(options.BaseRelease, options.ProducerPackageCommit, identity.Revision, repository);
            var closure = LeanClosureValidator.ValidatePublication(options.NativeClosure, snapshot, report);
            var truth = new TruthContext(snapshot, closure, report);
            var states = LeanClosureValidator.PublicationStates(options.NativeClosure, snapshot, closure);
            var sourceTree = Bare(identity.TreeOid);
            var projection = TruthDagProjectionAssembler.Build(snapshot, closure, states,
                request => NativeTruthExport.Projection(options.NativeExporter, "topology", request));
            FrozenContentAddress.ValidateStateEvidence(snapshot, closure, states);
            rawLeanReport.Position = 0;
            var truthExportBytes = NativeTruthExport.Generate(options.NativeExporter, snapshot, projection,
                rawLeanReport, identity.Revision, sourceTree);
            var truthExport = TruthExportJsonReader.ReadOwned(truthExportBytes.AsMemory());
            var truthGraph = AssembleTruthGraph(
                contentHashes, truth, projection, rawLeanReportDigest, suppliedDefinitions, options.NativeExporter, out var unresolvedReferences);
            var truthGraphBytes = NativeTruthExport.Graph(options.NativeExporter, truthGraph, truthExport);
            var marked = TruthGraphJsonReader.ReadOwned(truthGraphBytes.AsMemory());
            if (marked.Provenance != truthGraph.Provenance || marked.Truth.Nodes.Length != truthGraph.Truth.Nodes.Length
                || !marked.Truth.Edges.SequenceEqual(truthGraph.Truth.Edges)
                || !marked.Truth.OpenBlockers.SequenceEqual(truthGraph.Truth.OpenBlockers))
                throw new FormatException("Truth graph writer returned a different projection.");
            var blueprintIndexBytes = BlueprintIndexAssembler.Assemble(snapshot, prior, options.NativeExporter);
            var sourceSnapshot = SourceSnapshotAssembler.Assemble(
                snapshot,
                identity,
                SourceRepository,
                options.ProducerPackageCommit,
                truthGraphBytes,
                rawLeanReportDigest,
                truthExportBytes,
                options.NativeExporter);
            rawLeanReport.Position = 0;
            var bundle = new TruthReleaseBundleInput(
                    sourceSnapshot,
                    truthGraphBytes,
                    default,
                    truthExportBytes,
                    blueprintIndexBytes,
                    new TruthReleaseSource(SourceRepository, identity.Revision, sourceTree),
                    options.Trust,
                    new TruthReleaseProducer(
                        ProducerRepository,
                        options.ProducerPackageCommit,
                        ReadOnly: true),
                    options.ProducedAt)
                {
                    ManifestSchema = TruthReleaseManifestReader.ScheduledSchema,
                };
            var digest = NativeTruthExport.WriteBundle(options.NativeExporter, options.OutDirectory, bundle, rawLeanReport);
            return new ExplicitCommandResult(
                0,
                $"TRUTH_RELEASE release_digest={digest} source_commit={identity.Revision} "
                    + $"unresolved_references={unresolvedReferences} out={Path.GetFullPath(options.OutDirectory)}\n",
                string.Empty);
        }
        catch (Exception exception) when (
            exception is DagLedgerCommandPreparation.RepositoryUnavailableException
                or InvalidOperationException
                or FormatException
                or ArgumentException
                or JsonException
                or IOException
                or UnauthorizedAccessException)
        {
            return new ExplicitCommandResult(
                2,
                string.Empty,
                $"TRUTH_RELEASE_INVALID {exception.Message}\n");
        }
    }

    private static TruthGraphExportModel AssembleTruthGraph(
        IReadOnlyDictionary<string, ReadOnlyMemory<byte>> contentHashes,
        TruthContext truth,
        TruthDagProjection projection,
        string rawLeanReportDigest,
        IReadOnlyList<DocumentDefinition> suppliedDefinitions, string graphWriter,
        out int unresolvedReferences)
    {
        var documents = suppliedDefinitions.Select(static definition => definition.RelativePath.Value);
        var provenance = new TruthGraphProvenance(
            NativeTruthExport.ContentDigest(graphWriter, contentHashes, documents),
            rawLeanReportDigest);
        return TruthGraphModelBuilder.Create(
            projection,
            provenance,
            suppliedDefinitions,
            DeclarationCatalog.Create(truth.Report),
            out unresolvedReferences,
            request => NativeTruthExport.Projection(graphWriter, "documents", request));
    }

    internal static bool IsReleaseInput(string path) =>
        !path.StartsWith("Meta/Digestion/", StringComparison.Ordinal)
        && !path.StartsWith("docs/", StringComparison.Ordinal);

    private static RepositorySnapshot Decode(RawRepositorySnapshot raw) =>
        SnapshotDecoder.Decode(raw) switch
        {
            SnapshotDecodeOutcome.Decoded decoded => decoded.Snapshot,
            SnapshotDecodeOutcome.InfrastructureFailure failure => throw new InvalidOperationException(
                "immutable revision snapshot is invalid: " + failure.Message),
        };

    private static string Bare(string taggedOid)
    {
        var separator = taggedOid.IndexOf(':', StringComparison.Ordinal);
        return separator < 0 ? taggedOid : taggedOid[(separator + 1)..];
    }

    private static bool TryParseArguments(
        IReadOnlyList<string> arguments,
        out TruthReleaseArguments options,
        out bool missingScribePack)
    {
        options = default;
        missingScribePack = false;
        if (arguments.Count % 2 != 0)
        {
            return false;
        }

        string? outDirectory = null;
        string? baseRelease = null;
        string? nativeExporter = null;
        string? nativeClosure = null;
        string? candidateLeanReport = null;
        string? producerPackageCommit = null;
        string? producedAt = null;
        string? scribePackPath = null;
        string? scribePackDigest = null;
        bool? commitOnProtectedDev = null;
        var requiredChecks = ImmutableArray.CreateBuilder<TruthReleaseRequiredCheck>();
        for (var index = 0; index < arguments.Count; index += 2)
        {
            var value = arguments[index + 1];
            if (string.IsNullOrWhiteSpace(value))
            {
                return false;
            }

            switch (arguments[index])
            {
                case "--native-exporter" when nativeExporter is null:
                    nativeExporter = value;
                    break;
                case "--native-closure" when nativeClosure is null:
                    nativeClosure = value;
                    break;
                case "--base-release" when baseRelease is null:
                    baseRelease = value;
                    break;
                case "--out" when outDirectory is null:
                    outDirectory = value;
                    break;
                case "--candidate-lean-report" when candidateLeanReport is null:
                    candidateLeanReport = value;
                    break;
                case "--producer-package-commit" when producerPackageCommit is null:
                    producerPackageCommit = value;
                    break;
                case "--produced-at" when producedAt is null:
                    producedAt = value;
                    break;
                case "--scribe-pack" when scribePackPath is null:
                    scribePackPath = value;
                    break;
                case "--scribe-pack-digest" when scribePackDigest is null:
                    scribePackDigest = value;
                    break;
                case "--commit-on-protected-dev" when commitOnProtectedDev is null
                    && bool.TryParse(value, out var parsedCommitOnProtectedDev):
                    commitOnProtectedDev = parsedCommitOnProtectedDev;
                    break;
                case "--required-check" when TryParseRequiredCheck(value, out var requiredCheck):
                    requiredChecks.Add(requiredCheck);
                    break;
                default:
                    return false;
            }
        }

        if (outDirectory is null || nativeExporter is null || nativeClosure is null
            || candidateLeanReport is null
            || producerPackageCommit is null
            || producedAt is null
            || commitOnProtectedDev is null)
        {
            return false;
        }

        if (scribePackPath is null || scribePackDigest is null)
        {
            missingScribePack = true;
            return false;
        }

        if (!ScribePackInput.IsDigest(scribePackDigest))
        {
            return false;
        }

        options = new TruthReleaseArguments(
            outDirectory,
            baseRelease,
            candidateLeanReport,
            producerPackageCommit,
            producedAt,
            new TruthReleaseTrust(
                commitOnProtectedDev.Value,
                requiredChecks.ToImmutable(),
                BlessedBy: null),
            scribePackPath,
            scribePackDigest,
            nativeExporter,
            nativeClosure);
        return true;
    }

    private static bool TryParseRequiredCheck(
        string value,
        out TruthReleaseRequiredCheck requiredCheck)
    {
        requiredCheck = null!;
        var separator = value.IndexOf('=', StringComparison.Ordinal);
        if (separator <= 0 || separator == value.Length - 1)
        {
            return false;
        }

        requiredCheck = new TruthReleaseRequiredCheck(
            value[..separator],
            value[(separator + 1)..]);
        return true;
    }

    private static ExplicitCommandResult Usage() => new(
        1,
        string.Empty,
        "USAGE: StrataLint truth-release --out DIR [--base-release DIR] --native-exporter FILE --native-closure FILE --candidate-lean-report FILE "
            + "--producer-package-commit COMMIT --produced-at TIMESTAMP "
            + "--commit-on-protected-dev true|false "
            + "[--required-check NAME=CONCLUSION] "
            + "--scribe-pack FILE --scribe-pack-digest HEX64\n");

    private static ExplicitCommandResult MissingScribePackUsage() => new(
        2,
        string.Empty,
        "TRUTH_RELEASE_INVALID required Scribe resource pack: "
            + "--scribe-pack FILE --scribe-pack-digest HEX64\n");

    private readonly record struct TruthReleaseArguments(
        string OutDirectory,
        string? BaseRelease,
        string CandidateLeanReport,
        string ProducerPackageCommit,
        string ProducedAt,
        TruthReleaseTrust Trust,
        string ScribePackPath,
        string ScribePackDigest,
        string NativeExporter,
        string NativeClosure);
}
