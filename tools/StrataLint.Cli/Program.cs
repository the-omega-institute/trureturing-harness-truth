using StrataLint.Engine;

namespace StrataLint.Cli;

public static class Program
{
    public static int Main(string[] args)
    {
        MaintenanceLogAdapter.Start();
        var exitCode = 2;
        try
        {
            if (args.Length == 0)
                Console.Error.Write("USAGE: StrataLint truth-release\n");
            else if (args[0] != "truth-release")
                Console.Error.Write($"UNKNOWN_COMMAND {args[0]}\n");
            else
            {
                var result = TruthReleaseCommand.Run(new GitRepositoryGateway(Environment.CurrentDirectory), args[1..]);
                if (result.ExitCode is < 0 or > 2)
                    throw new InvalidOperationException("explicit command returned an invalid exit code");
                if (result.Output.Length > 0) Console.Out.Write(result.Output);
                if (result.Error.Length > 0) Console.Error.Write(result.Error);
                exitCode = result.ExitCode;
            }
        }
        catch (Exception exception)
        {
            try
            {
                Console.Error.Write($"INFRASTRUCTURE_FAILURE output: {exception.Message}\n");
            }
            catch (Exception outputException) when (outputException is IOException or ObjectDisposedException)
            {
                // The exit code remains the failure signal when both streams fail.
            }
        }
        MaintenanceLogAdapter.Finish(exitCode);
        return exitCode;
    }
}
