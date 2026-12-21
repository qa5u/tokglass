using System.Diagnostics;
using System.Text.Json;
using TokGlass.Core;
using TokGlass.Server;

namespace TokGlass;

public static class SelfTest
{
    public static int Run(UsageService usage)
    {
        var log = new StringBuilder();
        void W(string s) { Console.WriteLine(s); log.AppendLine(s); }

        var total = Stopwatch.StartNew();
        W("tokglass selftest");
        W("------------------");

        ScanReport report;
        try
        {
            report = usage.Scan(msg => W("  .. " + msg));
        }
        catch (Exception ex)
        {
            W("scan failed: " + ex.Message);
            Flush(log);
            return 2;
        }

        foreach (var s in report.Sources)
        {
            var flag = s.Detected ? (s.Supported ? "ok  " : "seen") : "-   ";
            var err = s.Error is null ? "" : "  error: " + s.Error;
            W($"  {flag} {s.Id,-12} rows={s.Rows,-6} {s.Ms,5} ms{err}");
        }

        W($"scan wall: {report.DurationMs} ms");

        var all = usage.DaysJson(30);
        using var doc = JsonDocument.Parse(all);
        var days = doc.RootElement.GetProperty("days");
        W($"last-30 payload: {days.GetArrayLength()} days");

        long sum30 = 0;
        var min = long.MaxValue;
        var max = long.MinValue;
        foreach (var d in days.EnumerateArray())
        {
            var t = d.GetProperty("tokens").GetInt64();
            sum30 += t;
            if (t < min) min = t;
            if (t > max) max = t;
        }
        W($"30d tokens: {Fmt.Tokens(sum30)}   min/day {Fmt.Tokens(min)}   max/day {Fmt.Tokens(max)}");

        W("last 10 days:");
        foreach (var d in days.EnumerateArray().Reverse().Take(10))
            W($"  {d.GetProperty("date").GetString()}  {Fmt.Tokens(d.GetProperty("tokens").GetInt64())}");

        W("ffmpeg: " + (CardServer.FindFfmpeg() ?? "NOT FOUND"));

        var mem = Process.GetCurrentProcess();
        W($"memory now: {mem.WorkingSet64 / 1024 / 1024} MB working set");
        W($"total selftest: {total.ElapsedMilliseconds} ms");
        Flush(log);
        return 0;
    }

    private static void Flush(StringBuilder log)
    {
        try { File.WriteAllText(Path.Combine(Path.GetTempPath(), "tokglass-selftest.txt"), log.ToString()); }
        catch (IOException) { }
    }
}
