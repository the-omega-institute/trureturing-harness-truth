using System.Collections.Immutable;
using System.Security.Cryptography;
using System.Text;
using Dunet;

namespace StrataLint.Engine;

public sealed record ArtifactPolicy(
    ValidationProfile Profile,
    ImmutableHashSet<string> Selectors,
    ImmutableHashSet<string> PathSelectors);
