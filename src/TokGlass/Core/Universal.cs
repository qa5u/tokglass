using System.Diagnostics;
using System.Globalization;
using System.Text.Json;

namespace TokGlass.Core;

/// <summary>
/// Reads token records out of any agent's log files. OpenCode, Claude Code and
/// Codex have exact parsers; everything else in <see cref="Tools.All"/> lands
/// here, where usage-shaped JSON in .jsonl / .ndjson / .json files is picked up
/// without knowing the vendor's schema.
///
/// The rule is one record per usage-shaped object: an object that carries at
/// least two token counts (input / output / reasoning / cache read / cache
/// write, including the common variants) becomes a row, and its children are
/// not descended into, so totals are never counted twice. Model, timestamp,
/// session and project are inherited from whichever ancestor declared them.
/// </summary>
public sealed class UniversalScanner
{
    private readonly Pricing _pricing;

    private const int MaxFiles = 400;
    private const long MaxBytes = 48L * 1024 * 1024;
    private const long MaxJsonFileBytes = 8L * 1024 * 1024;
    private const long MaxFileBytes = 24L * 1024 * 1024;
    private const int MaxLineBytes = 2 * 1024 * 1024;
    private const int MaxRowsPerLine = 32;
    private const int MaxDepth = 16;

    public UniversalScanner(Pricing pricing) => _pricing = pricing;

    public SourceStatus Scan(Store store, ToolInfo tool, bool force)
    {
        var status = new SourceStatus { Id = tool.Id, Supported = true };
        var sw = Stopwatch.StartNew();
        try
        {
            var roots = Roots(tool);
            if (roots.Count == 0) return status;
            status.Detected = true;

            var files = new List<FileEntry>(MaxFiles);
            foreach (var root in roots)
            {
                if (File.Exists(root))
                {
                    var fi = new FileInfo(root);
                    if (Candidate(root)) files.Add(new FileEntry(root, fi.Length, fi.LastWriteTimeUtc.Ticks));
                }
                else Collect(root, files, 0);
            }
            files.Sort((a, b) => b.Mtime.CompareTo(a.Mtime));

            var budget = MaxBytes;
            var batch = new List<UsageRow>(1024);

            foreach (var f in files)
            {
                if (budget <= 0) break;
                if (f.Len <= 0 || f.Len > MaxFileBytes) continue;
                if (!force && store.GetFile(f.Path) is { } k && k.Len == f.Len && k.Mtime == f.Mtime)
                    continue;

                try
                {
                    status.Rows += ReadFile(store, tool, f, batch);
                    store.SetFile(f.Path, f.Len, f.Mtime);
                }
                catch (IOException) { /* still being written; next scan */ }
                catch (UnauthorizedAccessException) { }

                budget -= f.Len;
            }

            if (batch.Count > 0) store.Upsert(batch);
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

    // ------------------------------------------------------------------ files

    private readonly record struct FileEntry(string Path, long Len, long Mtime);

    private static readonly string[] Extensions = { ".jsonl", ".ndjson", ".json" };

    private static bool Candidate(string path)
    {
        var ext = Path.GetExtension(path);
        return Extensions.Any(e => ext.Equals(e, StringComparison.OrdinalIgnoreCase));
    }

    private static void Collect(string dir, List<FileEntry> files, int depth)
    {
        if (depth > 7 || files.Count >= MaxFiles) return;
        try
        {
            foreach (var file in Directory.EnumerateFiles(dir))
            {
                if (files.Count >= MaxFiles) return;
                if (!Candidate(file)) continue;
                try
                {
                    var fi = new FileInfo(file);
                    files.Add(new FileEntry(file, fi.Length, fi.LastWriteTimeUtc.Ticks));
                }
                catch (Exception) { }
            }
            foreach (var sub in Directory.EnumerateDirectories(dir))
            {
                if (files.Count >= MaxFiles) return;
                var name = Path.GetFileName(sub);
                if (name.Equals("node_modules", StringComparison.OrdinalIgnoreCase)) continue;
                if (name.Equals(".git", StringComparison.OrdinalIgnoreCase)) continue;
                if (name.Equals("bin", StringComparison.OrdinalIgnoreCase)) continue;
                if (name.Equals("obj", StringComparison.OrdinalIgnoreCase)) continue;
                Collect(sub, files, depth + 1);
            }
        }
        catch (Exception) { }
    }

    private static List<string> Roots(ToolInfo tool)
    {
        var roots = new List<string>(tool.Roots.Length);
        foreach (var raw in tool.Roots)
        {
            var path = Paths.Expand(raw).TrimEnd('\\', '/');
            if (path.Length == 0) continue;
            if (!Directory.Exists(path) && !File.Exists(path)) continue;
            var nested = roots.Any(r => path.StartsWith(r + Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase));
            if (nested) continue;
            roots.Add(path);
        }
        return roots;
    }

    private int ReadFile(Store store, ToolInfo tool, FileEntry file, List<UsageRow> batch)
    {
        var fallback = file.Mtime > 0
            ? new DateTimeOffset(new DateTime(file.Mtime, DateTimeKind.Utc)).ToUnixTimeMilliseconds()
            : DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
        var fileId = Hash(file.Path);
        var rows = 0;
        var isJson = file.Path.EndsWith(".json", StringComparison.OrdinalIgnoreCase);

        if (isJson)
        {
            if (file.Len > MaxJsonFileBytes) return 0;
            var bytes = File.ReadAllBytes(file.Path);
            rows = HarvestDoc(bytes, 0, tool, fileId, fallback, store, batch);
            return rows;
        }

        using var stream = new FileStream(file.Path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite,
            64 * 1024, FileOptions.SequentialScan);
        var number = 0;
        ReadLines(stream, span =>
        {
            number++;
            if (!MentionsTokens(span)) return;
            rows += HarvestDoc(span.ToArray(), number, tool, fileId, fallback, store, batch);
        });
        return rows;
    }

    private int HarvestDoc(byte[] bytes, int lineNo, ToolInfo tool, string fileId, long fallback,
        Store store, List<UsageRow> batch)
    {
        JsonDocument doc;
        try { doc = JsonDocument.Parse(bytes); }
        catch (JsonException) { return 0; }

        using (doc)
        {
            var line = new LineContext(tool.Id, fileId, fallback) { No = lineNo };
            Harvest(doc.RootElement, "", new Ctx { Ts = fallback }, line, 0);
            if (line.Rows.Count == 0) return 0;
            batch.AddRange(line.Rows);
            if (batch.Count >= 1024)
            {
                store.Upsert(batch);
                batch.Clear();
            }
            return line.Rows.Count;
        }
    }

    private sealed class LineContext
    {
        public LineContext(string tool, string fileId, long fallback)
        {
            Tool = tool;
            FileId = fileId;
            Fallback = fallback;
        }

        public string Tool { get; }
        public string FileId { get; }
        public long Fallback { get; }
        public int No { get; set; }
        public int Ordinal { get; set; }
        public List<UsageRow> Rows { get; } = new(4);
    }

    /// <summary>A cheap check before paying for a JSON parse of the line.</summary>
    private static bool MentionsTokens(ReadOnlySpan<byte> line)
    {
        if (line.Length < 16) return false;
        return line.IndexOf("token"u8) >= 0
            || line.IndexOf("usage"u8) >= 0
            || line.IndexOf("cache"u8) >= 0
            || line.IndexOf("prompt_tokens"u8) >= 0
            || line.IndexOf("completion"u8) >= 0;
    }

    private delegate void LineHandler(ReadOnlySpan<byte> span);

    private static void ReadLines(Stream stream, LineHandler handle)
    {
        var buffer = new byte[64 * 1024];
        var line = new byte[MaxLineBytes];
        var length = 0;
        var overflow = false;

        void Append(byte[] source, int start, int count)
        {
            if (overflow || count <= 0) return;
            if (length + count > MaxLineBytes)
            {
                overflow = true;
                return;
            }
            Buffer.BlockCopy(source, start, line, length, count);
            length += count;
        }

        int read;
        while ((read = stream.Read(buffer, 0, buffer.Length)) > 0)
        {
            var start = 0;
            for (var i = 0; i < read; i++)
            {
                if (buffer[i] != (byte)'\n') continue;
                Append(buffer, start, i - start);
                if (!overflow)
                {
                    var end = length;
                    if (end > 0 && line[end - 1] == (byte)'\r') end--;
                    handle(new ReadOnlySpan<byte>(line, 0, end));
                }
                length = 0;
                overflow = false;
                start = i + 1;
            }
            Append(buffer, start, read - start);
        }

        if (!overflow && length > 0)
        {
            var end = length;
            if (end > 0 && line[end - 1] == (byte)'\r') end--;
            handle(new ReadOnlySpan<byte>(line, 0, end));
        }
    }

    // --------------------------------------------------------------- records

    private enum Kind { None, Input, Output, Reasoning, CacheRead, CacheWrite }

    private struct Ctx
    {
        public string Model;
        public string Provider;
        public string Session;
        public string Project;
        public long Ts;
    }

    private struct Rec
    {
        public Ctx Ctx;
        public long In, Out, Reason, CacheRead, CacheWrite;
        public int Seen;   // bit mask of token kinds, so duplicates don't inflate
        public int Kinds;
        public bool OpenAi; // prompt/completion style: input already contains cache reads

        public void Set(Kind kind, long value)
        {
            var bit = 1 << (int)kind;
            if ((Seen & bit) != 0)
            {
                // keep the larger of two spellings of the same number
                switch (kind)
                {
                    case Kind.Input: In = Math.Max(In, value); break;
                    case Kind.Output: Out = Math.Max(Out, value); break;
                    case Kind.Reasoning: Reason = Math.Max(Reason, value); break;
                    case Kind.CacheRead: CacheRead = Math.Max(CacheRead, value); break;
                    case Kind.CacheWrite: CacheWrite = Math.Max(CacheWrite, value); break;
                }
                return;
            }
            Seen |= bit;
            Kinds++;
            switch (kind)
            {
                case Kind.Input: In = value; break;
                case Kind.Output: Out = value; break;
                case Kind.Reasoning: Reason = value; break;
                case Kind.CacheRead: CacheRead = value; break;
                case Kind.CacheWrite: CacheWrite = value; break;
            }
        }
    }

    private void Harvest(JsonElement el, string parent, Ctx ctx, LineContext line, int depth)
    {
        if (depth > MaxDepth) return;

        if (el.ValueKind == JsonValueKind.Array)
        {
            foreach (var item in el.EnumerateArray())
                Harvest(item, parent, ctx, line, depth + 1);
            return;
        }
        if (el.ValueKind != JsonValueKind.Object) return;

        var rec = new Rec { Ctx = ctx };

        foreach (var property in el.EnumerateObject())
        {
            var key = Norm(property.Name);
            var kind = Classify(key, parent);
            if (kind != Kind.None)
            {
                if (Number(property.Value, out var value) && value >= 0) rec.Set(kind, value);
                if (key is "prompttokens" or "completiontokens" or "prompttokencount" or "completiontokencount")
                    rec.OpenAi = true;
                continue;
            }

            if (property.Value.ValueKind == JsonValueKind.Object && CacheContainer(key))
            {
                ReadCacheContainer(property.Value, ref rec);
                continue;
            }

            switch (key)
            {
                case "model" or "modelid" or "modelname" or "modelkey":
                    if (property.Value.ValueKind == JsonValueKind.String) rec.Ctx.Model = Text(property.Value);
                    else if (property.Value.ValueKind == JsonValueKind.Object)
                    {
                        foreach (var inner in property.Value.EnumerateObject())
                        {
                            var ik = Norm(inner.Name);
                            if (ik is "id" or "name" or "model" && inner.Value.ValueKind == JsonValueKind.String)
                            {
                                rec.Ctx.Model = Text(inner.Value);
                                break;
                            }
                        }
                    }
                    break;

                case "provider" or "providerid" or "vendor" or "apiprovider":
                    if (property.Value.ValueKind == JsonValueKind.String) rec.Ctx.Provider = Text(property.Value);
                    break;

                case "session" or "sessionid" or "conversationid" or "threadid" or "chatid" or "taskid":
                    if (property.Value.ValueKind == JsonValueKind.String) rec.Ctx.Session = Text(property.Value);
                    break;

                case "cwd" or "project" or "projectpath" or "workspacename" or "workspace" or "worktree" or "directory" or "repo" or "repository":
                    if (property.Value.ValueKind == JsonValueKind.String)
                    {
                        var v = Text(property.Value);
                        if (v.Length > 0) rec.Ctx.Project = Project(v);
                    }
                    break;

                case "timestamp" or "ts" or "time" or "date" or "datetime" or "created" or "createdat" or "createdtime" or "completed" or "completedat" or "updated" or "updatedat":
                {
                    var ts = TimeDeep(property.Value);
                    if (ts > 0) rec.Ctx.Ts = ts;
                    break;
                }
            }
        }

        var emit = rec.Kinds >= 2
            || (rec.Kinds == 1 && (!string.IsNullOrEmpty(rec.Ctx.Model) || rec.Ctx.Ts != ctx.Ts
                || parent is "usage" or "tokens" or "tokenusage" or "tokencount" or "usageinfo"));

        if (emit)
        {
            Emit(rec, line);
            return;
        }

        foreach (var property in el.EnumerateObject())
        {
            var value = property.Value;
            if (value.ValueKind is JsonValueKind.Object or JsonValueKind.Array)
                Harvest(value, Norm(property.Name), rec.Ctx, line, depth + 1);
        }
    }

    private void Emit(Rec rec, LineContext line)
    {
        if (line.Rows.Count >= MaxRowsPerLine) return;

        var input = rec.In;
        if (rec.OpenAi && rec.CacheRead > 0) input = Math.Max(0, input - rec.CacheRead);

        var total = input + rec.Out + rec.Reason + rec.CacheRead + rec.CacheWrite;
        if (total <= 0) return;

        var ts = rec.Ctx.Ts > 0 ? rec.Ctx.Ts : line.Fallback;
        var local = DateTimeOffset.FromUnixTimeMilliseconds(ts).LocalDateTime;
        var model = rec.Ctx.Model ?? "";
        var cost = _pricing.Cost(model, input, rec.Out, rec.Reason, rec.CacheRead, rec.CacheWrite, 0);

        line.Rows.Add(new UsageRow(
            $"{line.Tool}:{line.FileId}:{line.No}:{line.Ordinal++}",
            line.Tool,
            rec.Ctx.Session ?? "",
            string.IsNullOrEmpty(rec.Ctx.Project) ? "(unknown)" : rec.Ctx.Project,
            model,
            rec.Ctx.Provider ?? "",
            ts,
            local.Hour,
            local.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture),
            input, rec.Out, rec.Reason, rec.CacheRead, rec.CacheWrite,
            cost));
    }

    private static void ReadCacheContainer(JsonElement obj, ref Rec rec)
    {
        foreach (var property in obj.EnumerateObject())
        {
            var key = Norm(property.Name);
            var kind = Classify(key, "cache");
            if (kind == Kind.None) continue;
            if (Number(property.Value, out var value) && value >= 0) rec.Set(kind, value);
        }
    }

    // ----------------------------------------------------------- key handling

    private static string Norm(string key)
    {
        Span<char> buffer = key.Length <= 64 ? stackalloc char[64] : new char[key.Length];
        var n = 0;
        foreach (var ch in key)
        {
            if (ch is '_' or '-' or '.' or ' ' or '/') continue;
            if (ch >= 'A' && ch <= 'Z') buffer[n++] = (char)(ch + 32);
            else if ((ch >= 'a' && ch <= 'z') || (ch >= '0' && ch <= '9')) buffer[n++] = ch;
        }
        return new string(buffer[..n]);
    }

    private static Kind Classify(string key, string parent)
    {
        if (parent is "cache" or "cached" or "cacheusage" or "cachetokens" or "cachebreakdown" or "cachedtokens")
        {
            if (key is "read" or "input" or "cached" or "hit" or "readtokens" or "hittokens" or "cachedtokens")
                return Kind.CacheRead;
            if (key is "write" or "creation" or "created" or "output" or "miss" or "writetokens")
                return Kind.CacheWrite;
        }

        switch (key)
        {
            case "input":
            case "inputtokens":
            case "inputtokencount":
            case "prompttokens":
            case "prompttokencount":
            case "tokensinput":
            case "tokensin":
            case "freshinputtokens":
            case "uncachedinputtokens":
                return Kind.Input;

            case "output":
            case "outputtokens":
            case "outputtokencount":
            case "completiontokens":
            case "completiontokencount":
            case "tokensoutput":
            case "tokensout":
            case "generatedtokens":
                return Kind.Output;

            case "reasoning":
            case "reasoningtokens":
            case "reasoningtokencount":
            case "reasoningoutputtokens":
            case "thoughtstokens":
                return Kind.Reasoning;

            case "cacheread":
            case "cachereadtokens":
            case "cachereadinputtokens":
            case "cachedinputtokens":
            case "cachedtokens":
            case "cachehittokens":
            case "promptcachehittokens":
                return Kind.CacheRead;

            case "cachewrite":
            case "cachewritetokens":
            case "cachecreationinputtokens":
            case "cachecreationtokens":
            case "cachemisstokens":
            case "promptcachemisstokens":
                return Kind.CacheWrite;
        }
        return Kind.None;
    }

    private static bool CacheContainer(string key) =>
        key is "cache" or "cached" or "cacheusage" or "cachetokens" or "cachebreakdown"
            or "prompttokensdetails" or "inputtokensdetails" or "tokensdetails" or "usagebreakdown";

    private static bool Number(JsonElement value, out long number)
    {
        number = 0;
        switch (value.ValueKind)
        {
            case JsonValueKind.Number:
                if (value.TryGetInt64(out number)) return true;
                if (value.TryGetDouble(out var d)) { number = (long)Math.Round(d); return true; }
                return false;
            case JsonValueKind.String:
                return long.TryParse(value.GetString(), NumberStyles.Integer, CultureInfo.InvariantCulture, out number);
            default:
                return false;
        }
    }

    private static long Time(JsonElement value)
    {
        switch (value.ValueKind)
        {
            case JsonValueKind.Number:
                if (value.TryGetDouble(out var d) && d > 0) return Scale(d);
                return 0;
            case JsonValueKind.String:
            {
                var s = value.GetString();
                if (string.IsNullOrEmpty(s)) return 0;
                if (long.TryParse(s, NumberStyles.Integer, CultureInfo.InvariantCulture, out var l)) return Scale(l);
                if (DateTimeOffset.TryParse(s, CultureInfo.InvariantCulture, DateTimeStyles.AssumeLocal, out var dto))
                    return dto.ToUnixTimeMilliseconds();
                return 0;
            }
            default:
                return 0;
        }
    }

    /// <summary>Seconds, milliseconds or microseconds, normalised to milliseconds.</summary>
    private static long Scale(double value) => value switch
    {
        <= 0 => 0,
        < 1e11 => (long)(value * 1000),          // seconds
        < 1e14 => (long)value,                   // milliseconds
        _ => (long)(value / 1000),               // microseconds
    };

    /// <summary>
    /// Many tools nest the clock one level down ({ time: { created } },
    /// { metadata: { timestamp } }), so look inside a timestamp object too.
    /// </summary>
    private static long TimeDeep(JsonElement value)
    {
        if (value.ValueKind != JsonValueKind.Object) return Time(value);

        long best = 0;
        foreach (var property in value.EnumerateObject())
        {
            var key = Norm(property.Name);
            if (key is not ("created" or "createdat" or "completed" or "completedat" or "timestamp" or "ts" or "time" or "date" or "updated" or "updatedat"))
                continue;
            var ts = Time(property.Value);
            if (ts > best) best = ts;
        }
        return best;
    }

    private static string Text(JsonElement value) => value.GetString() ?? "";

    private static string Project(string path)
    {
        var trimmed = path.Replace('/', '\\').TrimEnd('\\');
        var name = Path.GetFileName(trimmed);
        return string.IsNullOrWhiteSpace(name) ? "(unknown)" : name;
    }

    private static string Hash(string path)
    {
        // FNV-1a: stable across runs and cheap, so re-scans overwrite the same rows
        var hash = 14695981039346656037UL;
        foreach (var ch in path)
        {
            hash ^= char.ToLowerInvariant(ch);
            hash *= 1099511628211UL;
        }
        return hash.ToString("x16", CultureInfo.InvariantCulture);
    }
}
