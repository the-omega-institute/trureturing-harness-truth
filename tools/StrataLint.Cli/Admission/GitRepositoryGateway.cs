using StrataLint.Runtime;
using System.Collections.Immutable;
using System.ComponentModel;
using System.Security.Cryptography;
using System.Text;
using StrataLint.Engine;

namespace StrataLint.Cli;

internal interface IGitProcessRunner
{
    StreamedProcessOutput<T> RunStreaming<T>(string fileName, IReadOnlyList<string> arguments,
        string workingDirectory, TimeSpan timeout, int maximumErrorBytes,
        Func<Stream, CancellationToken, Task<T>> readStandardOutput, ReadOnlyMemory<byte> standardInput = default)
    {
        var result = Run(fileName, arguments, workingDirectory, timeout, int.MaxValue, standardInput);
        using var stream = new MemoryStream(result.StandardOutput, writable: false);
        return new StreamedProcessOutput<T>(result.ExitCode,
            readStandardOutput(stream, CancellationToken.None).GetAwaiter().GetResult(), result.StandardError);
    }

    ProcessOutput Run(
        string fileName,
        IReadOnlyList<string> arguments,
        string workingDirectory,
        TimeSpan timeout,
        int maximumOutputBytes = GitRepositoryGateway.DefaultGitOutputBytes,
        ReadOnlyMemory<byte> standardInput = default);
}

internal sealed class ProductionGitProcessRunner : IGitProcessRunner
{
    public StreamedProcessOutput<T> RunStreaming<T>(string fileName, IReadOnlyList<string> arguments,
        string workingDirectory, TimeSpan timeout, int maximumErrorBytes,
        Func<Stream, CancellationToken, Task<T>> readStandardOutput, ReadOnlyMemory<byte> standardInput = default) =>
        BoundedProcessRunner.RunStreaming(fileName, arguments, workingDirectory, timeout,
            maximumErrorBytes, readStandardOutput, standardInput);

    public ProcessOutput Run(
        string fileName,
        IReadOnlyList<string> arguments,
        string workingDirectory,
        TimeSpan timeout,
        int maximumOutputBytes = GitRepositoryGateway.DefaultGitOutputBytes,
        ReadOnlyMemory<byte> standardInput = default) =>
        BoundedProcessRunner.Run(
            fileName,
            arguments,
            workingDirectory,
            timeout,
            maximumOutputBytes,
            standardInput);
}

internal sealed partial class GitRepositoryGateway : IRepositoryGateway
{
    internal const int DefaultGitOutputBytes = 64 * 1024 * 1024;
    private static readonly UTF8Encoding StrictUtf8 = new(false, true);
    private readonly string root;
    private readonly IGitProcessRunner processRunner;
    private readonly string gitExecutable;
    private readonly TimeSpan gitTimeout;

    internal GitRepositoryGateway(string root)
        : this(root, new ProductionGitProcessRunner(), "git", TimeSpan.FromSeconds(120))
    {
    }

    internal GitRepositoryGateway(
        string root,
        IGitProcessRunner processRunner,
        string gitExecutable)
        : this(root, processRunner, gitExecutable, TimeSpan.FromSeconds(120))
    {
    }

    internal GitRepositoryGateway(
        string root,
        IGitProcessRunner processRunner,
        string gitExecutable,
        TimeSpan gitTimeout)
    {
        this.root = Path.GetFullPath(root);
        this.processRunner = processRunner ?? throw new ArgumentNullException(nameof(processRunner));
        this.gitExecutable = string.IsNullOrWhiteSpace(gitExecutable)
            ? throw new ArgumentException("Git executable is required", nameof(gitExecutable))
            : gitExecutable;
        this.gitTimeout = gitTimeout > TimeSpan.Zero
            ? gitTimeout
            : throw new ArgumentOutOfRangeException(nameof(gitTimeout));
    }

    public IReadOnlySet<string>? ChangedPathsBetween(string fromCommit, string toCommit)
    {
        var diff = GitRaw(["diff", "--no-ext-diff", "--no-renames", "--name-only", "-z", fromCommit, toCommit, "--"],
            allowNonzero: true);
        return diff.ExitCode == 0 ? ParseNulStrings(diff.StandardOutput).ToHashSet(StringComparer.Ordinal) : null;
    }

    public RawRepositorySnapshot ReadRevisionProjection(string revision, Func<string, bool> readContents,
        Action<string, ReadOnlyMemory<byte>>? observeContentDigest = null) =>
        GitRepositorySnapshotReader.ReadRevisionProjection(revision,
            (arguments, maximumErrorBytes, standardInput, readStandardOutput) =>
                GitStreaming(arguments, maximumErrorBytes, readStandardOutput, standardInput),
            (arguments, maximumErrorBytes, standardInput, readStandardOutput) =>
                GitStreaming(arguments, maximumErrorBytes, readStandardOutput, standardInput),
            readContents, observeContentDigest, root);

    public RawRepositorySnapshot ReadRevision(string revision) =>
        ReadRevisionProjection(revision, static _ => true);

    private StreamedProcessOutput<T> GitStreaming<T>(IReadOnlyList<string> arguments, int maximumErrorBytes,
        Func<Stream, CancellationToken, Task<T>> readStandardOutput, ReadOnlyMemory<byte> standardInput)
    {
        try
        {
            var result = processRunner.RunStreaming(gitExecutable, arguments, root, gitTimeout,
                maximumErrorBytes, readStandardOutput, standardInput);
            if (result.ExitCode != 0)
                throw InfrastructureFailure(GitCommandFailureKind.NonzeroExit, arguments,
                    exitCode: result.ExitCode, standardError: DecodeFailureText(result.StandardError));
            return result;
        }
        catch (GitInfrastructureException) { throw; }
        catch (TimeoutException exception)
        {
            throw InfrastructureFailure(GitCommandFailureKind.Timeout, arguments, detail: exception.Message, exception: exception);
        }
        catch (Win32Exception exception)
        {
            throw InfrastructureFailure(exception.NativeErrorCode is 2 or 3
                ? GitCommandFailureKind.ExecutableNotFound : GitCommandFailureKind.Process,
                arguments, nativeErrorCode: exception.NativeErrorCode, detail: exception.Message, exception: exception);
        }
        catch (Exception exception) when (exception is IOException or UnauthorizedAccessException or InvalidOperationException)
        {
            throw InfrastructureFailure(exception is InvalidOperationException
                ? GitCommandFailureKind.Process : GitCommandFailureKind.Io,
                arguments, detail: exception.Message, exception: exception);
        }
    }

    public RawRepositorySnapshot ReadRevision(string revision, IReadOnlyList<string> paths) =>
        ReadSelectedRevision(revision, paths, includeInventory: false);

    private RawRepositorySnapshot ReadSelectedRevision(string revision, IReadOnlyList<string> paths, bool includeInventory) =>
        GitRepositorySnapshotReader.ReadRevision(
            revision,
            (arguments, maximumOutputBytes, standardInput) => GitRaw(
                arguments,
                allowNonzero: false,
                maximumOutputBytes,
                standardInput),
            (arguments, maximumErrorBytes, standardInput, readStandardOutput) =>
                GitStreaming(arguments, maximumErrorBytes, readStandardOutput, standardInput),
            paths, root, includeInventory);

    private string GitText(params string[] arguments) => StrictUtf8.GetString(GitBytes(arguments));

    private byte[] GitBytes(params string[] arguments)
    {
        var result = GitRaw(arguments, allowNonzero: false);
        return result.StandardOutput;
    }

    private ProcessOutput GitRaw(
        IEnumerable<string> arguments,
        bool allowNonzero,
        int maximumOutputBytes = DefaultGitOutputBytes,
        ReadOnlyMemory<byte> standardInput = default,
        string? workingDirectory = null)
    {
        var commandArguments = arguments.ToArray();
        ProcessOutput result;
        try
        {
            result = processRunner.Run(
                gitExecutable,
                commandArguments,
                workingDirectory ?? root,
                gitTimeout,
                maximumOutputBytes,
                standardInput);
        }
        catch (TimeoutException exception)
        {
            throw InfrastructureFailure(
                GitCommandFailureKind.Timeout,
                commandArguments,
                detail: exception.Message,
                exception: exception);
        }
        catch (Win32Exception exception)
        {
            throw InfrastructureFailure(
                exception.NativeErrorCode is 2 or 3
                    ? GitCommandFailureKind.ExecutableNotFound
                    : GitCommandFailureKind.Process,
                commandArguments,
                nativeErrorCode: exception.NativeErrorCode,
                detail: exception.Message,
                exception: exception);
        }
        catch (IOException exception)
        {
            throw InfrastructureFailure(
                GitCommandFailureKind.Io,
                commandArguments,
                detail: exception.Message,
                exception: exception);
        }
        catch (UnauthorizedAccessException exception)
        {
            throw InfrastructureFailure(
                GitCommandFailureKind.Io,
                commandArguments,
                detail: exception.Message,
                exception: exception);
        }
        catch (InvalidOperationException exception)
        {
            throw InfrastructureFailure(
                GitCommandFailureKind.Process,
                commandArguments,
                detail: exception.Message,
                exception: exception);
        }

        if (!allowNonzero && result.ExitCode != 0)
        {
            throw InfrastructureFailure(
                GitCommandFailureKind.NonzeroExit,
                commandArguments,
                exitCode: result.ExitCode,
                standardError: DecodeFailureText(result.StandardError));
        }

        return result;
    }

    private GitInfrastructureException InfrastructureFailure(
        GitCommandFailureKind kind,
        IReadOnlyList<string> arguments,
        int? exitCode = null,
        int? nativeErrorCode = null,
        string standardError = "",
        string detail = "",
        Exception? exception = null) =>
        new(
            new GitCommandFailure(
                kind,
                gitExecutable,
                arguments.ToImmutableArray(),
                exitCode,
                nativeErrorCode,
                standardError,
                detail),
            exception);

    private static string DecodeFailureText(byte[] bytes) =>
        Encoding.UTF8.GetString(bytes).Trim();

    private static IEnumerable<string> ParseNulStrings(byte[] bytes) =>
        SplitNul(bytes).Select(static item => StrictUtf8.GetString(item));

    private static bool IsObjectId(string value) =>
        value.Length is 40 or 64 && value.All(char.IsAsciiHexDigit);

    private static IEnumerable<byte[]> SplitNul(byte[] bytes)
    {
        var start = 0;
        for (var index = 0; index <= bytes.Length; index++)
        {
            if (index != bytes.Length && bytes[index] != 0) continue;
            if (index > start) yield return bytes[start..index];
            start = index + 1;
        }
    }

}
