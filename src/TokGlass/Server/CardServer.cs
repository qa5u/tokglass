using System.Diagnostics;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;
using TokGlass.Core;

namespace TokGlass.Server;

/// <summary>
/// A tiny loopback HTTP/1.1 server (TcpListener, no URL ACL, no ASP.NET).
/// It serves the usage card and the two things a browser cannot do by itself:
/// the real numbers, and an ffmpeg encode of rendered frames.
/// </summary>
public sealed class CardServer : IDisposable
{
    private readonly TcpListener _listener;
    private readonly UsageService _usage;
    private readonly string _html;
    private readonly CancellationTokenSource _cts = new();
    private readonly object _exportGate = new();
    private string? _exportDir;
    private int _frameCount;
    private string _lastExport = "";

    public int Port { get; }
    public string Url => $"http://127.0.0.1:{Port}/";

    private static readonly Regex SafeName = new(@"^[A-Za-z0-9._-]+\.(mp4|gif|png)$", RegexOptions.Compiled);

    public CardServer(UsageService usage)
    {
        _usage = usage;
        var htmlPath = Path.Combine(AppContext.BaseDirectory, "Card", "tokglass.html");
        if (!File.Exists(htmlPath))
            throw new FileNotFoundException("Card page is missing from the install.", htmlPath);
        _html = File.ReadAllText(htmlPath);

        _listener = new TcpListener(IPAddress.Loopback, 0);
        _listener.Start();
        Port = ((IPEndPoint)_listener.LocalEndpoint).Port;
        _ = Task.Run(AcceptLoop);
    }

    private async Task AcceptLoop()
    {
        while (!_cts.IsCancellationRequested)
        {
            TcpClient client;
            try { client = await _listener.AcceptTcpClientAsync(_cts.Token); }
            catch (OperationCanceledException) { return; }
            catch (ObjectDisposedException) { return; }
            catch (SocketException) { continue; }
            _ = Task.Run(() => Handle(client));
        }
    }

    private void Handle(TcpClient client)
    {
        using (client)
        {
            try
            {
                client.NoDelay = true;
                using var stream = client.GetStream();
                stream.ReadTimeout = 120_000;
                stream.WriteTimeout = 120_000;

                var req = Http.Read(stream);
                if (req is null) return;
                var (method, path, query, body) = req.Value;

                switch (path)
                {
                    case "/" or "/index.html" or "/card":
                        Http.Text(stream, "text/html; charset=utf-8", _html);
                        return;

                    case "/api/usage":
                    {
                        var count = query.TryGetValue("days", out var d) && int.TryParse(d, out var n)
                            ? Math.Clamp(n, 1, 400) : 30;
                        Http.Text(stream, "application/json", _usage.DaysJson(count));
                        return;
                    }

                    case "/api/health":
                        Http.Text(stream, "application/json",
                            JsonSerializer.Serialize(new { ok = true, rows = _usage.Cold ? 0 : 1, scan = _usage.LastScanMs }));
                        return;

                    case "/api/export/start" when method == "POST":
                        Http.Text(stream, "application/json", JsonSerializer.Serialize(new { ok = BeginExport() }));
                        return;

                    case "/api/export/frame" when method == "POST":
                    {
                        var idx = query.TryGetValue("i", out var si) && int.TryParse(si, out var i) ? i : -1;
                        var ok = SaveFrame(idx, body);
                        Http.Text(stream, "application/json", JsonSerializer.Serialize(new { ok }));
                        return;
                    }

                    case "/api/export/finish" when method == "POST":
                    {
                        var format = query.TryGetValue("format", out var f) && f.Equals("gif", StringComparison.OrdinalIgnoreCase)
                            ? "gif" : "mp4";
                        var fps = query.TryGetValue("fps", out var sf) && int.TryParse(sf, out var nf) && nf is >= 10 and <= 60
                            ? nf : (format == "gif" ? 25 : 60);
                        var kind = query.TryGetValue("kind", out var k) &&
                                   k.Equals("rank", StringComparison.OrdinalIgnoreCase) ? "rank" : "usage";
                        var (ok, json) = FinishExport(format, fps, kind);
                        Http.Status(stream, ok ? 200 : 500, "application/json", json);
                        return;
                    }

                    case "/api/bg/animated" when method == "POST":
                    {
                        var (ok, bytes, error) = ConvertAnimated(body);
                        if (!ok)
                        {
                            Http.Status(stream, 400, "text/plain", error);
                            return;
                        }
                        Http.WriteBytes(stream, 200, "video/mp4", bytes);
                        return;
                    }

                    case "/api/export/file" when method == "GET":
                    {
                        if (!query.TryGetValue("name", out var name) || !SafeName.IsMatch(name))
                        {
                            Http.Status(stream, 400, "text/plain", "bad name");
                            return;
                        }
                        var file = Path.Combine(Paths.ExportDir, name);
                        if (!File.Exists(file))
                        {
                            Http.Status(stream, 404, "text/plain", "not found");
                            return;
                        }
                        var type = Path.GetExtension(name).ToLowerInvariant() switch
                        {
                            ".gif" => "image/gif",
                            ".png" => "image/png",
                            _ => "video/mp4",
                        };
                        Http.File(stream, file, type, name);
                        return;
                    }

                    case "/favicon.ico":
                        Http.Status(stream, 204, "image/x-icon", "");
                        return;

                    default:
                        Http.Status(stream, 404, "text/plain", "not found");
                        return;
                }
            }
            catch (Exception)
            {
                // a dropped browser connection must never take the server down
            }
        }
    }

    // ---------------------------------------------------------------- export

    private bool BeginExport()
    {
        lock (_exportGate)
        {
            var dir = Path.Combine(Path.GetTempPath(), "tokglass-export");
            if (Directory.Exists(dir)) Directory.Delete(dir, true);
            Directory.CreateDirectory(dir);
            _exportDir = dir;
            _frameCount = 0;
            return true;
        }
    }

    private bool SaveFrame(int index, byte[] png)
    {
        lock (_exportGate)
        {
            if (_exportDir is null || index < 0 || png.Length < 100 || png.Length > 8_000_000) return false;
            var file = Path.Combine(_exportDir, $"f-{index:00000}.png");
            File.WriteAllBytes(file, png);
            if (index + 1 > _frameCount) _frameCount = index + 1;
            return true;
        }
    }

    private (bool Ok, string Json) FinishExport(string format, int fps, string kind)
    {
        string dir;
        int frames;
        lock (_exportGate)
        {
            if (_exportDir is null) return (false, JsonSerializer.Serialize(new { error = "no export in progress" }));
            dir = _exportDir;
            frames = _frameCount;
        }
        if (frames == 0)
            return (false, JsonSerializer.Serialize(new { error = "no frames were received" }));

        var ffmpeg = FindFfmpeg();
        if (ffmpeg is null)
            return (false, JsonSerializer.Serialize(new { error = "ffmpeg not found on PATH" }));

        var extension = format == "gif" ? "gif" : "mp4";
        var prefix = kind == "rank" ? "tokglass-rank" : "tokglass";
        var name = $"{prefix}-{DateTime.Now:yyyy-MM-dd-HHmmss}.{extension}";
        var outPath = Path.Combine(Paths.ExportDir, name);
        var input = Path.Combine(dir, "f-%05d.png");
        var scale = "scale=trunc(iw/2)*2:trunc(ih/2)*2";

        var args = format == "gif"
            ? string.Join(' ',
                "-y", "-hide_banner", "-loglevel", "error",
                $"-framerate {fps}",
                $"-i \"{input}\"",
                "-vf", $"\"fps={fps},scale=600:-2:flags=lanczos,split[a][b];[a]palettegen=max_colors=128:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4\"",
                "-loop 0",
                $"\"{outPath}\"")
            : string.Join(' ',
                "-y", "-hide_banner", "-loglevel", "error",
                $"-framerate {fps}",
                $"-i \"{input}\"",
                "-vf", $"\"{scale}\"",
                "-c:v libx264", "-preset medium", "-crf 18",
                "-pix_fmt yuv420p", $"-r {fps}",
                "-movflags +faststart",
                $"\"{outPath}\"");

        var psi = new ProcessStartInfo(ffmpeg, args)
        {
            UseShellExecute = false,
            CreateNoWindow = true,
            RedirectStandardError = true,
            RedirectStandardOutput = true,
        };

        try
        {
            using var p = Process.Start(psi)!;
            var err = p.StandardError.ReadToEnd();
            p.WaitForExit(300_000);
            if (p.ExitCode != 0)
                return (false, JsonSerializer.Serialize(new { error = "ffmpeg failed: " + Tail(err) }));
        }
        catch (Exception ex)
        {
            return (false, JsonSerializer.Serialize(new { error = ex.Message }));
        }

        _lastExport = outPath;
        return (true, JsonSerializer.Serialize(new
        {
            ok = true,
            name,
            frames,
            url = "/api/export/file?name=" + Uri.EscapeDataString(name),
        }));
    }

    private static string Tail(string s)
    {
        s = s.Trim();
        return s.Length <= 400 ? s : s[^400..];
    }

    /// <summary>
    /// A GIF (or animated WebP/APNG) cannot be seeked, and a canvas capture of one
    /// can stick on its first frame. Turn it into a short looping MP4 instead, so the
    /// card uses one code path for preview, seeking and export.
    /// </summary>
    private static (bool Ok, byte[] Bytes, string Error) ConvertAnimated(byte[] input)
    {
        if (input.Length < 32) return (false, Array.Empty<byte>(), "empty file");
        var ffmpeg = FindFfmpeg();
        if (ffmpeg is null) return (false, Array.Empty<byte>(), "ffmpeg not found on PATH");

        var dir = Path.Combine(Path.GetTempPath(), "tokglass-bg");
        Directory.CreateDirectory(dir);
        var id = Guid.NewGuid().ToString("n");
        var src = Path.Combine(dir, id + ".img");
        var dst = Path.Combine(dir, id + ".mp4");

        try
        {
            File.WriteAllBytes(src, input);
            var args = string.Join(' ',
                "-y", "-hide_banner", "-loglevel", "error",
                "-stream_loop -1",
                $"-i \"{src}\"",
                "-t 7",
                "-vf \"fps=30,scale=trunc(iw/2)*2:trunc(ih/2)*2\"",
                "-c:v libx264", "-preset veryfast", "-crf 20",
                "-pix_fmt yuv420p", "-movflags +faststart",
                $"\"{dst}\"");

            var psi = new ProcessStartInfo(ffmpeg, args)
            {
                UseShellExecute = false,
                CreateNoWindow = true,
                RedirectStandardError = true,
                RedirectStandardOutput = true,
            };

            using (var p = Process.Start(psi)!)
            {
                var err = p.StandardError.ReadToEnd();
                p.WaitForExit(30_000);
                if (p.ExitCode != 0 || !File.Exists(dst))
                    return (false, Array.Empty<byte>(), "ffmpeg: " + Tail(err));
            }

            return (true, File.ReadAllBytes(dst), "");
        }
        catch (Exception ex)
        {
            return (false, Array.Empty<byte>(), ex.Message);
        }
        finally
        {
            try { File.Delete(src); } catch (Exception) { }
            try { File.Delete(dst); } catch (Exception) { }
        }
    }

    public static string? FindFfmpeg()
    {
        var local = Path.Combine(Paths.Home, "bin", "ffmpeg.exe");
        if (File.Exists(local)) return local;
        var path = Environment.GetEnvironmentVariable("PATH") ?? "";
        foreach (var dir in path.Split(Path.PathSeparator, StringSplitOptions.RemoveEmptyEntries))
        {
            try
            {
                var p = Path.Combine(dir.Trim('"'), "ffmpeg.exe");
                if (File.Exists(p)) return p;
            }
            catch (ArgumentException) { }
        }
        return null;
    }

    public void Dispose()
    {
        _cts.Cancel();
        try { _listener.Stop(); } catch { }
    }
}

internal static class Http
{
    internal static (string Method, string Path, Dictionary<string, string> Query, byte[] Body)? Read(NetworkStream stream)
    {
        var head = new MemoryStream();
        var buf = new byte[4096];
        int headerEnd = -1;
        while (headerEnd < 0)
        {
            var n = stream.Read(buf, 0, buf.Length);
            if (n <= 0) return null;
            head.Write(buf, 0, n);
            var span = head.GetBuffer().AsSpan(0, (int)head.Length);
            headerEnd = span.IndexOf("\r\n\r\n"u8);
            if (head.Length > 64 * 1024) return null;
        }

        var headerText = Encoding.ASCII.GetString(head.GetBuffer(), 0, headerEnd);
        var lines = headerText.Split("\r\n");
        var parts = lines[0].Split(' ');
        if (parts.Length < 2) return null;
        var method = parts[0];
        var target = parts[1];

        var q = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        var path = target;
        var qi = target.IndexOf('?');
        if (qi >= 0)
        {
            path = target[..qi];
            foreach (var pair in target[(qi + 1)..].Split('&', StringSplitOptions.RemoveEmptyEntries))
            {
                var eq = pair.IndexOf('=');
                if (eq < 0) q[Uri.UnescapeDataString(pair)] = "";
                else q[Uri.UnescapeDataString(pair[..eq])] = Uri.UnescapeDataString(pair[(eq + 1)..]);
            }
        }

        long contentLength = 0;
        foreach (var line in lines)
        {
            var colon = line.IndexOf(':');
            if (colon <= 0) continue;
            var key = line[..colon].Trim();
            if (key.Equals("Content-Length", StringComparison.OrdinalIgnoreCase))
                long.TryParse(line[(colon + 1)..].Trim(), out contentLength);
        }

        var body = Array.Empty<byte>();
        if (contentLength > 0)
        {
            if (contentLength > 16 * 1024 * 1024) return null;
            body = new byte[contentLength];
            var already = (int)head.Length - (headerEnd + 4);
            var copied = 0;
            if (already > 0)
            {
                copied = Math.Min(already, body.Length);
                Array.Copy(head.GetBuffer(), headerEnd + 4, body, 0, copied);
            }
            while (copied < body.Length)
            {
                var n = stream.Read(body, copied, body.Length - copied);
                if (n <= 0) return null;
                copied += n;
            }
        }

        return (method, path, q, body);
    }

    internal static void Text(NetworkStream s, string contentType, string body)
        => Write(s, 200, contentType, Encoding.UTF8.GetBytes(body), null);

    internal static void Status(NetworkStream s, int code, string contentType, string body)
        => Write(s, code, contentType, Encoding.UTF8.GetBytes(body), null);

    internal static void File(NetworkStream s, string path, string contentType, string downloadName)
        => Write(s, 200, contentType, System.IO.File.ReadAllBytes(path),
            $"attachment; filename=\"{downloadName}\"");

    internal static void WriteBytes(NetworkStream s, int code, string contentType, byte[] body)
        => Write(s, code, contentType, body, null);

    private static void Write(NetworkStream s, int code, string contentType, byte[] body, string? disposition)
    {
        var sb = new StringBuilder();
        sb.Append("HTTP/1.1 ").Append(code).Append(code == 200 ? " OK" : code == 204 ? " No Content" : " Error").Append("\r\n");
        sb.Append("Content-Type: ").Append(contentType).Append("\r\n");
        sb.Append("Content-Length: ").Append(body.Length).Append("\r\n");
        sb.Append("Cache-Control: no-store\r\n");
        if (disposition is not null) sb.Append("Content-Disposition: ").Append(disposition).Append("\r\n");
        sb.Append("Connection: close\r\n\r\n");
        var head = Encoding.ASCII.GetBytes(sb.ToString());
        s.Write(head, 0, head.Length);
        if (body.Length > 0) s.Write(body, 0, body.Length);
        s.Flush();
    }
}
