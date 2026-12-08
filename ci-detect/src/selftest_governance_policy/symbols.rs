use super::decision::same_matrix;

const NUMERIC: &[&str] = &[
    "Byte", "SByte", "Int16", "UInt16", "Int32", "UInt32", "Int64", "UInt64", "Int128", "UInt128",
    "Half", "Single", "Double", "Decimal",
];
const AMBIENT: &[&str] = &[
    "P:System.DateTime.Now",
    "P:System.DateTime.UtcNow",
    "P:System.DateTimeOffset.Now",
    "P:System.DateTimeOffset.UtcNow",
    "T:System.Random",
    "P:System.Environment.TickCount",
    "P:System.Environment.TickCount64",
    "M:System.Threading.Thread.Sleep(System.Int32)",
    "M:System.Threading.Thread.Sleep(System.TimeSpan)",
    "M:System.Threading.Tasks.Task.Delay(System.Int32)",
    "M:System.Threading.Tasks.Task.Delay(System.Int32,System.Threading.CancellationToken)",
    "M:System.Threading.Tasks.Task.Delay(System.TimeSpan)",
    "M:System.Threading.Tasks.Task.Delay(System.TimeSpan,System.Threading.CancellationToken)",
    "M:System.Threading.Tasks.Task.Delay(System.TimeSpan,System.TimeProvider)",
    "M:System.Threading.Tasks.Task.Delay(System.TimeSpan,System.TimeProvider,System.Threading.CancellationToken)",
    "T:System.Diagnostics.Stopwatch",
];

fn culture() -> Vec<String> {
    let mut required = Vec::new();
    for name in NUMERIC.iter().copied().chain([
        "Numerics.BigInteger",
        "DateTime",
        "DateTimeOffset",
        "TimeSpan",
        "DateOnly",
        "TimeOnly",
    ]) {
        let ty = format!("System.{name}");
        let prefix = format!("M:{ty}.");
        let mut member = |signature: &str| required.push(format!("{prefix}{signature}"));
        member("Parse(System.String)");
        member("ToString");
        member("ToString(System.String)");
        member(&format!(
            "TryParse(System.ReadOnlySpan{{System.Char}},{ty}@)"
        ));
        member(&format!("TryParse(System.String,{ty}@)"));
        if NUMERIC.contains(&name) || name == "Numerics.BigInteger" {
            member("Parse(System.String,System.Globalization.NumberStyles)");
        }
        if NUMERIC.contains(&name) {
            member(&format!(
                "TryParse(System.ReadOnlySpan{{System.Byte}},{ty}@)"
            ));
        }
        if matches!(name, "DateOnly" | "TimeOnly") {
            member("ParseExact(System.ReadOnlySpan{System.Char},System.String[])");
            member("ParseExact(System.String,System.String)");
            member("ParseExact(System.String,System.String[])");
            for (input, format) in [
                (
                    "System.ReadOnlySpan{System.Char}",
                    "System.ReadOnlySpan{System.Char}",
                ),
                ("System.ReadOnlySpan{System.Char}", "System.String[]"),
                ("System.String", "System.String"),
                ("System.String", "System.String[]"),
            ] {
                member(&format!("TryParseExact({input},{format},{ty}@)"));
            }
        }
    }
    required
}

pub(super) fn matches(name: &str, source: &str) -> bool {
    let culture;
    let mut expected: Vec<&str> = match name {
        "BannedSymbols.txt" => {
            culture = self::culture();
            culture.iter().map(String::as_str).collect()
        }
        "BannedSymbols.Determinism.txt" => AMBIENT.to_vec(),
        "BannedSymbols.Guid.txt" => vec!["M:System.Guid.NewGuid"],
        _ => unreachable!(),
    };
    let mut actual: Vec<_> = source
        .split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.split_once(';').map_or(line, |(symbol, _)| symbol))
        .collect();
    expected.sort_unstable_by(|a, b| super::ordinal(a, b));
    actual.sort_unstable_by(|a, b| super::ordinal(a, b));
    let equal: Vec<_> = expected.iter().zip(&actual).map(|(a, b)| a == b).collect();
    same_matrix(expected.len(), actual.len(), &equal)
}
