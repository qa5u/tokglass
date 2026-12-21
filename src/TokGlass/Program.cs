using System.Diagnostics;
using System.Runtime.InteropServices;
using TokGlass.Core;
using TokGlass.Server;

namespace TokGlass;

internal static class Program
{
    private static readonly UsageService Usage = new();
    private static CardServer? _card;

    private static int Main(string[] args)
    {
        var argv = args.Select(a => a.ToLowerInvariant()).ToArray();
        var word = argv.FirstOrDefault(a => !a.StartsWith('-')) ?? "";
        bool Flag(params string[] names) => names.Any(n => argv.Contains(n));

        try
        {
            if (Flag("--version", "-v"))
            {
                Conhost.Attach();
                Console.WriteLine("tokglass " + (typeof(Program).Assembly.GetName().Version?.ToString(3) ?? "0.0.0"));
                return 0;
            }

            if (Flag("--stop"))
            {
                Conhost.Attach();
                Stop();
                return 0;
            }

            switch (word)
            {
                case "stop" or "quit" or "kill":
                    Conhost.Attach();
                    Stop();
                    return 0;

                case "help":
                    Conhost.Attach();
                    Help();
                    return 0;

                case "scan" or "sync":
                    Conhost.Attach();
                    return SelfTest.Run(Usage);

                case "version" or "--version":
                    Conhost.Attach();
                    Console.WriteLine("tokglass " + (typeof(Program).Assembly.GetName().Version?.ToString(3) ?? "0.0.0"));
                    return 0;
            }

            if (Flag("--help", "-h", "/?"))
            {
                Conhost.Attach();
                Help();
                return 0;
            }

            if (Flag("--scan", "--selftest"))
            {
                Conhost.Attach();
                return SelfTest.Run(Usage);
            }

            return Card(open: !Flag("--no-browser"), interactive: Flag("--card"));
        }
        catch (Exception ex)
        {
            Conhost.Attach();
            Console.Error.WriteLine("tokglass: " + ex.Message);
            return 1;
        }
        finally
        {
            _card?.Dispose();
        }
    }

    private static int Card(bool open, bool interactive)
    {
        var attached = Conhost.Attach();

        if (AlreadyRunning(out var existing))
        {
            if (open) OpenBrowser(existing);
            if (attached) Console.WriteLine("tokglass | already running | " + existing);
            return 0;
        }

        if (Usage.IsEmpty)
        {
            if (attached) Console.WriteLine("tokglass | first run, reading local history...");
            try { Usage.Scan(attached ? m => Console.WriteLine("  " + m) : null); }
            catch (Exception ex) { if (attached) Console.WriteLine("  scan: " + ex.Message); }
        }

        _card = new CardServer(Usage);
        try
        {
            File.WriteAllText(Path.Combine(Paths.AppData, "card-url.txt"), _card.Url);
            File.WriteAllText(Path.Combine(Path.GetTempPath(), "tokglass-card-url.txt"), _card.Url);
        }
        catch (Exception) { }

        if (open) OpenBrowser(_card.Url);
        if (attached)
        {
            Console.WriteLine("tokglass | " + _card.Url);
            if (interactive) Console.WriteLine("         Ctrl+C to stop.");
        }

        Usage.RefreshInBackground(0);

        using var stop = new ManualResetEventSlim();
        Console.CancelKeyPress += (_, e) => { e.Cancel = true; stop.Set(); };
        stop.Wait();
        return 0;
    }

    private static bool AlreadyRunning(out string url)
    {
        url = "";
        try
        {
            var file = Path.Combine(Paths.AppData, "card-url.txt");
            if (!File.Exists(file)) return false;
            url = File.ReadAllText(file).Trim();
            if (url.Length == 0) return false;
            using var http = new HttpClient { Timeout = TimeSpan.FromMilliseconds(700) };
            using var res = http.GetAsync(url + "api/health").GetAwaiter().GetResult();
            return res.IsSuccessStatusCode;
        }
        catch (Exception) { return false; }
    }

    private static void OpenBrowser(string url)
    {
        try { Process.Start(new ProcessStartInfo(url) { UseShellExecute = true }); }
        catch (Exception) { }
    }

    private static void Stop()
    {
        var me = Environment.ProcessId;
        var stopped = 0;
        foreach (var p in Process.GetProcessesByName("TokGlass"))
        {
            if (p.Id == me) continue;
            try { p.Kill(); p.WaitForExit(3000); stopped++; }
            catch (Exception) { }
        }
        foreach (var f in new[] { Path.Combine(Paths.AppData, "card-url.txt"),
                                  Path.Combine(Path.GetTempPath(), "tokglass-card-url.txt") })
        {
            try { File.Delete(f); } catch (Exception) { }
        }
        Console.WriteLine(stopped == 0
            ? "tokglass | nothing running"
            : $"tokglass | stopped {stopped} instance{(stopped == 1 ? "" : "s")}");
    }

    private static void Help()
    {
        Console.WriteLine(
            "tokglass - token usage for every AI coding agent\n" +
            "\n" +
            "usage:\n" +
            "  tokglass         start in the background and open the card\n" +
            "  tokglass scan    re-index local history and print a report\n" +
            "  tokglass stop    stop the background process\n" +
            "  tokglass help    this text\n" +
            "\n" +
            "flags:\n" +
            "  --no-browser     don't open a browser\n" +
            "  --card           stay in this terminal (Ctrl+C stops)\n");
    }
}

internal static class Conhost
{
    [DllImport("kernel32.dll")]
    private static extern bool AttachConsole(int processId);

    [DllImport("kernel32.dll")]
    private static extern bool AllocConsole();

    private const int ATTACH_PARENT_PROCESS = -1;

    /// <summary>
    /// Point Console.Out at the real destination: an inherited pipe when output is
    /// redirected, the caller's terminal when there is one, or a fresh console when
    /// the app was launched from Explorer. Returns false when there is nowhere to write.
    /// </summary>
    public static bool Attach()
    {
        try
        {
            var s = Console.OpenStandardOutput();
            if (!ReferenceEquals(s, Stream.Null))
            {
                Rebind(s);
                return true;
            }
        }
        catch (Exception) { }

        if (AttachConsole(ATTACH_PARENT_PROCESS) || AllocConsole())
        {
            try { Rebind(Console.OpenStandardOutput()); return true; }
            catch (Exception) { return false; }
        }
        return false;
    }

    private static void Rebind(Stream stream)
    {
        var writer = new StreamWriter(stream, new UTF8Encoding(false)) { AutoFlush = true };
        Console.SetOut(writer);
    }
}
