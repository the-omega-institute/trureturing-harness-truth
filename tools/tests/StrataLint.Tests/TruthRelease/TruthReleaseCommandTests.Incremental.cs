using System.Text.Json;
using System.Collections.Immutable;
using StrataLint.Cli;
using StrataLint.Engine;
using Trureturing.Truth;

namespace StrataLint.Tests;

public sealed partial class TruthReleaseCommandTests
{
    [SkippableTheory]
    [InlineData(false)]
    [InlineData(true)]
    public void AllNativeTruthProgramsMatchTheManagedPredecessorAndRequireEachSelection(bool documents)
    {
        string[] keys = ["closure", "exporter", "bundler", "snapshot", "reuse", "graph", "topology"];
        if (documents) keys = [.. keys, "documents"];
        var programs = keys.Select(key => Environment.GetEnvironmentVariable(
            "TRUTH_RELEASE_NATIVE_" + key.ToUpperInvariant())).ToArray();
        Skip.If(programs.Any(string.IsNullOrEmpty), "This comparison requires all selected publication commands.");
        using var fixture = CreateFixture(annotatedFrozenState: true, pairedFrozenState: true, additionalLocalSource: true);
        using var prior = new TemporaryDirectory();
        using var dags = new TemporaryDirectory();
        var oldDag = Path.Combine(dags.Path, "cold.md");
        var original = Run(fixture, prior.Path, [.. GreenTrustArguments(), "--dag-output", oldDag]);
        Assert.True(original.ExitCode == 0, original.Console.Error);
        var producer = TruthReleaseManifestReader.Read(File.ReadAllText(
            Path.Combine(prior.Path, TruthReleaseBundleWriter.ManifestFileName))).Producer;
        Assert.Equal("the-omega-institute/trureturing-harness-truth", producer.PackageRepo);
        Assert.Equal(ProducerCommit, producer.PackageCommit);
        var names = Directory.GetFiles(prior.Path).Select(Path.GetFileName).Order(StringComparer.Ordinal).ToArray();
        Assert.Equal(8, names.Length);
        File.WriteAllText(Path.Combine(prior.Path, "reuse.json"), "[]");
        for (var missing = -1; missing < keys.Length; missing++)
        {
            using var output = new TemporaryDirectory();
            var dag = Path.Combine(dags.Path, $"candidate-{missing}.md");
            var flags = keys.SelectMany((key, i) => new[] { "--native-" + key,
                i == missing ? Path.Combine(dags.Path, "absent") : programs[i]! });
            var result = Run(fixture, output.Path,
                [.. GreenTrustArguments(), "--base-release", prior.Path, "--dag-output", dag, .. flags]);
            if (missing >= 0)
            {
                Assert.True(result.ExitCode == 2, $"Missing {keys[missing]}: {result.Console.Error}");
                Assert.Empty(Directory.EnumerateFiles(output.Path));
                Assert.False(File.Exists(dag));
                continue;
            }
            Assert.True(result.ExitCode == 0, result.Console.Error);
            Assert.Equal(names, Directory.GetFiles(output.Path).Select(Path.GetFileName).Order(StringComparer.Ordinal));
            foreach (var name in names)
                Assert.Equal(File.ReadAllBytes(Path.Combine(prior.Path, name!)), File.ReadAllBytes(Path.Combine(output.Path, name!)));
            Assert.Equal(File.ReadAllBytes(oldDag), File.ReadAllBytes(dag));
        }
    }
}
