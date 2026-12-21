using System.Diagnostics;
using System.Globalization;
using System.Text;
using Microsoft.Data.Sqlite;

namespace TokGlass.Core;

public sealed class SourceStatus
{
    public string Id { get; init; } = "";
    public bool Detected { get; set; }
    public bool Supported { get; set; }
    public int Rows { get; set; }
    public long Ms { get; set; }
    public string? Error { get; set; }
}

public sealed class ScanReport
{
    public List<SourceStatus> Sources { get; } = new();
    public long DurationMs { get; set; }
    public int Rows { get; set; }
    public bool Cold { get; set; }
}

/// <summary>
/// Turns every agent's on-disk history into rows in our store. Incremental:
/// SQLite sources use a time cursor, transcript files use (length, mtime),
/// so a normal refresh touches only what changed since the last scan.
/// </summary>
public sealed class Scanner
{
    private readonly Pricing _pricing;
    private readonly UniversalScanner _universal;

    public Scanner(Pricing pricing)
    {
        _pricing = pricing;
        _universal = new UniversalScanner(pricing);
    }

    public ScanReport Scan(Store store, Action<string>? progress = null, bool force = false)
    {
        var report = new ScanReport();
        var sw = Stopwatch.StartNew();
        var firstRun = store.GetMeta("cursor:opencode") is null;

        progress?.Invoke("Reading OpenCode");
        var oc = ScanOpenCode(store, force);
        report.Sources.Add(oc);

        progress?.Invoke("Reading Claude Code");
        var cc = ScanClaude(store, force);
        report.Sources.Add(cc);

        progress?.Invoke("Reading Codex");
        var cx = ScanCodex(store, force);
        report.Sources.Add(cx);

        foreach (var tool in Tools.All)
        {
            if (report.Sources.Any(s => s.Id == tool.Id)) continue;
            progress?.Invoke("Reading " + tool.Name);
            report.Sources.Add(_universal.Scan(store, tool, force));
        }

        report.Rows = report.Sources.Sum(s => s.Rows);
        report.Cold = firstRun;
        report.DurationMs = sw.ElapsedMilliseconds;
        store.SetMeta("last_scan", DateTimeOffset.UtcNow.ToUnixTimeSeconds().ToString());
        return report;
    }

    // ---------------------------------------------------------------- OpenCode

    private static string? OpencodeDb()
    {
        var direct = Environment.GetEnvironmentVariable("OPENCODE_DATA_DIR");
        if (!string.IsNullOrEmpty(direct))
        {
            var p = Path.Combine(direct, "opencode.db");
            if (File.Exists(p)) return p;
        }
        var xdg = Environment.GetEnvironmentVariable("XDG_DATA_HOME");
        if (!string.IsNullOrEmpty(xdg))
        {
            var p = Path.Combine(xdg, "opencode", "opencode.db");
            if (File.Exists(p)) return p;
        }
        var home = Path.Combine(Paths.Home, ".local", "share", "opencode", "opencode.db");
        return File.Exists(home) ? home : null;
    }

    private static SqliteConnection OpenShared(string path, bool allowWrite)
    {
        try
        {
            var ro = new SqliteConnection($"Data Source={path};Mode=ReadOnly;Cache=Private;Pooling=False");
            ro.Open();
            return ro;
        }
        catch when (allowWrite)
        {
            // WAL databases occasionally refuse read-only attachment; a plain
            // read-write handle is still safe because we only ever SELECT.
            var rw = new SqliteConnection($"Data Source={path};Mode=ReadWrite;Cache=Private;Pooling=False");
            rw.Open();
            return rw;
        }
    }

    private SourceStatus ScanOpenCode(Store store, bool force)
    {
        var status = new SourceStatus { Id = "opencode", Supported = true };
        var sw = Stopwatch.StartNew();
        var dbPath = OpencodeDb();
        if (dbPath is null) return status;
        status.Detected = true;

        try
        {
            using var conn = OpenShared(dbPath, allowWrite: true);

            var hasV2 = TableExists(conn, "session_message");
            if (!hasV2)
            {
                status.Error = "OpenCode schema not recognised";
                return status;
            }

            // session -> project folder
            var projects = new Dictionary<string, string>(StringComparer.Ordinal);
            using (var pcmd = conn.CreateCommand())
            {
                pcmd.CommandText = "select id, coalesce(nullif(name,''), worktree, '') from project";
                using var pr = pcmd.ExecuteReader();
                while (pr.Read())
                {
                    var id = pr.GetString(0);
                    var label = pr.GetString(1);
                    if (string.IsNullOrEmpty(label)) continue;
                    var name = Path.GetFileName(label.Replace('/', '\\').TrimEnd('\\'));
                    projects[id] = string.IsNullOrWhiteSpace(name) ? label : name;
                }
            }

            var sessionProject = new Dictionary<string, string>(StringComparer.Ordinal);
            using (var scmd = conn.CreateCommand())
            {
                scmd.CommandText = "select id, project_id, coalesce(directory,'') from session_v2";
                using var sr = scmd.ExecuteReader();
                while (sr.Read())
                {
                    var sid = sr.GetString(0);
                    var pid = sr.GetString(1);
                    var dir = sr.GetString(2);
                    string label = "";
                    if (projects.TryGetValue(pid, out var pname)) label = pname;
                    if (string.IsNullOrEmpty(label) && !string.IsNullOrEmpty(dir))
                        label = Path.GetFileName(dir.Replace('/', '\\').TrimEnd('\\'));
                    sessionProject[sid] = string.IsNullOrEmpty(label) ? "(no project)" : label;
                }
            }

            var cursorKey = "cursor:opencode";
            var cursor = force ? 0L : long.TryParse(store.GetMeta(cursorKey), out var c) ? c : 0L;
            long maxSeen = cursor;

            using var cmd = conn.CreateCommand();
            cmd.CommandText = """
                select id, session_id, time_created, time_updated, cast(data as blob)
                from session_message
                where type='assistant' and time_updated >= $c
                order by time_updated
                """;
            cmd.Parameters.AddWithValue("$c", cursor);

            var batch = new List<UsageRow>(8192);
            using var rd = cmd.ExecuteReader();
            while (rd.Read())
            {
                var id = rd.GetString(0);
                var sid = rd.GetString(1);
                var created = rd.GetInt64(2);
                var updated = rd.GetInt64(3);
                if (updated > maxSeen) maxSeen = updated;

                // read the JSON as raw UTF-8 bytes straight out of SQLite: no
                // string materialisation, no UTF-16 round trip
                var len = (int)rd.GetBytes(4, 0, null, 0, 0);
                if (len <= 0) continue;
                var buf = System.Buffers.ArrayPool<byte>.Shared.Rent(len);
                try
                {
                    rd.GetBytes(4, 0, buf, 0, len);
                    if (!Probe.OpenCode(buf.AsSpan(0, len), out var m)) continue;
                    if (!m.HasTokens) continue;
                    if (m.Input + m.Output + m.Reasoning + m.CacheRead + m.CacheWrite == 0) continue;

                    var ts = m.Completed > 0 ? m.Completed : (m.Created > 0 ? m.Created : created);
                    var local = DateTimeOffset.FromUnixTimeMilliseconds(ts).LocalDateTime;
                    var day = local.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture);
                    var project = sessionProject.TryGetValue(sid, out var proj) ? proj : "(no project)";
                    var cost = _pricing.Cost(m.Model, m.Input, m.Output, m.Reasoning, m.CacheRead, m.CacheWrite, m.Cost);

                    batch.Add(new UsageRow(
                        "opencode:" + id, "opencode", sid, project, m.Model, m.Provider,
                        ts, local.Hour, day,
                        m.Input, m.Output, m.Reasoning, m.CacheRead, m.CacheWrite, cost));
                }
                finally
                {
                    System.Buffers.ArrayPool<byte>.Shared.Return(buf);
                }

                if (batch.Count >= 8192)
                {
                    store.Upsert(batch);
                    status.Rows += batch.Count;
                    batch.Clear();
                }
            }
            if (batch.Count > 0)
            {
                store.Upsert(batch);
                status.Rows += batch.Count;
            }

            store.SetMeta(cursorKey, maxSeen.ToString());
        }
        catch (Exception ex)
        {
            status.Error = ex.Message;
        }
        finally
        {
            status.Ms = sw.ElapsedMilliseconds;
        }
        return status;
    }

    private static bool TableExists(SqliteConnection conn, string name)
    {
        using var cmd = conn.CreateCommand();
        cmd.CommandText = "select count(*) from sqlite_master where type='table' and name=$n";
        cmd.Parameters.AddWithValue("$n", name);
        return Convert.ToInt64(cmd.ExecuteScalar()) > 0;
    }

    // ------------------------------------------------------------- Claude Code

    private SourceStatus ScanClaude(Store store, bool force)
    {
        var status = new SourceStatus { Id = "claude-code", Supported = true };
        var sw = Stopwatch.StartNew();
        var root = Path.Combine(Paths.Home, ".claude", "projects");
        if (!Directory.Exists(root)) return status;
        status.Detected = true;

        try
        {
            var files = Directory.EnumerateFiles(root, "*.jsonl", SearchOption.AllDirectories).ToList();
            var batch = new List<UsageRow>(512);
            foreach (var file in files)
            {
                try
                {
                    var fi = new FileInfo(file);
                    var known = store.GetFile(file);
                    long offset = 0;
                    if (!force && known is { } k && k.Len <= fi.Length && k.Len > 0)
                    {
                        if (k.Len == fi.Length && k.Mtime == fi.LastWriteTimeUtc.Ticks) continue;
                        offset = k.Len;
                    }

                    using var fs = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
                    fs.Seek(offset, SeekOrigin.Begin);
                    using var reader = new StreamReader(fs, Encoding.UTF8);
                    string? line;
                    while ((line = reader.ReadLine()) is not null)
                    {
                        if (line.Length < 20) continue;
                        if (!line.Contains("\"usage\"", StringComparison.Ordinal)) continue;
                        var bytes = Encoding.UTF8.GetBytes(line);
                        if (!Probe.ClaudeLine(bytes, out var m, out var session, out var cwd, out var uuid, out var type))
                            continue;
                        if (!type.Equals("assistant", StringComparison.OrdinalIgnoreCase)) continue;
                        if (!m.HasTokens) continue;
                        if (m.Model.Contains("synthetic", StringComparison.OrdinalIgnoreCase)) continue;
                        if (m.Input + m.Output + m.CacheRead + m.CacheWrite == 0) continue;
                        if (m.Created == 0) continue;

                        var local = DateTimeOffset.FromUnixTimeMilliseconds(m.Created).LocalDateTime;
                        var day = local.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture);
                        var proj = string.IsNullOrEmpty(cwd)
                            ? "(no project)"
                            : Path.GetFileName(cwd.Replace('/', '\\').TrimEnd('\\'));
                        if (string.IsNullOrEmpty(proj)) proj = "(no project)";
                        var cost = _pricing.Cost(m.Model, m.Input, m.Output, 0, m.CacheRead, m.CacheWrite, 0);

                        var id = "claude:" + (string.IsNullOrEmpty(uuid) ? $"{Path.GetFileName(file)}:{m.Created}:{m.Input}" : uuid);
                        batch.Add(new UsageRow(id, "claude-code", session, proj, m.Model, "anthropic",
                            m.Created, local.Hour, day, m.Input, m.Output, 0, m.CacheRead, m.CacheWrite, cost));
                    }
                    store.SetFile(file, fi.Length, fi.LastWriteTimeUtc.Ticks);
                }
                catch (IOException) { /* file is being written; retry next scan */ }
                catch (UnauthorizedAccessException) { }
            }
            if (batch.Count > 0)
            {
                store.Upsert(batch);
                status.Rows = batch.Count;
            }
        }
        catch (Exception ex)
        {
            status.Error = ex.Message;
        }
        finally
        {
            status.Ms = sw.ElapsedMilliseconds;
        }
        return status;
    }

    // -------------------------------------------------------------------- Codex

    private SourceStatus ScanCodex(Store store, bool force)
    {
        var status = new SourceStatus { Id = "codex", Supported = true };
        var sw = Stopwatch.StartNew();
        var root = Path.Combine(Paths.Home, ".codex", "sessions");
        if (!Directory.Exists(root)) return status;
        status.Detected = true;

        try
        {
            var batch = new List<UsageRow>(512);
            foreach (var file in Directory.EnumerateFiles(root, "*.jsonl", SearchOption.AllDirectories))
            {
                try
                {
                    var fi = new FileInfo(file);
                    if (!force && store.GetFile(file) is { } k && k.Len == fi.Length && k.Mtime == fi.LastWriteTimeUtc.Ticks)
                        continue;

                    long prevIn = 0, prevCached = 0, prevOut = 0, prevReason = 0;
                    var idx = 0;
                    var sid = Path.GetFileNameWithoutExtension(file);
                    foreach (var line in File.ReadLines(file))
                    {
                        idx++;
                        if (!line.Contains("token_count", StringComparison.Ordinal)) continue;
                        using var doc = System.Text.Json.JsonDocument.Parse(line);
                        var rootEl = doc.RootElement;
                        if (!rootEl.TryGetProperty("payload", out var payload)) continue;
                        if (!payload.TryGetProperty("type", out var ptype) || ptype.GetString() != "token_count") continue;
                        if (!payload.TryGetProperty("info", out var info) || info.ValueKind != System.Text.Json.JsonValueKind.Object) continue;
                        if (!info.TryGetProperty("total_token_usage", out var tot)) continue;

                        long G(string n) => tot.TryGetProperty(n, out var v) && v.TryGetInt64(out var l) ? l : 0;
                        var inTok = G("input_tokens"); var cached = G("cached_input_tokens");
                        var outTok = G("output_tokens"); var reason = G("reasoning_output_tokens");

                        var dIn = Math.Max(0, inTok - prevIn);
                        var dCached = Math.Max(0, cached - prevCached);
                        var dOut = Math.Max(0, outTok - prevOut);
                        var dReason = Math.Max(0, reason - prevReason);
                        prevIn = inTok; prevCached = cached; prevOut = outTok; prevReason = reason;
                        if (dIn + dCached + dOut + dReason == 0) continue;

                        var ts = rootEl.TryGetProperty("timestamp", out var tse) && tse.ValueKind == System.Text.Json.JsonValueKind.String
                                 && DateTimeOffset.TryParse(tse.GetString(), out var dto)
                                 ? dto.ToUnixTimeMilliseconds() : DateTimeOffset.Now.ToUnixTimeMilliseconds();
                        var local = DateTimeOffset.FromUnixTimeMilliseconds(ts).LocalDateTime;
                        var day = local.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture);
                        var fresh = Math.Max(0, dIn - dCached);
                        var cost = _pricing.Cost("gpt-5-codex", fresh, dOut, dReason, dCached, 0, 0);

                        batch.Add(new UsageRow($"codex:{file}#{idx}", "codex", sid, "codex",
                            "gpt-5-codex", "openai", ts, local.Hour, day, fresh, dOut, dReason, dCached, 0, cost));
                    }
                    store.SetFile(file, fi.Length, fi.LastWriteTimeUtc.Ticks);
                }
                catch (Exception) { /* a partially written rollout file must not stop the scan */ }
            }
            if (batch.Count > 0)
            {
                store.Upsert(batch);
                status.Rows = batch.Count;
            }
        }
        catch (Exception ex)
        {
            status.Error = ex.Message;
        }
        finally
        {
            status.Ms = sw.ElapsedMilliseconds;
        }
        return status;
    }
}
