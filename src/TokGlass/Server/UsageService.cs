using System.Diagnostics;
using System.Text.Json;
using System.Text.Json.Serialization;
using TokGlass.Core;
using TokGlass.Server;

namespace TokGlass.Server;

public sealed class UsagePoint
{
    [JsonPropertyName("date")]
    public string Date { get; init; } = "";

    [JsonPropertyName("tokens")]
    public long Tokens { get; init; }
}

/// <summary>
/// Single owner of the store: scans on demand, answers day queries, and never
/// blocks the UI thread for long. One SQLite handle, one lock, no subprocesses.
/// </summary>
public sealed class UsageService
{
    private readonly object _gate = new();
    private Store? _store;
    private readonly Pricing _pricing = new();
    private DateTime _lastScan = DateTime.MinValue;
    private int _scanning;

    public bool Cold { get; private set; } = true;
    public string? LastError { get; private set; }
    public long LastScanMs { get; private set; }
    public DateTime LastScanUtc => _lastScan;

    public bool IsEmpty
    {
        get
        {
            lock (_gate)
            {
                _store ??= new Store();
                return _store.Count() == 0;
            }
        }
    }

    public void EnsureStore()
    {
        lock (_gate)
        {
            _store ??= new Store();
        }
    }

    /// <summary>Blocking scan, used by --selftest and the first app launch.</summary>
    public ScanReport Scan(Action<string>? progress = null, bool force = false)
    {
        lock (_gate)
        {
            _store ??= new Store();
            var scanner = new Scanner(_pricing);
            try
            {
                var report = scanner.Scan(_store, progress, force);
                LastError = null;
                LastScanMs = report.DurationMs;
                Cold = false;
                _lastScan = DateTime.UtcNow;
                return report;
            }
            catch (Exception ex)
            {
                LastError = ex.Message;
                throw;
            }
        }
    }

    /// <summary>Background refresh; overlapping calls collapse into one.</summary>
    public void RefreshInBackground(int minAgeSeconds = 30)
    {
        if ((DateTime.UtcNow - _lastScan).TotalSeconds < minAgeSeconds) return;
        if (Interlocked.Exchange(ref _scanning, 1) == 1) return;
        _ = Task.Run(() =>
        {
            try { Scan(); }
            catch (Exception) { /* surfaced through LastError */ }
            finally { Interlocked.Exchange(ref _scanning, 0); }
        });
    }

    public (List<UsagePoint> Days, long Updated) LastDays(int count)
    {
        lock (_gate)
        {
            _store ??= new Store();
            var today = DateOnly.FromDateTime(DateTime.Now);
            var from = today.AddDays(-(count - 1));
            var rows = _store.Days(from, today);
            var byDay = rows.ToDictionary(d => d.Day, d => d.Total);
            var list = new List<UsagePoint>(count);
            for (var i = 0; i < count; i++)
            {
                var day = from.AddDays(i);
                var key = Store.Iso(day);
                list.Add(new UsagePoint { Date = key, Tokens = byDay.TryGetValue(key, out var v) ? v : 0 });
            }
            return (list, DateTimeOffset.UtcNow.ToUnixTimeMilliseconds());
        }
    }

    public string DaysJson(int count)
    {
        var (days, updated) = LastDays(count);
        return JsonSerializer.Serialize(new { updated, days });
    }
}
