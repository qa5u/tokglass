using System.IO;

namespace TokGlass.Core;

/// <summary>One billable assistant message, normalised across every tool.</summary>
public readonly record struct UsageRow(
    string Id,
    string Source,
    string Session,
    string Project,
    string Model,
    string Provider,
    long Ts,
    int Hour,
    string Day,
    long Input,
    long Output,
    long Reasoning,
    long CacheRead,
    long CacheWrite,
    double Cost)
{
    public long Total => Input + Output + Reasoning + CacheRead + CacheWrite;
    public long Billable => Input + Output + Reasoning + CacheRead + CacheWrite;
}

public sealed class DayStat
{
    public string Day { get; init; } = "";
    public long Input, Output, Reasoning, CacheRead, CacheWrite;
    public double Cost;
    public int Messages;
    public long Total => Input + Output + Reasoning + CacheRead + CacheWrite;
    /// <summary>Everything the model actually had to read: fresh input + cache hits.</summary>
    public long Context => Input + CacheRead + CacheWrite;
    public double CacheHitRate => (Input + CacheRead + CacheWrite) == 0
        ? 0
        : (double)CacheRead / (Input + CacheRead + CacheWrite);
}

public sealed class GroupStat
{
    public string Key { get; init; } = "";
    public string Label { get; init; } = "";
    public string? Sub { get; init; }
    public long Input, Output, Reasoning, CacheRead, CacheWrite;
    public double Cost;
    public int Messages, Sessions;
    public long Total => Input + Output + Reasoning + CacheRead + CacheWrite;
}

public sealed class Totals
{
    public long Input, Output, Reasoning, CacheRead, CacheWrite;
    public double Cost;
    public int Messages, Sessions, ActiveDays;
    public long Total => Input + Output + Reasoning + CacheRead + CacheWrite;
    public long Context => Input + CacheRead + CacheWrite;
    public double CacheHitRate => Context == 0 ? 0 : (double)CacheRead / Context;
}

public static class Fmt
{
    public static string Tokens(long v)
    {
        if (v >= 1_000_000_000_000L) return (v / 1_000_000_000_000d).ToString("0.##") + "T";
        if (v >= 1_000_000_000L) return (v / 1_000_000_000d).ToString("0.##") + "B";
        if (v >= 1_000_000L) return (v / 1_000_000d).ToString("0.##") + "M";
        if (v >= 10_000L) return (v / 1_000d).ToString("0.#") + "K";
        return v.ToString("N0");
    }

    public static string Cost(double v)
    {
        if (v <= 0) return "$0.00";
        if (v < 0.01) return "$" + v.ToString("0.0000");
        if (v < 100) return "$" + v.ToString("0.00");
        return "$" + v.ToString("N2");
    }

    public static string Pct(double v) => (v * 100).ToString("0.#") + "%";

    public static string Rel(long unixMs)
    {
        var t = DateTimeOffset.FromUnixTimeMilliseconds(unixMs).ToLocalTime();
        var span = DateTimeOffset.Now - t;
        if (span.TotalMinutes < 1) return "just now";
        if (span.TotalMinutes < 60) return $"{(int)span.TotalMinutes}m ago";
        if (span.TotalHours < 24) return $"{(int)span.TotalHours}h ago";
        if (span.TotalDays < 30) return $"{(int)span.TotalDays}d ago";
        return t.ToString("MMM d");
    }
}

public static class Paths
{
    public static string Home => Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);

    public static string AppData
    {
        get
        {
            var dir = System.IO.Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "TokGlass");
            Directory.CreateDirectory(dir);
            return dir;
        }
    }

    public static string CacheDb => System.IO.Path.Combine(AppData, "cache.db");
    public static string SettingsFile => System.IO.Path.Combine(AppData, "settings.json");
    public static string PricingFile => System.IO.Path.Combine(AppData, "pricing.json");
    public static string ExportDir
    {
        get
        {
            var dir = System.IO.Path.Combine(Home, "Pictures", "TokGlass");
            Directory.CreateDirectory(dir);
            return dir;
        }
    }

    public static string Expand(string p)
    {
        if (string.IsNullOrWhiteSpace(p)) return p;
        p = p.Replace("%USERPROFILE%", Home)
             .Replace("%LOCALAPPDATA%", Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData))
             .Replace("%APPDATA%", Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData));
        if (p.StartsWith("~/") || p.StartsWith("~\\"))
            p = System.IO.Path.Combine(Home, p[2..]);
        return p;
    }
}
