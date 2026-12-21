using System.Collections.Immutable;
using System.Text;
using System.Text.Json;
using StrataLint.Cli;
using StrataLint.Engine;
using StrataLint.Scribe;
using Trureturing.Truth;
using static StrataLint.TestSupport.FrozenLedgerTestData;

namespace StrataLint.Tests;

public sealed partial class TruthReleaseCommandTests
{
    private const string ProducerCommit = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
    private const string BlueprintGid = "D5/S3/Midline/GoldenSpectralMarker";
    private const string Toolchain = "leanprover/lean4:v4.24.0\n";
    private const string Manifest =
        "{\"packages\":[{\"name\":\"mathlib\",\"rev\":\"4444444444444444444444444444444444444444\"}],\"version\":\"1.1.0\"}\n";

    private static (int ExitCode, ExplicitCommandResult Console) Run(
        Fixture fixture,
        string outputDirectory,
        IReadOnlyList<string> trustArguments,
        IReadOnlyList<string>? extraArguments = null)
    {
        var arguments = new List<string>
        {
            "--out", outputDirectory,
            "--candidate-lean-report", fixture.ReportPath,
            "--producer-package-commit", ProducerCommit,
            "--produced-at", "2026-08-23T00:00:00Z",
        };
        arguments.AddRange(trustArguments);
        string? generatedPack = null;
        if (extraArguments is not null)
        {
            arguments.AddRange(extraArguments);
        }
        else
        {
            generatedPack = Path.Combine(Path.GetTempPath(), $"scribe-pack-{Guid.NewGuid():N}.zip");
            var digest = ScribeResourcePack.Write(generatedPack, PackDefinitions(fixture)).TotalSha256;
            arguments.AddRange(PackArguments(generatedPack, digest));
        }

        try
        {
            var result = TruthReleaseCommand.Run(fixture.Gateway, arguments);
            return (result.ExitCode, result);
        }
        finally
        {
            if (generatedPack is not null && File.Exists(generatedPack)) File.Delete(generatedPack);
        }
    }

    private static string[] GreenTrustArguments() =>
    [
        "--commit-on-protected-dev", "true",
        "--required-check", "engineering=success",
        "--required-check", "current=success",
    ];

    private static Fixture CreateFixture(bool productionVerifier = false, bool additionalLocalSource = false,
        bool annotatedFrozenState = false, bool pairedFrozenState = false)
    {
        var repositoryRoot = TestRepositoryLayout.FindRoot();
        var blueprintSourcePath = $"Blueprint/{BlueprintGid}.scribe.cs";
        var blueprintProjectionPath = $"Blueprint/{BlueprintGid}.md";
        var formalPath = BlueprintGid + ".lean";
        var dependencyPath = PathFor("Dependency");
        var files = new Dictionary<string, string>(StringComparer.Ordinal)
        {
            ["lean-toolchain"] = Toolchain,
            ["lakefile.toml"] = "[package]\nname = \"fixture\"\n",
            ["lake-manifest.json"] = Manifest,
            [formalPath] = File.ReadAllText(Path.Combine(repositoryRoot, formalPath), Encoding.UTF8),
            [dependencyPath] = "theorem dependency : True := by trivial\n",
            [blueprintSourcePath] = File.ReadAllText(
                Path.Combine(repositoryRoot, blueprintSourcePath), Encoding.UTF8),
            [blueprintProjectionPath] = File.ReadAllText(
                Path.Combine(repositoryRoot, blueprintProjectionPath), Encoding.UTF8),
            ["Golden/Projection/statement-projection-pilot-v1.json"] = File.ReadAllText(
                Path.Combine(
                    repositoryRoot,
                    "Golden/Projection/statement-projection-pilot-v1.json"),
                Encoding.UTF8),
            ["Golden/Projection/statement-projection-expansion-v1.json"] = File.ReadAllText(
                Path.Combine(
                    repositoryRoot,
                    "Golden/Projection/statement-projection-expansion-v1.json"),
                Encoding.UTF8),
            ["Meta/FILEMAP.toml"] = FileMap(),
            ["Meta/Digestion/backfill/fixture-source/source.toml"] =
                "source_id = \"fixture-source\"\n"
                + "path = \"docs/fixture.md\"\n"
                + "atomizer = \"none\"\n"
                + "genre_registry_check = \"no-registry\"\n"
                + "unregistered_genres = []\n",
            ["docs/fixture.md"] = "# Fixture\n",
        };
        var reports = new Dictionary<string, LeanFileReport>(StringComparer.Ordinal)
        {
            [dependencyPath] = new(
                [],
                [Declaration("dependency")]),
            [formalPath] = new(
                ["D5.S0.Carrier.Dependency"],
                [Declaration("golden_spectral_marker")]),
        };
        if (annotatedFrozenState)
        {
            files[formalPath] = "import D5.S0.Carrier.Dependency\n" + files[formalPath];
            reports[formalPath] = reports[formalPath] with
            {
                Declarations = [.. reports[formalPath].Declarations,
                    Declaration("qualified"), Declaration("axiomatic"), Declaration("external"), Declaration("bare"),
                    Declaration("libraries_only"), Declaration("axioms_only"), Declaration("wrong_kind")],
            };
        }
        if (pairedFrozenState)
        {
            files[TetrahedronPath] = "theorem no_rational_bloch_tetrahedral_triangle : True := by trivial\n"
                + "theorem mixed : True := by trivial\ntheorem legacy : True := by trivial\n";
            reports[TetrahedronPath] = new([], [TetrahedronDeclaration(), Declaration("mixed"), Declaration("legacy")]);
        }
        if (additionalLocalSource)
        {
            files["Blueprint/D5/S0/Carrier/LocalOnly.scribe.cs"] = "local definition outside the resource pack\n";
            files["Blueprint/D5/S0/Carrier/LocalOnly.md"] = "# Local projection\n";
        }
        var snapshotWithoutLedger = Decode(files);
        var report = LeanAxiomReport.Create(reports);
        if (productionVerifier)
        {
            files[blueprintSourcePath] = """
                using StrataLint.Scribe;

                return DocumentDefinition.Create(
                    ScribeDocument.Create(DefinitionDsl.Header("D5/S3/Midline/GoldenSpectralMarker", "Resource fixture"),
                        Heading.Create("Resource fixture"),
                        DefinitionDsl.Blocks(DefinitionDsl.Paragraph(DefinitionDsl.Text("Body")))),
                    "Blueprint/D5/S3/Midline/GoldenSpectralMarker.scribe.cs");
                """;
            files[blueprintProjectionPath] = Encoding.UTF8.GetString(CanonicalMarkdownWriter.Write(
                SimpleDefinition(BlueprintGid).Document, DeclarationCatalog.Create(report)).AsSpan());
            files["Golden/Projection/statement-projection-pilot-v1.json"] =
                "{\"schema\":\"statement-projection-pilot-fixture-v1\",\"declarations\":[]}";
            files["Golden/Projection/statement-projection-expansion-v1.json"] =
                "{\"schema\":\"statement-projection-expansion-fixture-v1\",\"declarations\":[]}";
        }
        var lean = Assert.IsType<LeanValidationOutcome.Accepted>(
            LeanClosureValidator.Validate(snapshotWithoutLedger, report)).Capability;
        var temporary = new TemporaryDirectory();
        var gitRoot = Path.Combine(temporary.Path, "repository");
        Directory.CreateDirectory(gitRoot);
        InitializeGitRepository(gitRoot);
        WriteFiles(gitRoot, files);
        CommitAll(gitRoot, "fixture source");
        var states = LeanTruthStates.Resolve(snapshotWithoutLedger, lean);
        var adjacency = LeanImportAdjacency.Build(snapshotWithoutLedger, lean);
        var realCatalog = Assert.IsType<FrozenMaterialOutcome.Accepted>(
            FrozenContentAddress.Build(
                snapshotWithoutLedger,
                lean,
                states,
                adjacency)).Capability;
        AddLedgerFiles(files, StateFiles(realCatalog));
        if (annotatedFrozenState)
        {
            var material = Assert.Single(realCatalog.ClosedNodes, node => node.RepoPath.Value == formalPath);
            FrozenDeclaration Annotation(string name, ImmutableArray<string>? libraries, ImmutableArray<string>? axioms,
                string kind = "theorem") => new(Declaration(name).NameKey, kind, libraries, axioms);
            var annotations = new[]
            {
                Annotation("qualified", ["OmegaInit", "OmegaMath"], []),
                Annotation("axiomatic", ["OmegaMath"], ["propext"]),
                Annotation("external", ["Mathlib", "OmegaMath"], []),
                Annotation("bare", [], []),
                Annotation("libraries_only", ["OmegaMath"], null),
                Annotation("axioms_only", null, []),
                Annotation("golden_spectral_marker", null, null),
                Annotation("wrong_kind", ["OmegaMath"], [], kind: "def"),
                Annotation("orphan", ["OmegaMath"], []),
            }.OrderBy(row => row.DeclarationNameKey, StringComparer.Ordinal).ToImmutableArray();
            files[FrozenStatePath.FromModulePath(material.RepoPath).Value] = Encoding.UTF8.GetString(
                FrozenStateRecord.Encode(material.StatementId, annotations).AsSpan());
        }
        if (pairedFrozenState)
        {
            var material = Assert.Single(realCatalog.ClosedNodes, node => node.RepoPath.Value == TetrahedronPath);
            var tetrahedron = TetrahedronDeclaration();
            var strictType = CanonicalStatementWriter.StatementTypeAddress("Omega rational Bloch triangle statement");
            var officialType = tetrahedron.StatementTypeAddress;
            var mixed = Declaration("mixed");
            var annotations = new[]
            {
                new FrozenDeclaration(tetrahedron.NameKey, tetrahedron.Kind, ["Init", "OmegaMath"], ["propext"],
                    new(tetrahedron.NameKey, tetrahedron.Kind, strictType, officialType, ["OmegaInit", "OmegaMath"], [])),
                new FrozenDeclaration(mixed.NameKey, mixed.Kind, ["Init", "Mathlib", "OmegaMathlib"], ["Classical.choice", "Quot.sound", "propext"],
                    new(mixed.NameKey, mixed.Kind, mixed.StatementTypeAddress, mixed.StatementTypeAddress, ["Mathlib", "OmegaMathlib"], ["propext"])),
                new FrozenDeclaration(Declaration("legacy").NameKey, "theorem", ["OmegaMath"], []),
            }.OrderBy(row => row.DeclarationNameKey, StringComparer.Ordinal).ToImmutableArray();
            var statement = material.StatementId;
            files[FrozenStatePath.FromModulePath(material.RepoPath).Value] = Encoding.UTF8.GetString(
                FrozenStateRecord.Encode(statement, annotations).AsSpan());
        }
        WriteFiles(gitRoot, files.Where(static pair => FrozenStatePath.IsUnderRoot(pair.Key)));
        CommitAll(gitRoot, "fixture frozen state");
        var sourceCommit = GitObject(gitRoot, "HEAD");
        var gateway = new GitRepositoryGateway(gitRoot);
        var rawRevision = gateway.ReadRevision(sourceCommit);
        var revisionSnapshot = Assert.IsType<SnapshotDecodeOutcome.Decoded>(
            SnapshotDecoder.Decode(rawRevision)).Snapshot;
        var reportPath = Path.Combine(temporary.Path, "candidate-lean-report.json");
        RawLeanReportArtifact.WriteFile(reportPath, revisionSnapshot, report);
        File.WriteAllText(
            Path.Combine(gitRoot, formalPath),
            "-- mutable working tree bytes must be ignored\n" + files[formalPath],
            new UTF8Encoding(false));
        return new Fixture(temporary, gateway, reportPath);
    }

    private const string TetrahedronPath = "D5/S3/Quantum/AURICOmega/RationalBlochTetrahedron.lean";

    // Dependency arrays and declaration identity from the issue's official and pre-migration records.
    // The synthetic report uses distinct backend statement materials for the publication-path test.
    private static LeanDeclaration TetrahedronDeclaration() => new(
        "D5.S3.Quantum.AURICOmega.RationalBlochTetrahedron.no_rational_bloch_tetrahedral_triangle",
        "theorem", "Official rational Bloch triangle statement", ["propext"])
    {
        NameKey = "ns(ns(ns(ns(ns(ns(n0,2:D5),2:S3),7:Quantum),10:AURICOmega),24:RationalBlochTetrahedron),38:no_rational_bloch_tetrahedral_triangle)",
    };

    private static LeanDeclaration Declaration(string name) => new(
        name,
        "theorem",
        "True",
        ["propext", "Classical.choice", "Quot.sound"])
    {
        NameKey = $"ns(n0,{name.Length}:{name})",
        IncludeInStatement = true,
    };

    private static RepositorySnapshot Decode(IReadOnlyDictionary<string, string> files) =>
        Assert.IsType<SnapshotDecodeOutcome.Decoded>(
            SnapshotDecoder.Decode(RawSnapshot(files))).Snapshot;

    private static RawRepositorySnapshot RawSnapshot(IReadOnlyDictionary<string, string> files) =>
        RawRepositorySnapshot.Create(files.Select(static pair =>
            RawRepositoryEntry.FromText(pair.Key, pair.Value)));

    private static void InitializeGitRepository(string repositoryRoot)
    {
        TestGit.Run(repositoryRoot, "init");
        TestGit.Run(
            repositoryRoot,
            "config",
            "user.email",
            "truth-release@example.invalid");
        TestGit.Run(
            repositoryRoot,
            "config",
            "user.name",
            "Truth Release Tests");
    }

    private static void WriteFiles(
        string repositoryRoot,
        IEnumerable<KeyValuePair<string, string>> files)
    {
        foreach (var (path, text) in files)
        {
            var destination = Path.Combine(repositoryRoot, path);
            Directory.CreateDirectory(Path.GetDirectoryName(destination)!);
            File.WriteAllText(destination, text, new UTF8Encoding(false));
        }
    }

    private static void CommitAll(string repositoryRoot, string message)
    {
        TestGit.Run(repositoryRoot, "add", ".");
        TestGit.Run(repositoryRoot, "commit", "-m", message);
    }

    private static string GitObject(string repositoryRoot, string revision) =>
        TestGit.Run(repositoryRoot, "rev-parse", revision).Trim();

    private static string FileMap() => """
        schema_version = 6

        [residence_policy]
        case_id = "TEST"
        desired = "data-must-live-outside-tools"
        known_violation_count = 0
        status = "closed"

        [evidence.artifact_kinds."csv"]
        profile = "opaque-text"
        selectors = ["result"]
        path_selectors = ["formal"]

        [evidence.artifact_kinds."json"]
        profile = "structured-json"
        selectors = ["check", "legacy", "quote", "result", "run"]
        path_selectors = ["experiments", "formal", "kernels", "special"]

        [evidence.artifact_kinds."md"]
        profile = "opaque-text"
        selectors = ["result"]
        path_selectors = ["formal", "special"]

        [evidence.artifact_kinds."py"]
        profile = "opaque-text"
        selectors = ["source"]
        path_selectors = ["formal", "kernels"]

        [evidence.artifact_kinds."txt"]
        profile = "opaque-text"
        selectors = ["result"]
        path_selectors = ["formal"]

        [evidence.artifact_kinds."yaml"]
        profile = "structured-yaml"
        selectors = ["result", "run", "spec"]
        path_selectors = ["experiments", "formal"]

        [evidence.artifact_kinds."yml"]
        profile = "structured-yaml"
        selectors = ["result", "run", "spec"]
        path_selectors = ["experiments", "formal"]
        [[files]]
        pattern = "Blueprint/**/*.md"
        kind = "generated"
        admission_plane = "content"
        produced_by = "ScribeEmitter"
        consumed_by = ["ScribeEmitter", "reader"]
        verified_by = ["ScribeEmitter"]
        artifact_id = "none"
        runtime_disposition = "committed-source"

        [[files]]
        pattern = "Blueprint/**/*.scribe.cs"
        kind = "data"
        admission_plane = "content"
        produced_by = "none"
        consumed_by = ["ScribeEmitter"]
        verified_by = ["ScribeCompiler"]
        artifact_id = "none"
        runtime_disposition = "committed-source"
        """ + "\n";

    private sealed class Fixture(
        TemporaryDirectory temporary,
        GitRepositoryGateway gateway,
        string reportPath) : IDisposable
    {
        internal GitRepositoryGateway Gateway { get; } = gateway;
        internal string ReportPath { get; } = reportPath;

        public void Dispose() => temporary.Dispose();
    }
}
