using System.Text.Json;

namespace TokGlass.Core;

/// <summary>
/// Single-pass probes over one JSON document. They never allocate the document,
/// never touch `content`, and stop reading as soon as the object ends.
/// This is why a cold scan of 411 MB of OpenCode messages stays in the seconds.
/// </summary>
internal static class Probe
{
    internal struct Msg
    {
        public Msg() { }

        public long Created, Completed, Updated;
        public long Input, Output, Reasoning, CacheRead, CacheWrite;
        public double Cost;
        public string Model = "";
        public string Provider = "";
        public bool HasTokens;
    }

    /// <summary>OpenCode session_message.data</summary>
    public static bool OpenCode(ReadOnlySpan<byte> utf8, out Msg m)
    {
        m = default;
        var r = new Utf8JsonReader(utf8, new JsonReaderOptions { CommentHandling = JsonCommentHandling.Skip });
        if (!r.Read() || r.TokenType != JsonTokenType.StartObject) return false;

        while (r.Read())
        {
            if (r.TokenType == JsonTokenType.EndObject) break;
            if (r.TokenType != JsonTokenType.PropertyName) return false;

            if (r.ValueTextEquals("time"u8))
            {
                r.Read();
                if (r.TokenType == JsonTokenType.StartObject) ReadTime(ref r, ref m);
            }
            else if (r.ValueTextEquals("tokens"u8))
            {
                r.Read();
                if (r.TokenType == JsonTokenType.StartObject) ReadTokens(ref r, ref m);
            }
            else if (r.ValueTextEquals("model"u8))
            {
                r.Read();
                if (r.TokenType == JsonTokenType.StartObject) ReadModel(ref r, ref m);
            }
            else if (r.ValueTextEquals("cost"u8))
            {
                r.Read();
                if (r.TokenType == JsonTokenType.Number) m.Cost = r.GetDouble();
            }
            else
            {
                r.Read();
                r.Skip();
            }
        }
        return true;
    }

    private static void ReadTime(ref Utf8JsonReader r, ref Msg m)
    {
        while (r.Read())
        {
            if (r.TokenType == JsonTokenType.EndObject) break;
            if (r.TokenType != JsonTokenType.PropertyName) break;
            if (r.ValueTextEquals("created"u8)) { r.Read(); if (r.TokenType == JsonTokenType.Number) m.Created = r.GetInt64(); }
            else if (r.ValueTextEquals("completed"u8)) { r.Read(); if (r.TokenType == JsonTokenType.Number) m.Completed = r.GetInt64(); }
            else if (r.ValueTextEquals("updated"u8)) { r.Read(); if (r.TokenType == JsonTokenType.Number) m.Updated = r.GetInt64(); }
            else { r.Read(); r.Skip(); }
        }
    }

    private static void ReadTokens(ref Utf8JsonReader r, ref Msg m)
    {
        while (r.Read())
        {
            if (r.TokenType == JsonTokenType.EndObject) break;
            if (r.TokenType != JsonTokenType.PropertyName) break;
            if (r.ValueTextEquals("input"u8)) { r.Read(); if (r.TokenType == JsonTokenType.Number) m.Input = r.GetInt64(); m.HasTokens = true; }
            else if (r.ValueTextEquals("output"u8)) { r.Read(); if (r.TokenType == JsonTokenType.Number) m.Output = r.GetInt64(); m.HasTokens = true; }
            else if (r.ValueTextEquals("reasoning"u8)) { r.Read(); if (r.TokenType == JsonTokenType.Number) m.Reasoning = r.GetInt64(); m.HasTokens = true; }
            else if (r.ValueTextEquals("cache"u8))
            {
                r.Read();
                if (r.TokenType == JsonTokenType.StartObject)
                {
                    while (r.Read())
                    {
                        if (r.TokenType == JsonTokenType.EndObject) break;
                        if (r.TokenType != JsonTokenType.PropertyName) break;
                        if (r.ValueTextEquals("read"u8)) { r.Read(); if (r.TokenType == JsonTokenType.Number) m.CacheRead = r.GetInt64(); m.HasTokens = true; }
                        else if (r.ValueTextEquals("write"u8)) { r.Read(); if (r.TokenType == JsonTokenType.Number) m.CacheWrite = r.GetInt64(); m.HasTokens = true; }
                        else { r.Read(); r.Skip(); }
                    }
                }
            }
            else { r.Read(); r.Skip(); }
        }
    }

    private static void ReadModel(ref Utf8JsonReader r, ref Msg m)
    {
        while (r.Read())
        {
            if (r.TokenType == JsonTokenType.EndObject) break;
            if (r.TokenType != JsonTokenType.PropertyName) break;
            if (r.ValueTextEquals("id"u8)) { r.Read(); if (r.TokenType == JsonTokenType.String) m.Model = r.GetString() ?? ""; }
            else if (r.ValueTextEquals("providerID"u8)) { r.Read(); if (r.TokenType == JsonTokenType.String) m.Provider = r.GetString() ?? ""; }
            else { r.Read(); r.Skip(); }
        }
    }

    /// <summary>Claude Code transcript line: {type, message:{model,usage}, timestamp, sessionId, cwd, uuid}</summary>
    public static bool ClaudeLine(ReadOnlySpan<byte> utf8, out Msg m, out string session, out string cwd, out string uuid, out string type)
    {
        m = default; session = ""; cwd = ""; uuid = ""; type = "";
        var r = new Utf8JsonReader(utf8, new JsonReaderOptions { CommentHandling = JsonCommentHandling.Skip });
        if (!r.Read() || r.TokenType != JsonTokenType.StartObject) return false;

        while (r.Read())
        {
            if (r.TokenType == JsonTokenType.EndObject) break;
            if (r.TokenType != JsonTokenType.PropertyName) return false;

            if (r.ValueTextEquals("type"u8)) { r.Read(); if (r.TokenType == JsonTokenType.String) type = r.GetString() ?? ""; }
            else if (r.ValueTextEquals("timestamp"u8))
            {
                r.Read();
                if (r.TokenType == JsonTokenType.String &&
                    DateTimeOffset.TryParse(r.GetString(), out var dto))
                    m.Created = dto.ToUnixTimeMilliseconds();
            }
            else if (r.ValueTextEquals("sessionId"u8)) { r.Read(); if (r.TokenType == JsonTokenType.String) session = r.GetString() ?? ""; }
            else if (r.ValueTextEquals("cwd"u8)) { r.Read(); if (r.TokenType == JsonTokenType.String) cwd = r.GetString() ?? ""; }
            else if (r.ValueTextEquals("uuid"u8)) { r.Read(); if (r.TokenType == JsonTokenType.String) uuid = r.GetString() ?? ""; }
            else if (r.ValueTextEquals("message"u8))
            {
                r.Read();
                if (r.TokenType == JsonTokenType.StartObject) ReadClaudeMessage(ref r, ref m);
            }
            else { r.Read(); r.Skip(); }
        }
        return true;
    }

    private static void ReadClaudeMessage(ref Utf8JsonReader r, ref Msg m)
    {
        while (r.Read())
        {
            if (r.TokenType == JsonTokenType.EndObject) break;
            if (r.TokenType != JsonTokenType.PropertyName) break;

            if (r.ValueTextEquals("model"u8)) { r.Read(); if (r.TokenType == JsonTokenType.String) m.Model = r.GetString() ?? ""; }
            else if (r.ValueTextEquals("usage"u8))
            {
                r.Read();
                if (r.TokenType != JsonTokenType.StartObject) continue;
                while (r.Read())
                {
                    if (r.TokenType == JsonTokenType.EndObject) break;
                    if (r.TokenType != JsonTokenType.PropertyName) break;
                    if (r.ValueTextEquals("input_tokens"u8)) { r.Read(); if (r.TokenType == JsonTokenType.Number) m.Input = r.GetInt64(); }
                    else if (r.ValueTextEquals("output_tokens"u8)) { r.Read(); if (r.TokenType == JsonTokenType.Number) m.Output = r.GetInt64(); }
                    else if (r.ValueTextEquals("cache_read_input_tokens"u8)) { r.Read(); if (r.TokenType == JsonTokenType.Number) m.CacheRead = r.GetInt64(); }
                    else if (r.ValueTextEquals("cache_creation_input_tokens"u8)) { r.Read(); if (r.TokenType == JsonTokenType.Number) m.CacheWrite = r.GetInt64(); }
                    else { r.Read(); r.Skip(); }
                }
                m.HasTokens = true;
            }
            else { r.Read(); r.Skip(); }
        }
    }
}
