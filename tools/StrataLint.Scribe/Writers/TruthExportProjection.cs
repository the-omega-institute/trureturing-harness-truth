using System.Collections.Immutable;
using StrataLint.Engine;
using Trureturing.Truth;

namespace StrataLint.Scribe;

public static class TruthExportProjection
{

    internal static TruthExportNode ProjectNode(FrozenNodeMaterial node, bool isFrozen,
        FrozenStateRecord? record, LeanAxiomReport? report)
    {
        var annotations = record is not null && record.StatementId == node.StatementId
            ? record.Declarations.ToDictionary(static declaration => declaration.Identity)
            : null;
        if (annotations is not null && report?.Files.GetValueOrDefault(node.RepoPath) is { } official)
            record!.ValidatePairedStatements(official);
        return new TruthExportNode(
            node.RepoPath.Value,
            node.FrozenNodeId.Value,
            node.AxiomClosure,
            node.DeclarationStatementIds
                .Select(declaration => ProjectDeclaration(declaration, annotations?.GetValueOrDefault(
                    (declaration.DeclarationNameKey, declaration.Kind))))
                .ToImmutableArray(),
            node.PrerequisiteFrozenNodeIds.Select(static id => id.Value).ToImmutableArray(),
            isFrozen ? "frozen" : "proven-not-yet-frozen");
    }

    private static TruthExportDeclaration ProjectDeclaration(FrozenDeclarationStatement declaration,
        FrozenDeclaration? annotation) => new(declaration.DeclarationNameKey, declaration.Kind, declaration.StatementId.Value)
    {
        Libraries = annotation?.Libraries,
        Axioms = annotation?.Axioms,
        OmegaOnlyAxiomFree = TruthExportValidation.IsOmegaOnlyAxiomFree(annotation?.Libraries, annotation?.Axioms)
            ? true : null,
        StrictOmega = annotation?.StrictOmega,
    };
}
