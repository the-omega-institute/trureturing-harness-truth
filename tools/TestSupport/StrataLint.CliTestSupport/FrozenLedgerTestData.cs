using System.Collections.Immutable;
using System.Security.Cryptography;
using System.Text;
using StrataLint.Engine;

namespace StrataLint.TestSupport;

internal static class FrozenLedgerTestData
{

    internal static string PathFor(string module) => $"D5/S0/Carrier/{module}.lean";

    internal static ImmutableArray<RepositoryFile> StateFiles(FrozenMaterialCatalog catalog) =>
        catalog.ClosedNodes.OrderBy(static item => item.RepoPath.Value, StringComparer.Ordinal)
            .Select(static material =>
            {
                var bytes = FrozenStateRecord.Encode(material.StatementId,
                    material.DeclarationStatementIds.Select(static declaration =>
                        new FrozenDeclaration(declaration.DeclarationNameKey, declaration.Kind)).ToImmutableArray());
                return new RepositoryFile(FrozenStatePath.FromModulePath(material.RepoPath), bytes,
                    Encoding.UTF8.GetString(bytes.AsSpan()));
            }).ToImmutableArray();

    internal static void AddLedgerFiles(
        IDictionary<string, string> files,
        IEnumerable<RepositoryFile> events)
    {
        foreach (var item in events)
        {
            files[item.Path.Value] = item.Text;
        }
    }
}
