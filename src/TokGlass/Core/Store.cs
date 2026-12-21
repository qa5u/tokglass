using System.Globalization;
using Microsoft.Data.Sqlite;

namespace TokGlass.Core;

/// <summary>
/// TokGlass' own store. One row per assistant message, written once, so every
/// view is an indexed SQL aggregate instead of a re-scan of 700 MB of JSON.
/// </summary>
public sealed class Store : IDisposable
{
    private readonly SqliteConnection _db;

    public Store(string? path = null)
    {
        path ??= Paths.CacheDb;
        _db = new SqliteConnection($"Data Source={path};Mode=ReadWriteCreate;Cache=Shared");
        _db.Open();
        Exec("pragma journal_mode=wal; pragma synchronous=normal; pragma temp_store=memory;");
        Exec("""
            create table if not exists usage(
              id text primary key,
              source text not null,
              session text not null default '',
              project text not null default '',
              model text not null default '',
              provider text not null default '',
              ts integer not null,
              hour integer not null,
              day text not null,
              input integer not null default 0,
              output integer not null default 0,
              reasoning integer not null default 0,
              cache_read integer not null default 0,
              cache_write integer not null default 0,
              cost real not null default 0
            );
            create index if not exists ix_usage_day on usage(day);
            create index if not exists ix_usage_ts on usage(ts);
            create index if not exists ix_usage_source on usage(source);
            create table if not exists meta(key text primary key, value text not null);
            create table if not exists files(path text primary key, len integer not null, mtime integer not null);
            """);
    }

    private void Exec(string sql)
    {
        using var cmd = _db.CreateCommand();
        cmd.CommandText = sql;
        cmd.ExecuteNonQuery();
    }

    public string? GetMeta(string key)
    {
        using var cmd = _db.CreateCommand();
        cmd.CommandText = "select value from meta where key=$k";
        cmd.Parameters.AddWithValue("$k", key);
        return cmd.ExecuteScalar() as string;
    }

    public void SetMeta(string key, string value)
    {
        using var cmd = _db.CreateCommand();
        cmd.CommandText = "insert into meta(key,value) values($k,$v) on conflict(key) do update set value=$v";
        cmd.Parameters.AddWithValue("$k", key);
        cmd.Parameters.AddWithValue("$v", value);
        cmd.ExecuteNonQuery();
    }

    public (long Len, long Mtime)? GetFile(string path)
    {
        using var cmd = _db.CreateCommand();
        cmd.CommandText = "select len, mtime from files where path=$p";
        cmd.Parameters.AddWithValue("$p", path);
        using var r = cmd.ExecuteReader();
        if (!r.Read()) return null;
        return (r.GetInt64(0), r.GetInt64(1));
    }

    public void SetFile(string path, long len, long mtime)
    {
        using var cmd = _db.CreateCommand();
        cmd.CommandText = "insert into files(path,len,mtime) values($p,$l,$m) on conflict(path) do update set len=$l, mtime=$m";
        cmd.Parameters.AddWithValue("$p", path);
        cmd.Parameters.AddWithValue("$l", len);
        cmd.Parameters.AddWithValue("$m", mtime);
        cmd.ExecuteNonQuery();
    }

    public void RemoveSource(string source)
    {
        using var cmd = _db.CreateCommand();
        cmd.CommandText = "delete from usage where source=$s";
        cmd.Parameters.AddWithValue("$s", source);
        cmd.ExecuteNonQuery();
    }

    public void Upsert(IEnumerable<UsageRow> rows)
    {
        using var tx = _db.BeginTransaction();
        using var cmd = _db.CreateCommand();
        cmd.Transaction = tx;
        cmd.CommandText = """
            insert into usage(id,source,session,project,model,provider,ts,hour,day,input,output,reasoning,cache_read,cache_write,cost)
            values($id,$src,$ses,$proj,$model,$prov,$ts,$hour,$day,$in,$out,$reason,$cr,$cw,$cost)
            on conflict(id) do update set
              session=$ses, project=$proj, model=$model, provider=$prov, ts=$ts, hour=$hour, day=$day,
              input=$in, output=$out, reasoning=$reason, cache_read=$cr, cache_write=$cw, cost=$cost
            """;
        var p = new[]
        {
            cmd.Parameters.Add("$id", SqliteType.Text), cmd.Parameters.Add("$src", SqliteType.Text),
            cmd.Parameters.Add("$ses", SqliteType.Text), cmd.Parameters.Add("$proj", SqliteType.Text),
            cmd.Parameters.Add("$model", SqliteType.Text), cmd.Parameters.Add("$prov", SqliteType.Text),
            cmd.Parameters.Add("$ts", SqliteType.Integer), cmd.Parameters.Add("$hour", SqliteType.Integer),
            cmd.Parameters.Add("$day", SqliteType.Text), cmd.Parameters.Add("$in", SqliteType.Integer),
            cmd.Parameters.Add("$out", SqliteType.Integer), cmd.Parameters.Add("$reason", SqliteType.Integer),
            cmd.Parameters.Add("$cr", SqliteType.Integer), cmd.Parameters.Add("$cw", SqliteType.Integer),
            cmd.Parameters.Add("$cost", SqliteType.Real),
        };
        foreach (var r in rows)
        {
            p[0].Value = r.Id; p[1].Value = r.Source; p[2].Value = r.Session; p[3].Value = r.Project;
            p[4].Value = r.Model; p[5].Value = r.Provider; p[6].Value = r.Ts; p[7].Value = r.Hour;
            p[8].Value = r.Day; p[9].Value = r.Input; p[10].Value = r.Output; p[11].Value = r.Reasoning;
            p[12].Value = r.CacheRead; p[13].Value = r.CacheWrite; p[14].Value = r.Cost;
            cmd.ExecuteNonQuery();
        }
        tx.Commit();
    }

    // ---------- aggregates ----------

    private static readonly string SumCols = """
        coalesce(sum(input),0) i, coalesce(sum(output),0) o, coalesce(sum(reasoning),0) r,
        coalesce(sum(cache_read),0) cr, coalesce(sum(cache_write),0) cw, coalesce(sum(cost),0) c,
        count(*) n, count(distinct session) s
        """;

    private static DayStat ReadDay(SqliteDataReader rd) => new()
    {
        Day = rd.GetString(0),
        Input = rd.GetInt64(1), Output = rd.GetInt64(2), Reasoning = rd.GetInt64(3),
        CacheRead = rd.GetInt64(4), CacheWrite = rd.GetInt64(5), Cost = rd.GetDouble(6),
        Messages = rd.GetInt32(7),
    };

    private static GroupStat ReadGroup(SqliteDataReader rd) => new()
    {
        Key = rd.GetString(0),
        Input = rd.GetInt64(1), Output = rd.GetInt64(2), Reasoning = rd.GetInt64(3),
        CacheRead = rd.GetInt64(4), CacheWrite = rd.GetInt64(5), Cost = rd.GetDouble(6),
        Messages = rd.GetInt32(7), Sessions = rd.GetInt32(8),
    };

    public List<DayStat> Days(DateOnly from, DateOnly to)
    {
        var list = new List<DayStat>();
        using var cmd = _db.CreateCommand();
        cmd.CommandText = $"select day, {SumCols} from usage where day>=$a and day<=$b group by day order by day";
        cmd.Parameters.AddWithValue("$a", Iso(from));
        cmd.Parameters.AddWithValue("$b", Iso(to));
        using var rd = cmd.ExecuteReader();
        while (rd.Read()) list.Add(ReadDay(rd));
        return list;
    }

    public List<DayStat> AllDays()
    {
        var list = new List<DayStat>();
        using var cmd = _db.CreateCommand();
        cmd.CommandText = $"select day, {SumCols} from usage group by day order by day";
        using var rd = cmd.ExecuteReader();
        while (rd.Read()) list.Add(ReadDay(rd));
        return list;
    }

    public List<GroupStat> ByModel(DateOnly from, DateOnly to, int limit = 40)
    {
        var list = new List<GroupStat>();
        using var cmd = _db.CreateCommand();
        cmd.CommandText = $"""
            select model, {SumCols} from usage where day>=$a and day<=$b
            group by model order by (coalesce(sum(input),0)+coalesce(sum(output),0)+coalesce(sum(cache_read),0)+coalesce(sum(cache_write),0)+coalesce(sum(reasoning),0)) desc
            limit $l
            """;
        cmd.Parameters.AddWithValue("$a", Iso(from));
        cmd.Parameters.AddWithValue("$b", Iso(to));
        cmd.Parameters.AddWithValue("$l", limit);
        using var rd = cmd.ExecuteReader();
        while (rd.Read()) list.Add(ReadGroup(rd));
        return list;
    }

    public List<GroupStat> BySource(DateOnly from, DateOnly to)
    {
        var list = new List<GroupStat>();
        using var cmd = _db.CreateCommand();
        cmd.CommandText = $"select source, {SumCols} from usage where day>=$a and day<=$b group by source";
        cmd.Parameters.AddWithValue("$a", Iso(from));
        cmd.Parameters.AddWithValue("$b", Iso(to));
        using var rd = cmd.ExecuteReader();
        while (rd.Read()) list.Add(ReadGroup(rd));
        return list;
    }

    public List<GroupStat> ByProject(DateOnly from, DateOnly to, int limit = 30)
    {
        var list = new List<GroupStat>();
        using var cmd = _db.CreateCommand();
        cmd.CommandText = $"""
            select project, {SumCols} from usage where day>=$a and day<=$b
            group by project order by (coalesce(sum(input),0)+coalesce(sum(output),0)+coalesce(sum(cache_read),0)+coalesce(sum(cache_write),0)+coalesce(sum(reasoning),0)) desc
            limit $l
            """;
        cmd.Parameters.AddWithValue("$a", Iso(from));
        cmd.Parameters.AddWithValue("$b", Iso(to));
        cmd.Parameters.AddWithValue("$l", limit);
        using var rd = cmd.ExecuteReader();
        while (rd.Read()) list.Add(ReadGroup(rd));
        return list;
    }

    public int[] HourHistogram(DateOnly from, DateOnly to)
    {
        var hours = new int[24];
        using var cmd = _db.CreateCommand();
        cmd.CommandText = "select hour, count(*), coalesce(sum(input+cache_read+cache_write+output+reasoning),0) t from usage where day>=$a and day<=$b group by hour";
        cmd.Parameters.AddWithValue("$a", Iso(from));
        cmd.Parameters.AddWithValue("$b", Iso(to));
        using var rd = cmd.ExecuteReader();
        while (rd.Read()) hours[rd.GetInt32(0)] += (int)rd.GetInt64(2);
        return hours;
    }

    public Totals Totals(DateOnly from, DateOnly to)
    {
        var t = new Totals();
        using var cmd = _db.CreateCommand();
        cmd.CommandText = $"select {SumCols}, count(distinct day) from usage where day>=$a and day<=$b";
        cmd.Parameters.AddWithValue("$a", Iso(from));
        cmd.Parameters.AddWithValue("$b", Iso(to));
        using var rd = cmd.ExecuteReader();
        if (rd.Read())
        {
            t.Input = rd.GetInt64(0); t.Output = rd.GetInt64(1); t.Reasoning = rd.GetInt64(2);
            t.CacheRead = rd.GetInt64(3); t.CacheWrite = rd.GetInt64(4); t.Cost = rd.GetDouble(5);
            t.Messages = rd.GetInt32(6); t.Sessions = rd.GetInt32(7); t.ActiveDays = rd.GetInt32(8);
        }
        return t;
    }

    public List<(long Ts, string Source, string Model, string Project, long Total)> Recent(int limit = 12)
    {
        var list = new List<(long, string, string, string, long)>();
        using var cmd = _db.CreateCommand();
        cmd.CommandText = """
            select ts, source, model, project, (input+output+reasoning+cache_read+cache_write) t
            from usage order by ts desc limit $l
            """;
        cmd.Parameters.AddWithValue("$l", limit);
        using var rd = cmd.ExecuteReader();
        while (rd.Read()) list.Add((rd.GetInt64(0), rd.GetString(1), rd.GetString(2), rd.GetString(3), rd.GetInt64(4)));
        return list;
    }

    public (DateOnly? First, DateOnly? Last) Range()
    {
        using var cmd = _db.CreateCommand();
        cmd.CommandText = "select min(day), max(day) from usage";
        using var rd = cmd.ExecuteReader();
        if (!rd.Read() || rd.IsDBNull(0)) return (null, null);
        return (DateOnly.Parse(rd.GetString(0), CultureInfo.InvariantCulture),
                DateOnly.Parse(rd.GetString(1), CultureInfo.InvariantCulture));
    }

    public long Count() 
    {
        using var cmd = _db.CreateCommand();
        cmd.CommandText = "select count(*) from usage";
        return (long)(cmd.ExecuteScalar() ?? 0L);
    }

    public static string Iso(DateOnly d) => d.ToString("yyyy-MM-dd", CultureInfo.InvariantCulture);

    public void Dispose() => _db.Dispose();
}
