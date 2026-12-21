using System.Diagnostics.CodeAnalysis;
using System.Text.RegularExpressions;

namespace StrataLint.Engine;

public sealed record Doi
{

    private Doi(string value) => Value = value;

    public string Value { get; }

    public override string ToString() => Value;
}
