using StrataLint.Engine;

namespace StrataLint.Scribe;

public static class DefinitionDsl
{
    public static DocumentHeader Header(string gid, string digest, params Anchor[] anchors) =>
        DocumentHeader.Create(
            GidRef.Create(gid),
            Generality.Instance,
            GidRef.Create("D5/B/" + gid["D5/".Length..]),
            new EvidenceMirror.Waiver(WaiverReason.Create("algebraically-proved")),
            anchors,
            Digest.Create(digest));

    public static TextRun T(string value) => TextRun.Create(value);

    public static Inline Text(string value) => new Inline.Text(T(value));

    public static Inline Ref(string value) => new Inline.GidReference(GidRef.Create(value));

    public static DocumentBlock Paragraph(params Inline[] content) =>
        new DocumentBlock.Paragraph(InlineSequence.Create(content));

    public static BlockSequence Blocks(params DocumentBlock[] content) =>
        BlockSequence.Create(content);

}
