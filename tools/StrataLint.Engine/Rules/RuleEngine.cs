using System.Collections.Immutable;
using System.Reflection;
using Dunet;

namespace StrataLint.Engine;

[AttributeUsage(AttributeTargets.Class, AllowMultiple = false)]
internal sealed class FindingEdgeProviderAttribute(int ruleNumber) : Attribute
{
    internal int RuleNumber { get; } = ruleNumber;
}
