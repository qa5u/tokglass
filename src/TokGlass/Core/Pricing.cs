namespace TokGlass.Core;

/// <summary>
/// Local cost estimation. Provider-reported cost always wins; this only fills in
/// the blanks (Claude Code transcripts carry no price). Rates are USD per 1M.
/// </summary>
public sealed class Pricing
{
    public sealed record Rate(double Input, double Output, double CacheRead, double CacheWrite);

    private readonly Dictionary<string, Rate> _rates = new(StringComparer.OrdinalIgnoreCase);

    public Pricing()
    {
        // Anthropic
        Add("claude-opus-4-1", 15, 75, 1.5, 18.75);
        Add("claude-opus-4", 15, 75, 1.5, 18.75);
        Add("claude-sonnet-4-5", 3, 15, 0.30, 3.75);
        Add("claude-sonnet-4", 3, 15, 0.30, 3.75);
        Add("claude-3-7-sonnet", 3, 15, 0.30, 3.75);
        Add("claude-haiku-4-5", 1, 5, 0.10, 1.25);
        Add("claude-3-5-haiku", 0.80, 4, 0.08, 1);
        // OpenAI
        Add("gpt-6-luna", 1.25, 10, 0.125, 0);
        Add("gpt-5", 1.25, 10, 0.125, 0);
        Add("gpt-5-codex", 1.25, 10, 0.125, 0);
        Add("gpt-5-mini", 0.25, 2, 0.025, 0);
        Add("o4", 2, 8, 0.5, 0);
        // DeepSeek / free-tier hosted models (opencode zen, big pickle, ...) are 0 by design
        Add("deepseek-v4", 0.28, 0.42, 0.028, 0);
        Add("deepseek-chat", 0.28, 0.42, 0.028, 0);
        Add("deepseek-reasoner", 0.28, 0.42, 0.028, 0);
        // Google
        Add("gemini-3-pro", 2, 12, 0.5, 0);
        Add("gemini-2.5-pro", 1.25, 10, 0.31, 0);
        Add("gemini-2.5-flash", 0.30, 2.5, 0.075, 0);
        // xAI
        Add("grok-4", 3, 15, 0.75, 0);
        Add("grok-code", 0.20, 1.5, 0.02, 0);
    }

    private void Add(string model, double input, double output, double cacheRead, double cacheWrite)
        => _rates[model] = new Rate(input, output, cacheRead, cacheWrite);

    /// <summary>Longest matching prefix, so dated variants (…-20260101) resolve.</summary>
    public Rate? Lookup(string model)
    {
        if (string.IsNullOrWhiteSpace(model)) return null;
        var m = model.Trim();
        // strip provider/ prefix
        var slash = m.LastIndexOf('/');
        if (slash >= 0 && slash < m.Length - 1) m = m[(slash + 1)..];
        if (_rates.TryGetValue(m, out var exact)) return exact;

        string? best = null;
        foreach (var key in _rates.Keys)
        {
            if (m.StartsWith(key, StringComparison.OrdinalIgnoreCase))
            {
                if (best is null || key.Length > best.Length) best = key;
            }
        }
        if (best is not null) return _rates[best];

        // fall back to family keywords
        if (m.Contains("opus", StringComparison.OrdinalIgnoreCase)) return _rates["claude-opus-4"];
        if (m.Contains("sonnet", StringComparison.OrdinalIgnoreCase)) return _rates["claude-sonnet-4-5"];
        if (m.Contains("haiku", StringComparison.OrdinalIgnoreCase)) return _rates["claude-haiku-4-5"];
        if (m.Contains("gemini", StringComparison.OrdinalIgnoreCase)) return _rates["gemini-2.5-pro"];
        if (m.Contains("grok", StringComparison.OrdinalIgnoreCase)) return _rates["grok-4"];
        return null;
    }

    /// <summary>Reported cost when present, otherwise an estimate from component tokens.</summary>
    public double Cost(string model, long input, long output, long reasoning, long cacheRead, long cacheWrite, double reported)
    {
        if (reported > 0) return reported;
        var r = Lookup(model);
        if (r is null) return 0;
        // reasoning tokens bill at the output rate
        return (input * r.Input + (output + reasoning) * r.Output
              + cacheRead * r.CacheRead + cacheWrite * r.CacheWrite) / 1_000_000d;
    }

    public bool IsPriced(string model) => Lookup(model) is not null;
}
