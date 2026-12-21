using System.Text.Json;
using StrataLint.Engine;
using Trureturing.Truth;

namespace StrataLint.Tests;

public sealed partial class TruthReleaseCommandTests
{

    [Fact]
    public void PublicationProjectsPackWithAnExternalLiteratureReference()
    {
        using var fixture = CreateFixture(productionVerifier: true);
        using var resources = new TemporaryDirectory();
        using var output = new TemporaryDirectory();
        var definition = DocumentDefinition.Create(ScribeDocument.Create(
            DefinitionDsl.Header(BlueprintGid, "Resource fixture", Anchor.ParseCanonical("lit/fixture2000reference")),
            Heading.Create("Resource fixture"),
            DefinitionDsl.Blocks(DefinitionDsl.Paragraph(DefinitionDsl.Text("Body")))),
            "Blueprint/" + BlueprintGid + ".scribe.cs");
        var packPath = Path.Combine(resources.Path, "resources.zip");
        var digest = ScribeResourcePack.Write(packPath, [definition]).TotalSha256;

        var (exitCode, console) = Run(fixture, output.Path, GreenTrustArguments(), PackArguments(packPath, digest));

        Assert.True(exitCode == 0, console.Error);
        Assert.True(File.Exists(Path.Combine(output.Path, TruthReleaseBundleWriter.TruthGraphFileName)));
        if (Environment.GetEnvironmentVariable("TRUTH_RELEASE_NATIVE_DOCUMENTS") is { Length: > 0 } selector)
        {
            using var result = new TemporaryDirectory();
            var selected = Run(fixture, result.Path, [.. GreenTrustArguments(), "--native-documents", selector],
                PackArguments(packPath, digest));
            Assert.True(selected.ExitCode == 0, selected.Console.Error);
            Assert.Equal(console.Output.Split(' ').Single(part => part.StartsWith("unresolved_references=", StringComparison.Ordinal)),
                selected.Console.Output.Split(' ').Single(part => part.StartsWith("unresolved_references=", StringComparison.Ordinal)));
            Assert.Equal(File.ReadAllBytes(Path.Combine(output.Path, TruthReleaseBundleWriter.TruthGraphFileName)),
                File.ReadAllBytes(Path.Combine(result.Path, TruthReleaseBundleWriter.TruthGraphFileName)));
        }
    }

    private static string[] PackArguments(string path, string digest) =>
        ["--scribe-pack", path, "--scribe-pack-digest", digest];

    [SkippableFact]
    public void NativeDocumentsKeepResolvedEdgesAndUnresolvedCount()
    {
        var selector = Environment.GetEnvironmentVariable("TRUTH_RELEASE_NATIVE_DOCUMENTS");
        Skip.If(string.IsNullOrEmpty(selector), "This comparison needs the Scribe document selector.");
        using var fixture = CreateFixture(productionVerifier: true, additionalLocalSource: true);
        using var resources = new TemporaryDirectory();
        using var expected = new TemporaryDirectory();
        using var actual = new TemporaryDirectory();
        const string other = "D5/S0/Carrier/LocalOnly";
        var definition = DocumentDefinition.Create(ScribeDocument.Create(
            DefinitionDsl.Header(BlueprintGid, "Resource fixture"), Heading.Create("Resource fixture"),
            DefinitionDsl.Blocks(DefinitionDsl.Paragraph(DefinitionDsl.Ref(other),
                DefinitionDsl.Ref("D5/S0/Carrier/Missing")))), "Blueprint/" + BlueprintGid + ".scribe.cs");
        var packPath = Path.Combine(resources.Path, "resources.zip");
        var digest = ScribeResourcePack.Write(packPath, [definition, SimpleDefinition(other)]).TotalSha256;
        var baseline = Run(fixture, expected.Path, GreenTrustArguments(), PackArguments(packPath, digest));
        var selected = Run(fixture, actual.Path, [.. GreenTrustArguments(), "--native-documents", selector!],
            PackArguments(packPath, digest));
        Assert.True(baseline.ExitCode == 0, baseline.Console.Error);
        Assert.True(selected.ExitCode == 0, selected.Console.Error);
        var count = baseline.Console.Output.Split(' ').Single(part => part.StartsWith("unresolved_references=", StringComparison.Ordinal));
        Assert.NotEqual("unresolved_references=0", count);
        Assert.Equal(count, selected.Console.Output.Split(' ').Single(part => part.StartsWith("unresolved_references=", StringComparison.Ordinal)));
        var graph = File.ReadAllBytes(Path.Combine(actual.Path, TruthReleaseBundleWriter.TruthGraphFileName));
        Assert.Equal(File.ReadAllBytes(Path.Combine(expected.Path, TruthReleaseBundleWriter.TruthGraphFileName)), graph);
        Assert.Single(TruthGraphJsonReader.Read(graph).Documents.NarrativeReferenceEdges);
    }

    private static DocumentDefinition[] PackDefinitions(Fixture fixture) =>
        [SimpleDefinition(BlueprintGid)];

    private static DocumentDefinition SimpleDefinition(string gid) => DocumentDefinition.Create(
        ScribeDocument.Create(DefinitionDsl.Header(gid, "Resource fixture"), Heading.Create("Resource fixture"),
            DefinitionDsl.Blocks(DefinitionDsl.Paragraph(DefinitionDsl.Text("Body")))),
        "Blueprint/" + gid + ".scribe.cs");
}
