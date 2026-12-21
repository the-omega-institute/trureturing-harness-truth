using System.Runtime.CompilerServices;
using StrataLint.Engine;

namespace StrataLint.Scribe;

public sealed record DocumentDefinition
{
    private DocumentDefinition(ScribeDocument document, string sourcePath)
    {
        Document = document;
        SourcePath = sourcePath;
    }

    public ScribeDocument Document { get; }

    public RepoPath RelativePath => Document.Header.MirrorBlueprint.Path;

    public string SourcePath { get; }

    public static DocumentDefinition Create(
        ScribeDocument document,
        [CallerFilePath] string sourcePath = "")
    {
        ArgumentNullException.ThrowIfNull(document);
        ArgumentException.ThrowIfNullOrWhiteSpace(sourcePath);
        return new DocumentDefinition(document, sourcePath);
    }
}
