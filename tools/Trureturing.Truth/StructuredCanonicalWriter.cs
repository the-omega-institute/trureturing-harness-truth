using System.Collections.Immutable;
using System.Globalization;
using System.Text;
using System.Text.Encodings.Web;
using System.Text.Json;

namespace Trureturing.Truth;

public static class StructuredCanonicalWriter
{
    private static readonly UTF8Encoding StrictUtf8 = new(false, true);

    private static readonly JsonSerializerOptions StringOptions = new()
    {
        Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping,
    };

    public static ImmutableArray<byte> WriteJson(JsonElement element)
    {
        using var output = new MemoryStream();
        WriteJson(element, output.Write);
        return ImmutableArray.Create(output.GetBuffer(), 0, checked((int)output.Length));
    }

    public static void WriteJson(JsonElement element, Action<ReadOnlySpan<byte>> write)
        => WriteJson(element, write, appendLineFeed: true);

    internal static void VerifyJson(JsonElement projection, ReadOnlyMemory<byte> expected, string error)
    {
        // Compare the model's canonical serialization without collecting a second artifact.
        var remaining = expected;
        WriteJson(projection, chunk =>
        {
            if (!remaining.Span.StartsWith(chunk))
                throw new FormatException(error);
            remaining = remaining[chunk.Length..];
        });
        if (!remaining.IsEmpty)
            throw new FormatException(error);
    }

    public static void WriteJson(JsonElement element, Action<ReadOnlySpan<byte>> write, bool appendLineFeed)
    {
        WriteJsonValue(write, element);
        if (appendLineFeed)
            write("\n"u8);
    }

    public static ImmutableArray<byte> WriteJson(IReadOnlyDictionary<string, string?> properties)
    {
        using var output = new MemoryStream();
        WriteJsonObject(output.Write, properties, WriteJsonString);
        output.Write("\n"u8);
        return ImmutableArray.Create(output.GetBuffer(), 0, checked((int)output.Length));
    }

    private static void WriteJsonValue(Action<ReadOnlySpan<byte>> write, JsonElement element)
    {
        switch (element.ValueKind)
        {
            case JsonValueKind.Object:
                WriteJsonObject(write, element.EnumerateObject()
                    .Select(static property => KeyValuePair.Create(property.Name, property.Value)), WriteJsonValue);
                break;
            case JsonValueKind.Array:
                write("["u8);
                var index = 0;
                foreach (var child in element.EnumerateArray())
                {
                    if (index++ > 0) write(", "u8);
                    WriteJsonValue(write, child);
                }

                write("]"u8);
                break;
            case JsonValueKind.String:
                WriteJsonString(write, element.GetString());
                break;
            case JsonValueKind.Number:
                write(StrictUtf8.GetBytes(CanonicalNumber(element)));
                break;
            case JsonValueKind.True:
                write("true"u8);
                break;
            case JsonValueKind.False:
                write("false"u8);
                break;
            case JsonValueKind.Null:
                write("null"u8);
                break;
            default:
                throw new FormatException("JSON contains an unsupported value kind.");
        }
    }

    private static void WriteJsonObject<T>(Action<ReadOnlySpan<byte>> write,
        IEnumerable<KeyValuePair<string, T>> properties, Action<Action<ReadOnlySpan<byte>>, T> writeValue)
    {
        var entries = properties.OrderBy(static property => property.Key, StringComparer.Ordinal).ToArray();
        if (entries.Select(static property => property.Key).Distinct(StringComparer.Ordinal).Count()
            != entries.Length)
        {
            throw new FormatException("JSON object contains duplicate keys.");
        }

        write("{"u8);
        var index = 0;
        foreach (var property in entries)
        {
            if (index++ > 0) write(", "u8);
            WriteJsonString(write, property.Key);
            write(": "u8);
            writeValue(write, property.Value);
        }

        write("}"u8);
    }

    private static void WriteJsonString(Action<ReadOnlySpan<byte>> write, string? value)
    {
        if (value is null)
        {
            write("null"u8);
            return;
        }

        write("\""u8);
        WriteJsonStringContent(write, value);
        write("\""u8);
    }

    /// <summary>Writes escaped UTF-8 JSON string content without the enclosing quotes.</summary>
    /// <remarks>Callers writing successive chunks must split at Unicode scalar boundaries.</remarks>
    public static void WriteJsonStringContent(Action<ReadOnlySpan<byte>> write, ReadOnlySpan<char> value)
    {
        for (var offset = 0; offset < value.Length;)
        {
            // Keep serializer tokens bounded without splitting a UTF-16 scalar.
            var length = Math.Min(16 * 1024, value.Length - offset);
            if (length < value.Length - offset && char.IsHighSurrogate(value[offset + length - 1])
                && char.IsLowSurrogate(value[offset + length])) length--;
            var encoded = JsonSerializer.SerializeToUtf8Bytes(new string(value.Slice(offset, length)), StringOptions);
            write(encoded.AsSpan(1, encoded.Length - 2));
            offset += length;
        }
    }

    private static string CanonicalNumber(JsonElement element)
    {
        if (!element.TryGetDecimal(out var number))
        {
            throw new FormatException("JSON number is outside the exact canonical decimal domain.");
        }

        if (number == decimal.Zero)
        {
            return "0";
        }

        var text = number.ToString("G29", CultureInfo.InvariantCulture).ToLowerInvariant();
        var exponent = text.IndexOf('e');
        if (exponent < 0)
        {
            return text;
        }

        var mantissa = text[..exponent];
        var exponentText = text[(exponent + 1)..];
        var negative = exponentText.StartsWith("-", StringComparison.Ordinal);
        exponentText = exponentText.TrimStart('+', '-').TrimStart('0');
        if (exponentText.Length == 0) exponentText = "0";
        return $"{mantissa}e{(negative ? "-" : string.Empty)}{exponentText}";
    }
}
