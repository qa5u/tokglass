using System.Diagnostics;
using System.Net.Http;

namespace TokGlass.Launcher;

/// <summary>
/// The `tokglass` command. It exists as a console process so that commands which
/// print something block and stay in order in your terminal, while the GUI app is
/// launched detached and never gets killed when the terminal closes.
/// </summary>
internal static class Program
{
    private static int Main(string[] args)
    {
        var app = ResolveApp();
        if (app is null)
        {
            Console.Error.WriteLine("tokglass: app not found.");
            Console.Error.WriteLine("  install it with:  build.bat   (or)");
            Console.Error.WriteLine("  dotnet publish src/TokGlass -c Release -r win-x64 -o \"%LOCALAPPDATA%\\TokGlass\\app\"");
            return 127;
        }

        var words = args.Where(a => !a.StartsWith('-')).Select(a => a.ToLowerInvariant()).ToArray();
        var word = words.FirstOrDefault() ?? "";
        var flags = args.Where(a => a.StartsWith('-')).Select(a => a.ToLowerInvariant()).ToArray();

        var blocking = word is "scan" or "sync" or "help" or "stop" or "quit" or "kill" or "status"
                       || flags.Contains("--scan") || flags.Contains("--selftest")
                       || flags.Contains("--help") || flags.Contains("-h");

        if (blocking)
        {
            var psi = new ProcessStartInfo(app)
            {
                UseShellExecute = false,
                CreateNoWindow = false,
            };
            foreach (var a in args) psi.ArgumentList.Add(a);
            using var child = Process.Start(psi);
            if (child is null) return 1;
            child.WaitForExit();
            return child.ExitCode;
        }

        // card / dash / open: detached, no console inheritance, no waiting
        var detached = new ProcessStartInfo(app)
        {
            UseShellExecute = true,
            WindowStyle = ProcessWindowStyle.Hidden,
        };
        foreach (var a in args) detached.ArgumentList.Add(a);
        Process.Start(detached);

        var wantsUrl = word is "card" or "open" || flags.Contains("--card");
        if (wantsUrl && !flags.Contains("--no-browser"))
        {
            var url = WaitForUrl(TimeSpan.FromSeconds(30));
            if (url is not null) Console.WriteLine("tokglass | " + url);
        }
        return 0;
    }

    private static string? ResolveApp()
    {
        var candidates = new List<string>();

        var env = Environment.GetEnvironmentVariable("TOKGLASS_HOME");
        if (!string.IsNullOrWhiteSpace(env)) candidates.Add(Path.Combine(env, "TokGlass.exe"));

        var local = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "TokGlass", "app", "TokGlass.exe");
        candidates.Add(local);

        var self = AppContext.BaseDirectory;
        candidates.Add(Path.Combine(self, "TokGlass.exe"));
        candidates.Add(Path.Combine(self, "..", "TokGlass.exe"));

        // running straight out of the repo
        var dir = new DirectoryInfo(self);
        for (var i = 0; i < 6 && dir is not null; i++, dir = dir.Parent)
        {
            candidates.Add(Path.Combine(dir.FullName, "tokglass", "dist", "TokGlass.exe"));
            candidates.Add(Path.Combine(dir.FullName, "dist", "TokGlass.exe"));
        }

        foreach (var c in candidates)
        {
            try { if (File.Exists(Path.GetFullPath(c))) return Path.GetFullPath(c); }
            catch (Exception) { }
        }
        return null;
    }

    private static string? WaitForUrl(TimeSpan timeout)
    {
        var file = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "TokGlass", "card-url.txt");

        var sw = Stopwatch.StartNew();
        var noted = false;
        while (sw.Elapsed < timeout)
        {
            try
            {
                if (File.Exists(file))
                {
                    var url = File.ReadAllText(file).Trim();
                    if (url.Length > 0 && Healthy(url)) return url;
                }
            }
            catch (IOException) { }

            if (!noted && sw.Elapsed > TimeSpan.FromSeconds(3))
            {
                Console.WriteLine("tokglass | starting...");
                noted = true;
            }
            Thread.Sleep(150);
        }
        return null;
    }

    private static bool Healthy(string url)
    {
        try
        {
            using var http = new HttpClient { Timeout = TimeSpan.FromMilliseconds(600) };
            using var res = http.GetAsync(url.TrimEnd('/') + "/api/health").GetAwaiter().GetResult();
            return res.IsSuccessStatusCode;
        }
        catch (Exception) { return false; }
    }
}
