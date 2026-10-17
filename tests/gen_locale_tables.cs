// Regenerates the culture tables in
// `src/filters/extra_filters/locale.rs` from .NET's `CultureInfo`.
//
// Usage (requires the .NET SDK):
//
//     dotnet new console -o /tmp/tables
//     cp tests/gen_locale_tables.cs /tmp/tables/Program.cs
//     cd /tmp/tables && dotnet run
//
// Then paste the output between the GENERATED markers in `locale.rs`.
// Non-ASCII characters are emitted as \uXXXX escapes (converted to Rust's
// \u{XXXX} by the paste), because the tables contain invisible characters
// such as U+202F in the en-US time patterns.
using System.Globalization;

var locales = new[] { "en-US", "pt-PT", "pt-BR", "es-ES", "fr-FR", "de-DE", "it-IT" };
foreach (var loc in locales)
{
    var c = new CultureInfo(loc).DateTimeFormat;
    Console.WriteLine("    Culture {");
    Console.WriteLine($"        id: \"{loc}\",");
    Console.WriteLine($"        months: {Arr(c.MonthNames.Take(12))},");
    Console.WriteLine($"        months_abbr: {Arr(c.AbbreviatedMonthNames.Take(12))},");
    Console.WriteLine($"        days: {Arr(c.DayNames)},");
    Console.WriteLine($"        days_abbr: {Arr(c.AbbreviatedDayNames)},");
    Console.WriteLine($"        am: \"{Esc(c.AMDesignator)}\", pm: \"{Esc(c.PMDesignator)}\",");
    Console.WriteLine($"        date_sep: \"{Esc(c.DateSeparator)}\", time_sep: \"{Esc(c.TimeSeparator)}\",");
    Console.WriteLine($"        short_date: \"{Esc(c.ShortDatePattern)}\",");
    Console.WriteLine($"        long_date: \"{Esc(c.LongDatePattern)}\",");
    Console.WriteLine($"        short_time: \"{Esc(c.ShortTimePattern)}\",");
    Console.WriteLine($"        long_time: \"{Esc(c.LongTimePattern)}\",");
    Console.WriteLine($"        month_day: \"{Esc(c.MonthDayPattern)}\",");
    Console.WriteLine($"        year_month: \"{Esc(c.YearMonthPattern)}\",");
    Console.WriteLine("    },");
}

static string Arr(IEnumerable<string> names) =>
    "[" + string.Join(", ", names.Select(n => $"\"{Esc(n)}\"")) + "]";

static string Esc(string s)
{
    var sb = new System.Text.StringBuilder();
    foreach (var ch in s)
    {
        if (ch == '\\') sb.Append("\\\\");
        else if (ch == '"') sb.Append("\\\"");
        else if (ch < 0x20 || ch > 0x7e) sb.Append("\\u").Append(((int)ch).ToString("X4"));
        else sb.Append(ch);
    }
    return sb.ToString();
}
