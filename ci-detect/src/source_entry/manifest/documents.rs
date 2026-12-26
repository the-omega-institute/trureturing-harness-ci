//! Resolve and validate the complete list of fragments before interpreting rows.
use super::{MAP, Snapshot, decisions, git_projection};
use toml_edit::{Document, Item, TableLike};

#[derive(Debug)]
pub(super) enum Fault {
    Parse(String),
    Format(String),
    Pattern(String),
}

impl From<Fault> for String {
    fn from(error: Fault) -> Self {
        match error {
            Fault::Parse(s) | Fault::Format(s) | Fault::Pattern(s) => s,
        }
    }
}

impl Fault {
    pub(super) fn plane(self, source: &str) -> String {
        match self {
            Self::Parse(s) => format!("{source} FILEMAP cannot be parsed: {s}"),
            Self::Format(s) => format!("{source} FILEMAP: {s}"),
            Self::Pattern(s) => format!("{source} FILEMAP: FILEMAP-PATTERN-UNSAFE: {s}"),
        }
    }
}

pub(super) fn invalid(at: &str, reason: &str) -> String {
    format!("Invalid FILEMAP at {at}: {reason}.")
}

pub(super) fn parse_error(at: &str, reason: &str) -> Fault {
    Fault::Parse(invalid(at, reason))
}

pub(super) fn tables<'a>(
    doc: &'a dyn TableLike,
    at: &str,
    strict: bool,
) -> Result<Vec<&'a dyn TableLike>, Fault> {
    let Some(files) = doc.get("files") else {
        return Ok(vec![]);
    };
    let shape = || Fault::Format(invalid(at, "files must be an array containing only tables"));
    let rows: Vec<_> = if let Some(a) = files.as_array_of_tables() {
        a.iter().map(|v| v as &dyn TableLike).collect()
    } else {
        files
            .as_array()
            .ok_or_else(shape)?
            .iter()
            .map(|v| {
                v.as_inline_table()
                    .map(|t| t as &dyn TableLike)
                    .ok_or_else(shape)
            })
            .collect::<Result<_, _>>()?
    };
    if strict && rows.is_empty() {
        return Err(Fault::Format(invalid(
            at,
            "files must contain at least one entry",
        )));
    }
    Ok(rows)
}

// The installed TOML reader counts scalar values, including astral characters.
fn position(text: &str, pos: usize) -> (usize, usize) {
    let before = &text[..pos];
    let column = before
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .chars()
        .count();
    (before.matches('\n').count() + 1, column + 1)
}

mod duplicates;

// Use the same grammar for recovery. Only report a delimiter when
// closing it advances the parser. Syntactic faults precede key validation.
fn delimiters(at: &str, text: &str, error: &toml_edit::TomlError) -> Option<String> {
    let mut scratch = format!("{text}\n");
    let mut message = error.message().to_owned();
    let mut span = error.span()?;
    let mut out = String::new();
    let mut commas = 0;
    let mut closers = String::new();
    let mut previous = None;
    loop {
        let start = span.start;
        if message.contains("unclosed array") || message.contains("unclosed inline table") {
            let close = if message.contains("array") { ']' } else { '}' };
            closers.push(close);
            scratch.push(close);
        } else if message.contains("missing comma between array elements")
            || message.contains("string values must be quoted")
        {
            let mut pos = start;
            // Space-separated numbers on one line can be returned as a
            // single bare token. Check the split using actual TOML values.
            if message.contains("string values must be quoted") {
                let raw = scratch.get(span.clone())?;
                if !scratch[..start].trim_end().ends_with(['[', ',']) {
                    return None;
                }
                let token = raw.split_whitespace().next()?;
                pos += token.len();
                pos += scratch[pos..].len() - scratch[pos..].trim_start().len();
                if pos >= span.end || Document::parse(format!("a=[{token}]").as_str()).is_err() {
                    return None;
                }
            }
            let offset = pos.checked_sub(commas)?;
            if offset >= text.len() || !text.is_char_boundary(offset) {
                return None;
            }
            let (row, col) = position(text, offset);
            out.push_str(&format!("{at}({row},{col}) : error : Missing a `,` (token: comma) to separate items in an array\n"));
            scratch.insert(pos, ',');
            commas += 1;
        } else {
            return None;
        }
        match Document::parse(scratch.as_str()) {
            Ok(_) => break,
            Err(e) if e.message().contains("duplicate key") => break,
            Err(e) => {
                span = e.span()?;
                // Completing the array can expose a previously hidden
                // malformed scalar. Stop if the same repair cannot advance.
                let step = (span.start, e.message().to_owned());
                if previous.as_ref() == Some(&step) {
                    return None;
                }
                previous = Some(step);
                message = e.message().to_owned();
            }
        }
    }
    let (mut row, mut col) = position(text, text.len());
    if closers.starts_with(']') {
        scratch.insert(scratch.len() - closers.len(), '0');
        if Document::parse(scratch.as_str())
            .err()
            .is_none_or(|e| e.message().contains("duplicate key"))
        {
            out.push_str(&format!(
                "{at}({row},{col}) : error : Unexpected token `<eof>` for a value\n"
            ));
            (row, col) = (1, 1);
        }
    }
    for ch in closers.chars() {
        let detail = if ch == ']' {
            "Unexpected token `<eof>` (token: `Eof`). Expecting a closing `]` for an array"
        } else {
            "Unexpected token `Eof` while parsing inline table. Expecting a bare key or string instead of `<eof>`"
        };
        out.push_str(&format!("{at}({row},{col}) : error : {detail}\n"));
    }
    Some(out)
}

pub(in crate::source_entry) fn syntax(at: &str, text: &str, error: toml_edit::TomlError) -> String {
    let offset = error.span().map_or(text.len(), |s| s.start);
    let (number, line) = text
        .split_inclusive('\n')
        .enumerate()
        .scan(0, |pos, (n, line)| {
            *pos += line.len();
            Some((n + 1, line, *pos))
        })
        .find(|(_, _, end)| *end > offset)
        .map_or((text.lines().count() + 1, ""), |(n, s, _)| {
            (n, s.trim_end_matches('\n'))
        });
    // Tomlyn renders bad key tokens differently from basic-string escapes.
    if error.message().contains("invalid unquoted key")
        && let Some(&c) = text.as_bytes().get(offset)
        && matches!(c, 0..=8 | 11..=12 | 14..=31 | 127)
    {
        let display = match c {
            7 => "\\a".to_owned(),
            8 => "\\b".to_owned(),
            11 => "\\v".to_owned(),
            12 => "\\f".to_owned(),
            127 => char::from(c).to_string(),
            _ => format!("\\u{c:X};"),
        };
        let (row, col) = position(text, offset);
        return format!("{at}({row},{col}) : error : Unexpected token [{display}] found\n");
    }
    if error.message().contains("duplicate key")
        && let Some(s) = error.span().and_then(|s| duplicates::render(at, text, s))
    {
        return s;
    }
    if let Some(s) = delimiters(at, text, &error) {
        return s;
    }
    if let Some(header) = line.trim_start().strip_prefix('[')
        && !header.contains(']')
        && !header.starts_with('[')
        && (header.trim().is_empty()
            || header
                .trim()
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b)))
        && text
            .split_inclusive('\n')
            .nth(number - 1)
            .is_some_and(|s| s.ends_with('\n'))
    {
        let col = line.encode_utf16().count() + 1;
        if header.trim().is_empty() && number == text.lines().count() {
            return format!(
                "{at}({number},{col}) : error : Unexpected token `␤` for a base key\n{at}({},1) : error : Unexpected token found `<eof>` (token: `eof`) while expecting `]` (token: `closebracket`)\n",
                number + 1
            );
        }
        return format!(
            "{at}({number},{col}) : error : Unexpected token found `␤` (token: `newline`) while expecting `]` (token: `closebracket`)\n"
        );
    }
    error.to_string()
}

// Value tokens and key tokens have distinct Tomlyn diagnostics. Limit
// recovery to short token sequences whose replacement parses as a scalar.
fn value_token(at: &str, text: &str, error: &toml_edit::TomlError) -> Option<String> {
    let message = error.message();
    let mut start = error.span()?.start;
    if message.starts_with("extra comma in inline table") {
        let before = text.get(..start)?.trim_end().strip_suffix('{')?.trim_end();
        let tail = text.get(start..)?.strip_prefix(',')?.trim();
        if !matches!(tail, "" | "]" | "}") {
            return None;
        }
        let (row, col) = position(text, start);
        let mut out = format!(
            "{at}({row},{col}) : error : Unexpected token `Comma` while parsing inline table. Expecting a bare key or string instead of `,`\n"
        );
        if before.ends_with('=') {
            out.push_str(&format!("{at}({row},{col}) : error : Unexpected token found `,` (token: `comma`) while expecting token `newline`\n"));
            if tail == "}" {
                let (r, c) = position(text, text.trim_end().len() - 1);
                out.push_str(&format!(
                    "{at}({r},{c}) : error : Unexpected token [}}] found\n"
                ));
            }
        }
        return Some(out);
    }
    if message.starts_with("redundant numeric sign") {
        start = start.checked_sub(1)?;
    } else if ![
        "string values must be quoted",
        "missing inline table opening",
        "unexpected `=` in array",
        "invalid mantissa",
    ]
    .iter()
    .any(|s| message.starts_with(s))
    {
        return None;
    }
    let before = text.get(..start)?.trim_end();
    let array = before.ends_with(['[', ',']);
    let raw = text
        .get(start..)?
        .split(|c: char| c.is_whitespace() || ",]#".contains(c))
        .next()?;
    let first = *raw.as_bytes().first()?;
    if !first.is_ascii() {
        return None;
    }
    let word = |s: &str| s.bytes().all(|b| b.is_ascii_alphabetic());
    let (token, rest) = if word(raw) {
        (raw, "")
    } else if decisions::unexpected_key_byte(first) {
        raw.split_at(1)
    } else {
        return None;
    };
    let end = start + raw.len();
    let mut repaired = text.to_owned();
    repaired.replace_range(start..end, "0");
    Document::parse(repaired.as_str()).ok()?;
    let (row, col) = position(text, start);
    let mut out = format!("{at}({row},{col}) : error : Unexpected token `{token}` for a value\n");
    if rest.is_empty() {
        return Some(out);
    }
    let next = col + 1;
    if array && rest.bytes().all(|b| b.is_ascii_digit()) {
        out.push_str(&format!("{at}({row},{next}) : error : Missing a `,` (token: comma) to separate items in an array\n"));
    } else if word(rest) || (rest.len() == 1 && decisions::unexpected_key_byte(rest.as_bytes()[0]))
    {
        if array {
            out.push_str(&format!("{at}({row},{next}) : error : Unexpected token `{rest}` (token: `Invalid`). Expecting a closing `]` for an array\n"));
        }
        out.push_str(&format!("{at}({row},{next}) : error : Unexpected token found `{rest}` while expecting token `newline`\n"));
        if array {
            let tail = text[end..].trim_start();
            let close = tail.find(']')?;
            let extra = &tail[..close];
            if !extra.is_empty() {
                let n = extra.strip_prefix(',')?.trim();
                if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) || !extra.ends_with('\n')
                {
                    return None;
                }
                let comma = text.len() - tail.len();
                let (r, c) = position(text, comma);
                let (_, last) = position(text, comma + extra.trim_end().len());
                out.push_str(&format!("{at}({r},{c}) : error : Unexpected token [,] found\n{at}({r},{last}) : error : Expecting `=` after a key instead of ␤\n"));
            }
            let (r, c) = position(text, text.len() - tail.len() + close);
            out.push_str(&format!(
                "{at}({r},{c}) : error : Unexpected token []] found\n"
            ));
        }
    } else {
        return None;
    }
    Some(out)
}

// Restrict recovery to punctuation at a rejected key, never to a value.
// Consume complete bad prefixes and comment-only lines in a single pass.
// Reparse only the remainder, so multiline strings and tables stay opaque.
fn key_tokens(at: &str, text: &str, error: &toml_edit::TomlError) -> Option<String> {
    if ![
        "invalid key-value pair",
        "invalid unquoted key",
        "unquoted keys cannot be empty",
        "key with no value",
        "missing value for key",
        "missing table open",
    ]
    .iter()
    .any(|s| error.message().starts_with(s))
    {
        return None;
    }
    let offset = error.span()?.start;
    let start = text.get(..offset)?.rfind('\n').map_or(0, |i| i + 1);
    let (mut row, _) = position(text, start);
    let mut out = String::new();
    let mut line_start = start;
    for line in text[start..].split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let mut rest = body.trim_start_matches([' ', '\t']);
        while let Some(&byte) = rest
            .as_bytes()
            .first()
            .filter(|&&b| decisions::unexpected_key_byte(b))
        {
            let col = body.len() - rest.len() + 1;
            out.push_str(&format!(
                "{at}({row},{col}) : error : Unexpected token [{}] found\n",
                char::from(byte)
            ));
            rest = rest[1..].trim_start_matches([' ', '\t']);
        }
        if out.is_empty() {
            return None;
        }
        if !rest.is_empty() && !rest.starts_with('#') {
            let tail = &text[line_start + body.len() - rest.len()..];
            if let Err(next) = Document::parse(tail) {
                if next.message().starts_with("key with no value")
                    && next.span()?.start <= rest.len()
                {
                    let col = body.chars().count() + 1;
                    let token = if line.ends_with('\n') { "␤" } else { "<eof>" };
                    out.push_str(&format!(
                        "{at}({row},{col}) : error : Expecting `=` after a key instead of {token}\n"
                    ));
                } else {
                    let pos = next.span()?.start;
                    if rest.as_bytes().get(pos) != Some(&b'}')
                        || Document::parse(rest[..pos].trim_end()).is_err()
                    {
                        return None;
                    }
                    let col = body.len() - rest.len() + rest[..pos].chars().count() + 1;
                    out.push_str(&format!("{at}({row},{col}) : error : Unexpected token found `}}` (token: `closebrace`) while expecting token `newline`\n"));
                }
            }
            break;
        }
        line_start += line.len();
        row += 1;
    }
    Some(out)
}

fn decode<'a>(
    snapshot: &'a Snapshot,
    path: &str,
    at: &str,
    full: bool,
) -> Result<Document<&'a str>, Fault> {
    let bytes = snapshot
        .files
        .get(path)
        .ok_or_else(|| {
            parse_error(
                at,
                if full {
                    "FILEMAP source is unavailable in this snapshot"
                } else {
                    "included file is unavailable in this snapshot"
                },
            )
        })?
        .bytes();
    match decisions::framing(
        decisions::strict(full, path == MAP),
        bytes.starts_with(&[0xef, 0xbb, 0xbf]),
        bytes.last() == Some(&b'\n'),
        bytes.contains(&b'\r'),
    ) {
        1 => return Err(parse_error(at, "bytes contain a UTF-8 BOM")),
        2 => {
            return Err(parse_error(
                at,
                "bytes must be strict UTF-8 without BOM/CR and end in LF",
            ));
        }
        _ => (),
    }
    let text =
        std::str::from_utf8(bytes).map_err(|_| parse_error(at, "bytes are not strict UTF-8"))?;
    Document::parse(text).map_err(|e| {
        let reason = key_tokens(at, text, &e)
            .or_else(|| value_token(at, text, &e))
            .unwrap_or_else(|| syntax(at, text, e));
        parse_error(at, &format!("invalid TOML: {reason}"))
    })
}

pub(super) fn required_fragments(snapshot: &Snapshot) -> Result<Vec<String>, Fault> {
    Ok(header(&decode(snapshot, MAP, MAP, true)?, MAP)?.1)
}

fn header(root: &Document<&str>, at: &str) -> Result<(i64, Vec<String>), Fault> {
    let version = root
        .get("schema_version")
        .and_then(Item::as_integer)
        .filter(|v| (2..=6).contains(v))
        .ok_or_else(|| parse_error(at, "root schema_version must be 2, 3, 4, 5 or 6"))?;
    let mut paths = vec![];
    if let Some(include) = root.get("include") {
        let bad = || {
            parse_error(
                at,
                "include must be a nonempty array of FILEMAP.<scope>.toml names; scope segments use lowercase letters and digits, separated by dots",
            )
        };
        for value in include
            .as_array()
            .filter(|a| !a.is_empty())
            .ok_or_else(bad)?
        {
            let path = format!("Meta/{}", value.as_str().ok_or_else(bad)?);
            if path == MAP || !git_projection::document(&path) {
                return Err(bad());
            }
            paths.push(path);
        }
        if !super::ordered(paths.iter().map(String::as_str), true) {
            return Err(parse_error(
                at,
                "include names must be unique and ordinally sorted",
            ));
        }
    }
    Ok((version, paths))
}

pub(super) fn resolve(
    snapshot: &Snapshot,
    full: bool,
    protected: bool,
) -> Result<Vec<(String, Document<&str>)>, Fault> {
    let at = if protected {
        format!("protected-base {MAP}")
    } else {
        MAP.into()
    };
    let root = decode(snapshot, MAP, &at, full)?;
    let (version, paths) = header(&root, &at)?;
    let mut docs = vec![];
    docs.push((at, root));
    for path in paths {
        let doc = decode(snapshot, &path, &path, full)?;
        if doc.len() != 2
            || !doc.contains_key("files")
            || doc.get("schema_version").and_then(Item::as_integer) != Some(version)
        {
            return Err(parse_error(
                &path,
                &format!(
                    "included files require exactly schema_version = {version} and nonempty files tables; nested include, resources, and residence_policy are not allowed"
                ),
            ));
        }
        tables(doc.as_table(), &path, true)?;
        docs.push((path, doc));
    }
    Ok(docs)
}

#[cfg(test)]
mod tests {
    use super::super::{DOMAINS, MAP, Snapshot, domains, load, ordered, projection};
    use crate::source_entry::snapshot::Entry;

    const EXTRA: &str = r#"residence_policy={case_id="X",desired="x",known_violation_count=0,status="x"}
evidence.artifact_kinds.txt={profile="opaque-text",selectors=["x"],path_selectors=["formal"]}
"#;
    const YAML: &str = "domains: {A: {stratum: S2, definition: text}}";
    const A: &str = "Meta/FILEMAP.a.toml";

    #[test]
    fn key_diagnostics_survive_multiple_faults_and_nested_tables() {
        for (text, path, count, location) in [
            ("a=1\na=2\na=3\n__duplicate_at_4=9\n", "a", 2, "1,1"),
            ("foo.a=42\nfoo.a=43\n", "foo.a", 1, "1,1"),
            ("[foo.bar]\nx=1\nx=2\n", "foo.bar.x", 1, "2,1"),
            ("a=[[{x=1,x=2}]]\n", "a.[0].[0].x", 1, "1,6"),
        ] {
            let err = toml_edit::Document::parse(text).unwrap_err();
            let message = super::syntax(MAP, text, err);
            assert_eq!(message.matches(&format!("The key `{path}`")).count(), count);
            assert!(message.contains(&format!("is already defined at ({location})")));
        }
    }

    #[test]
    fn nested_delimiters_report_syntax_before_duplicate_keys() {
        let text = "a=1\na=2\nfiles = [{pattern='a', exclude=['b',\n";
        let err = toml_edit::Document::parse(text).unwrap_err();
        let message = super::syntax(MAP, text, err);
        let lines: Vec<_> = message.lines().collect();
        assert_eq!(lines.len(), 4);
        assert!(lines[0].ends_with("Unexpected token `<eof>` for a value"));
        assert!(lines[1].ends_with("for an array"));
        assert!(lines[2].contains("while parsing inline table"));
        assert_eq!(lines[1], lines[3]);

        let text = "files = [\n  1 2\n";
        let err = toml_edit::Document::parse(text).unwrap_err();
        let message = super::syntax(MAP, text, err);
        assert!(message.starts_with(&format!("{MAP}(2,5) : error : Missing a `,`")));
        assert!(message.ends_with("for an array\n"));
    }

    #[test]
    fn truncated_arrays_report_both_the_missing_value_and_the_unclosed_delimiters() {
        let close =
            "Unexpected token `<eof>` (token: `Eof`). Expecting a closing `]` for an array\n";
        for (path, text) in [
            (MAP, "schema_version = 6\nfiles = [\n"),
            (A, "files = [1,\n# unfinished\n"),
        ] {
            let err = toml_edit::Document::parse(text).unwrap_err();
            assert_eq!(
                super::syntax(path, text, err),
                format!(
                    "{path}(3,1) : error : Unexpected token `<eof>` for a value\n{path}(1,1) : error : {close}"
                )
            );
        }
        let text = "files = [[1 # trailing comma in a comment,\n";
        let err = toml_edit::Document::parse(text).unwrap_err();
        assert_eq!(
            super::syntax(MAP, text, err),
            format!("{MAP}(2,1) : error : {close}").repeat(2)
        );
    }

    #[test]
    fn duplicate_keys_report_their_table_path_and_original_declaration() {
        for (text, key, at, first, original) in [
            (
                "\"schema_version\" = 6\nschema_version = 6\n",
                "schema_version",
                "2,1",
                "1,1",
                "\"schema_version\" = 6",
            ),
            (
                "schema_version = 6\nfiles = [{pattern=\"x\",pattern=\"y\"}]\n",
                "files.[0].pattern",
                "2,23",
                "2,11",
                "pattern=\"x\"",
            ),
            (
                "schema_version = 6\nfiles = [{pattern = '😺',pattern='y'}]\n",
                "files.[0].pattern",
                "2,25",
                "2,11",
                "pattern = '😺'",
            ),
            (
                "[[files]]\npattern = 'a'\n[[files]]\npattern = 'b'\npattern = 'c'\n",
                "files.[1].pattern",
                "5,1",
                "4,1",
                "pattern = 'b'",
            ),
        ] {
            let err = toml_edit::Document::parse(text).unwrap_err();
            assert_eq!(
                super::syntax(MAP, text, err),
                format!(
                    "{MAP}({at}) : error : The key `{key}` is already defined at ({first}) with `{original}` and cannot be redefined\n"
                )
            );
        }
    }

    fn put(snapshot: &mut Snapshot, path: &str, text: &str) {
        snapshot.files.insert(
            path.into(),
            Entry {
                body: Some(text.as_bytes().into()),
                identity: None,
                mode: "100644",
            },
        );
    }

    fn snapshot(root: &str) -> Snapshot {
        let mut snapshot = Snapshot::default();
        put(&mut snapshot, MAP, root);
        put(&mut snapshot, DOMAINS, YAML);
        snapshot
    }

    fn row(pattern: &str, extra: &str) -> String {
        format!(
            r#"{{pattern="{pattern}",kind="truth",admission_plane="content",produced_by="none",consumed_by=["Lean"],verified_by=["lean-build"],artifact_id="none",runtime_disposition="committed-source"{extra}}}"#
        )
    }

    fn full(rows: &[String]) -> Snapshot {
        snapshot(&format!(
            "schema_version=6\nfiles=[{}]\n{EXTRA}",
            rows.join(",")
        ))
    }

    const CANONICAL: &str = "domains:\n  A:\n    stratum: S2\n    definition: text\n";

    #[test]
    fn canonical_policy_uses_semantic_filemap_and_exact_domain_bytes() {
        let mut data = full(&[row("**", "")]);
        let policy = load(&data).unwrap();
        assert_eq!(
            crate::report_sources::sha256_hex(&policy.map.canonical),
            "b506604822d50c7c7bb656aff4b3498fa11d6dddc9979ace2d316a7a849858eb"
        );
        assert_eq!(policy.canonical_domains, CANONICAL.as_bytes());
        let raw = data.text(MAP).unwrap().to_owned();
        put(
            &mut data,
            MAP,
            &raw.replace("desired=\"x\"", "desired=\"other\""),
        );
        assert_eq!(
            policy.check_policy_bytes(&data).unwrap_err(),
            "Repository domain bytes do not match the validated canonical policy."
        );
        put(&mut data, DOMAINS, CANONICAL);
        assert_eq!(
            policy.check_policy_bytes(&data).unwrap_err(),
            "Repository FILEMAP policy differs from the validated canonical policy."
        );
        put(&mut data, MAP, &format!("# ignored\n{raw}"));
        policy.check_policy_bytes(&data).unwrap();
    }

    #[test]
    fn flattened_rows_and_lists_round_trip_without_the_fragments() {
        let mut data = snapshot(&format!(
            "schema_version=6\ninclude=['FILEMAP.a.toml']\nfiles=[{}]\n{}",
            row("z", ",digestion_source=true"),
            EXTRA.replace("[\"x\"]", "[\"z\",\"a\"]")
        ));
        put(
            &mut data,
            A,
            &format!(
                "schema_version=6\nfiles=[{}]\n",
                row("a", ",symlink={target='b',kind='file'}")
            ),
        );
        put(&mut data, DOMAINS, CANONICAL);
        let policy = load(&data).unwrap();
        let canonical = std::str::from_utf8(&policy.map.canonical).unwrap();
        assert!(canonical.contains("selectors = [\"a\", \"z\"]\n"));
        assert!(
            canonical.find("pattern = \"a\"").unwrap() < canonical.find("pattern = \"z\"").unwrap()
        );
        assert!(canonical.contains("symlink = { target = \"b\", kind = \"file\" }\n"));
        assert!(canonical.ends_with("digestion_source = true\n"));
        assert!(!canonical.contains("include"));
        policy.check_policy_bytes(&data).unwrap();
    }

    #[test]
    fn quoted_fields_escape_controls_and_preserve_non_ascii_scalars() {
        let mut data = full(&[row("**", "")]);
        let text = data.text(MAP).unwrap().replace(
            "desired=\"x\"",
            r#"desired="x\u000b\u007f\u0085\n\t\b\r\f\"\\λ😀x""#,
        );
        put(&mut data, MAP, &text);
        put(&mut data, DOMAINS, CANONICAL);
        let policy = load(&data).unwrap();
        assert!(
            std::str::from_utf8(&policy.map.canonical)
                .unwrap()
                .contains(r#"desired = "x\u000B\u007F\u0085\n\t\b\r\f\"\\λ😀x""#)
        );
        policy.check_policy_bytes(&data).unwrap();
    }

    #[test]
    fn token_errors_are_distinct_from_noncanonical_yaml_padding() {
        for (token, display) in [
            ('\0', "\\u0;"),
            ('\x0b', "\\v"),
            ('\x1b', "\\u1B;"),
            ('\x7f', "\x7f"),
        ] {
            let data = snapshot(&format!("{token}schema_version=6\n"));
            assert_eq!(
                load(&data).err().unwrap(),
                format!(
                    "Invalid FILEMAP at {MAP}: invalid TOML: {MAP}(1,1) : error : Unexpected token [{display}] found\n."
                )
            );
        }
        let mut data = full(&[row("**", "")]);
        put(&mut data, DOMAINS, &format!("\0{CANONICAL}"));
        assert!(load(&data).unwrap().check_policy_bytes(&data).is_err());
        put(
            &mut data,
            DOMAINS,
            &CANONICAL.replace("domains", "dom\0ains"),
        );
        assert!(load(&data).is_err());
        put(&mut data, DOMAINS, CANONICAL);
        load(&data).unwrap().check_policy_bytes(&data).unwrap();
    }

    #[test]
    fn fragments_are_checked_before_the_next_read_but_rows_wait() {
        let mut data = snapshot("schema_version=5\ninclude=['FILEMAP.a.toml','FILEMAP.b.toml']\n");
        put(&mut data, A, "schema_version=5\nfiles=[]\n");
        assert_eq!(
            load(&data).err().unwrap(),
            "Invalid FILEMAP at Meta/FILEMAP.a.toml: files must contain at least one entry."
        );
        put(&mut data, A, "schema_version=5\nfiles=[{}]\n");
        assert_eq!(
            load(&data).err().unwrap(),
            "Invalid FILEMAP at Meta/FILEMAP.b.toml: FILEMAP source is unavailable in this snapshot."
        );
        put(
            &mut data,
            MAP,
            "schema_version=5\ninclude=['FILEMAP.a.toml','FILEMAP.Bad.toml']\n",
        );
        assert!(
            load(&data)
                .err()
                .unwrap()
                .contains("include must be a nonempty array")
        );
    }

    #[test]
    fn filemap_tokens_keep_positions_and_do_not_override_byte_framing() {
        for (input, problem) in [
            ("{", "(1,1) : error : Unexpected token [{] found\n"),
            (" \t{ \n", "(1,3) : error : Unexpected token [{] found\n"),
            (
                "schema_version=6\r\n   }\r\n",
                "(2,4) : error : Unexpected token [}] found\n",
            ),
            (
                "x=1\n\n# near\n\t{ \t# err\n",
                "(4,2) : error : Unexpected token [{] found\n",
            ),
            (
                "x = {a=1}\n{",
                "(2,1) : error : Unexpected token [{] found\n",
            ),
            (
                "{\nkey = 1\n",
                "(1,1) : error : Unexpected token [{] found\n",
            ),
            (
                "{ #\n}\n",
                "(1,1) : error : Unexpected token [{] found\nMeta/FILEMAP.toml(2,1) : error : Unexpected token [}] found\n",
            ),
            (
                "{}",
                "(1,1) : error : Unexpected token [{] found\nMeta/FILEMAP.toml(1,2) : error : Unexpected token [}] found\n",
            ),
            (
                "%name",
                "(1,1) : error : Unexpected token [%] found\nMeta/FILEMAP.toml(1,6) : error : Expecting `=` after a key instead of <eof>\n",
            ),
            (
                "{a=1}",
                "(1,1) : error : Unexpected token [{] found\nMeta/FILEMAP.toml(1,5) : error : Unexpected token found `}` (token: `closebrace`) while expecting token `newline`\n",
            ),
            (
                "a = [\n%\n]\n",
                "(2,1) : error : Unexpected token `%` for a value\n",
            ),
            (
                "a = [% , 1]\n",
                "(1,6) : error : Unexpected token `%` for a value\n",
            ),
            (
                "a = [\n% # note\n]\n",
                "(2,1) : error : Unexpected token `%` for a value\n",
            ),
            (
                "a = {\na = %\n}\n",
                "(2,5) : error : Unexpected token `%` for a value\n",
            ),
            (
                "!\nfoo = \"\"\"\n}\n\"\"\"\n",
                "(1,1) : error : Unexpected token [!] found\n",
            ),
            (
                "x = [\n{\n a=1\n}\n]\n{\n",
                "(6,1) : error : Unexpected token [{] found\n",
            ),
            (
                "{abc\n",
                "(1,1) : error : Unexpected token [{] found\nMeta/FILEMAP.toml(1,5) : error : Expecting `=` after a key instead of ␤\n",
            ),
            (
                "{a=1}\n",
                "(1,1) : error : Unexpected token [{] found\nMeta/FILEMAP.toml(1,5) : error : Unexpected token found `}` (token: `closebrace`) while expecting token `newline`\n",
            ),
            (
                "a=[%foo]\n",
                "(1,4) : error : Unexpected token `%` for a value\nMeta/FILEMAP.toml(1,5) : error : Unexpected token `foo` (token: `Invalid`). Expecting a closing `]` for an array\nMeta/FILEMAP.toml(1,5) : error : Unexpected token found `foo` while expecting token `newline`\nMeta/FILEMAP.toml(1,8) : error : Unexpected token []] found\n",
            ),
            (
                "a=[.5]\n",
                "(1,4) : error : Unexpected token `.` for a value\nMeta/FILEMAP.toml(1,5) : error : Missing a `,` (token: comma) to separate items in an array\n",
            ),
            (
                "a=[}]\n",
                "(1,4) : error : Unexpected token `}` for a value\n",
            ),
            (
                "a={,}\n",
                "(1,4) : error : Unexpected token `Comma` while parsing inline table. Expecting a bare key or string instead of `,`\nMeta/FILEMAP.toml(1,4) : error : Unexpected token found `,` (token: `comma`) while expecting token `newline`\nMeta/FILEMAP.toml(1,5) : error : Unexpected token [}] found\n",
            ),
            (
                "a=[{,]\n",
                "(1,5) : error : Unexpected token `Comma` while parsing inline table. Expecting a bare key or string instead of `,`\n",
            ),
            (
                "a=!!\n",
                "(1,3) : error : Unexpected token `!` for a value\nMeta/FILEMAP.toml(1,4) : error : Unexpected token found `!` while expecting token `newline`\n",
            ),
            (
                "a = [\n%foo, 3\n]\n",
                "(2,1) : error : Unexpected token `%` for a value\nMeta/FILEMAP.toml(2,2) : error : Unexpected token `foo` (token: `Invalid`). Expecting a closing `]` for an array\nMeta/FILEMAP.toml(2,2) : error : Unexpected token found `foo` while expecting token `newline`\nMeta/FILEMAP.toml(2,5) : error : Unexpected token [,] found\nMeta/FILEMAP.toml(2,8) : error : Expecting `=` after a key instead of ␤\nMeta/FILEMAP.toml(3,1) : error : Unexpected token []] found\n",
            ),
            (
                "a=[\n++\n ]\n",
                "(2,1) : error : Unexpected token `+` for a value\nMeta/FILEMAP.toml(2,2) : error : Unexpected token `+` (token: `Invalid`). Expecting a closing `]` for an array\nMeta/FILEMAP.toml(2,2) : error : Unexpected token found `+` while expecting token `newline`\nMeta/FILEMAP.toml(3,2) : error : Unexpected token []] found\n",
            ),
            (
                "a = [\nabc\n]\n",
                "(2,1) : error : Unexpected token `abc` for a value\n",
            ),
        ] {
            let data = snapshot(input);
            let error = format!("Invalid FILEMAP at {MAP}: invalid TOML: {MAP}{problem}.");
            for (source, detail) in [
                ("candidate", error.clone()),
                (
                    "protected-base",
                    error.replace(MAP, &format!("protected-base {MAP}")),
                ),
            ] {
                assert_eq!(
                    projection(&data, source).err().unwrap(),
                    format!("{source} FILEMAP cannot be parsed: {detail}"),
                    "{input:?}"
                );
            }
            if input.ends_with('\n') && !input.contains('\r') {
                assert_eq!(load(&data).err().unwrap(), error);
            } else {
                assert!(load(&data).err().unwrap().contains("end in LF"));
            }
        }
        for token in r"{}=;@?!+:%)(/\,~".chars() {
            let data = snapshot(&format!("{token}\n"));
            assert_eq!(
                load(&data).err().unwrap(),
                format!(
                    "Invalid FILEMAP at {MAP}: invalid TOML: {MAP}(1,1) : error : Unexpected token [{token}] found\n."
                )
            );
        }
        let valid = full(&[row("**", "")]);
        assert!(projection(&valid, "candidate").is_ok());
        assert!(load(&valid).is_ok());
    }

    #[test]
    fn only_the_plane_root_accepts_empty_files_and_noncanonical_framing() {
        let data = snapshot("schema_version=2\r\nfiles=[]");
        assert!(projection(&data, "protected-base").unwrap().is_empty());
        assert!(load(&data).err().unwrap().contains("end in LF"));
        let mut data = snapshot("schema_version=2\ninclude=['FILEMAP.a.toml']\n");
        put(&mut data, A, "schema_version=2\nfiles=[]\n");
        assert_eq!(
            projection(&data, "protected-base").err().unwrap(),
            "protected-base FILEMAP: Invalid FILEMAP at Meta/FILEMAP.a.toml: files must contain at least one entry."
        );
        put(&mut data, A, "\u{feff}schema_version=2");
        assert_eq!(
            projection(&data, "candidate").err().unwrap(),
            "candidate FILEMAP cannot be parsed: Invalid FILEMAP at Meta/FILEMAP.a.toml: bytes contain a UTF-8 BOM."
        );
    }

    #[test]
    fn exclusion_format_precedes_plane_pattern_and_the_next_row() {
        let data = full(&[row("?", ",exclude=['b','a']"), "{}".into()]);
        assert_eq!(
            projection(&data, "candidate").err().unwrap(),
            "candidate FILEMAP cannot be parsed: Invalid FILEMAP at Meta/FILEMAP.toml:files[0]: exclude must be unique and ordinally sorted."
        );
        assert_eq!(load(&data).err().unwrap(), "unsafe FILEMAP pattern: ?");
        let data = full(&[row("?", ""), "{}".into()]);
        assert_eq!(
            projection(&data, "candidate").err().unwrap(),
            "candidate FILEMAP: FILEMAP-PATTERN-UNSAFE: unsafe FILEMAP pattern: ?"
        );
    }

    #[test]
    fn ties_are_global_and_malformed_rows_precede_order_failures() {
        let a = row("a", "");
        let data = full(&[row("b", ""), a.clone(), "{}".into()]);
        assert!(
            load(&data)
                .err()
                .unwrap()
                .contains("files[2]: FILEMAP-ADMISSION-PLANE-MISSING")
        );
        let data = full(&[a.clone(), a]);
        assert!(
            load(&data)
                .err()
                .unwrap()
                .contains("across all included files")
        );
        assert!(ordered(["\u{10000}", "\u{e000}"].into_iter(), true));
        assert!(!ordered(["a", "a"].into_iter(), true));
        assert!(ordered(["a", "a"].into_iter(), false));
    }

    #[test]
    fn link_identity_and_coverage_precede_evidence_and_domains() {
        let link = row("dir/a", ",symlink={target='../x',kind='file'}");
        let mut data = full(&[row("**", ""), link.clone()]);
        put(&mut data, DOMAINS, "domains: &x {}");
        assert_eq!(
            load(&data).err().unwrap(),
            "Invalid FILEMAP at Meta/FILEMAP.toml: symlink path dir/a must match exactly one FILEMAP entry."
        );
        for (target, msg) in [
            ("a", "cannot alias"),
            ("..", "repository root"),
            ("../..", "canonical relative"),
            ("../.GIT/x", "cannot alias"),
        ] {
            let data = full(&[link.replace("../x", target)]);
            assert!(load(&data).err().unwrap().contains(msg), "{target}");
        }
        let data = full(&[link]);
        assert_eq!(load(&data).unwrap().lookup("dir/a"), (63, 1, 0));
    }

    #[test]
    fn yaml_event_errors_precede_duplicates_and_shape_precedes_semantics() {
        let parse = domains::parse;
        assert_eq!(
            parse("domains: {}\ndomains: {}\nother: &a []").unwrap_err(),
            "YAML anchor is forbidden in domains.yaml."
        );
        assert_eq!(
            parse("domains: {A: {stratum: S1, 'stratum': S2}}").unwrap_err(),
            "Duplicate key stratum"
        );
        assert_eq!(
            parse("domains: {A: {stratum: S9, definition: x}, B: []}").unwrap_err(),
            "domain B must be a mapping."
        );
        assert_eq!(
            parse(
                "domains: {Z: {definition: null, stratum: S2}, A: {stratum: S1, definition: '~'}}"
            )
            .unwrap_err(),
            "Domain A definition is not a canonical plain scalar."
        );
    }

    #[test]
    fn yaml_block_and_flow_preserve_scalar_values_and_recover() {
        assert_eq!(
            domains::parse("domains: *x").unwrap_err(),
            "YAML alias is forbidden in domains.yaml."
        );
        assert_eq!(
            domains::parse("domains: {<<: {}}").unwrap_err(),
            "YAML merge key is forbidden at domains."
        );
        let block = "---\r\ndomains:\r\n  'A':\r\n    definition: >-\r\n      one\r\n      two\r\n    stratum: \"\\x532\" # comment\r\n...\r\n";
        assert_eq!(
            domains::parse(block).unwrap(),
            domains::parse(YAML).unwrap()
        );
        assert_eq!(domains::parse(YAML).unwrap()["A"], 2);
        assert!(
            domains::parse("domains: {A: {stratum: S2, definition: 'a # b'}}")
                .unwrap_err()
                .contains("canonical plain scalar")
        );
    }

    // TestFileMap.Canonical and TestFileMap.Domains from StrataLint.ConfigurationTestSupport.
    const CONFIG_DOMAINS: &str = "domains:
  Carrier:
    stratum: S0
    definition: The golden integer carrier.
  Conventions:
    stratum: S0
    definition: Canonical W-digit conventions.
  Phase:
    stratum: S1
    definition: Additive golden-ratio phases modulo one.
  Weil:
    stratum: S3
    definition: Classical zeta conventions and Weil test functions.
";

    fn config_entry(pattern: &str, kind: &str, plane: &str, users: &str, checks: &str) -> String {
        format!(
            "[[files]]\npattern = \"{pattern}\"\nkind = \"{kind}\"\nadmission_plane = \"{plane}\"\n\
             produced_by = \"none\"\nconsumed_by = {users}\nverified_by = {checks}\n\
             artifact_id = \"none\"\nruntime_disposition = \"committed-source\"\n"
        )
    }

    fn config_filemap() -> String {
        let mut map = String::from(
            r#"schema_version = 6

[residence_policy]
case_id = "TEST"
desired = "data-must-live-outside-tools"
known_violation_count = 0
status = "closed"

[evidence.artifact_kinds."csv"]
profile = "opaque-text"
selectors = ["result"]
path_selectors = ["formal"]

[evidence.artifact_kinds."json"]
profile = "structured-json"
selectors = ["check", "legacy", "quote", "result", "run"]
path_selectors = ["experiments", "formal", "kernels", "special"]

[evidence.artifact_kinds."md"]
profile = "opaque-text"
selectors = ["result"]
path_selectors = ["formal", "special"]

[evidence.artifact_kinds."py"]
profile = "opaque-text"
selectors = ["source"]
path_selectors = ["formal", "kernels"]

[evidence.artifact_kinds."txt"]
profile = "opaque-text"
selectors = ["result"]
path_selectors = ["formal"]

[evidence.artifact_kinds."yaml"]
profile = "structured-yaml"
selectors = ["result", "run", "spec"]
path_selectors = ["experiments", "formal"]

[evidence.artifact_kinds."yml"]
profile = "structured-yaml"
selectors = ["result", "run", "spec"]
path_selectors = ["experiments", "formal"]
"#,
        );
        let patterns = "
            .github/** .gitignore AGENTS.md Blueprint/** CLAUDE.md Chronicle/** D5/**
            Directory.Build.props Directory.Packages.props Evidence/** Generated/** Golden/**
            Library/** Makefile Meta/BACKFILL.yaml Meta/Digestion/** Meta/FILEMAP.*.toml
            Meta/FILEMAP.toml Meta/ReportConsumers/lean-report.json
            Meta/ReportConsumers/scribe-content.json Meta/ReportProducers/lean-report.json
            Meta/ReportProducers/scribe-content.json Meta/ci-checks.json Meta/ci-resources.json
            Meta/domains.yaml Meta/engineering-projects.json Meta/judge-seed.json
            Meta/package-materials.json Papers/** Problems/** README.md Reg/Catalogs/**/*.lean
            Reg/D5/**/*.lean Reg/Support/**/*.lean Reg/lake-manifest.json Reg/lakefile.toml
            Trureturing.lean agents/CONTEXT.md agents/adversary.md docs/CONTRIBUTING.md
            docs/GOVERNANCE.md docs/develop/spec/** docs/develop/theory/** docs/reports/**/*.json
            global.json lake-manifest.json lakefile.toml lean-report-inputs.json
            lean-toolchain tools/**";
        let reader = r#"["reader"]"#;
        let lean = r#"["Lean", "StrataLint"]"#;
        let policy = r#"["repository-policy"]"#;
        for pattern in patterns.split_ascii_whitespace() {
            let (kind, plane, users, checks) = match pattern {
                "Reg/lake-manifest.json" | "Reg/lakefile.toml" => {
                    ("program", "judge", lean, policy)
                }
                "Reg/Catalogs/**/*.lean" | "Reg/D5/**/*.lean" | "Reg/Support/**/*.lean" => (
                    "data",
                    "content",
                    lean,
                    r#"["lean-build", "lean-inspector"]"#,
                ),
                "docs/reports/**/*.json" => {
                    ("data", "content", r#"["agent"]"#, r#"["SnapshotDecoder"]"#)
                }
                "lean-report-inputs.json" => (
                    "data",
                    "judge",
                    r#"["lean-inspector"]"#,
                    r#"["LeanReportSelection"]"#,
                ),
                p if p.starts_with("Meta/") && p != "Meta/ci-resources.json" => {
                    ("data", "judge", reader, policy)
                }
                _ => ("program", "judge", reader, policy),
            };
            map.push_str(&config_entry(pattern, kind, plane, users, checks));
            if matches!(
                pattern,
                "docs/CONTRIBUTING.md" | "docs/GOVERNANCE.md" | "docs/develop/theory/**"
            ) {
                map.push_str("digestion_source = true\n");
            }
        }
        map
    }

    fn config_snapshot(map: &str) -> Snapshot {
        let mut data = snapshot(map);
        put(&mut data, DOMAINS, CONFIG_DOMAINS);
        data
    }

    #[test]
    fn policy_loader_normalizes_both_spellings_to_stable_canonical_bytes() {
        use crate::report_sources::sha256_hex;

        let map = config_filemap();
        let canonical = config_snapshot(&map);
        let hex = map.replace("schema_version = 6", "schema_version = 0x6");
        let quoted = CONFIG_DOMAINS.replace("stratum: S0", "stratum: \"S0\"");
        assert!(map.ends_with('\n'));
        assert_ne!(hex, map);
        assert_ne!(quoted, CONFIG_DOMAINS);
        let mut yaml = config_snapshot(&map);
        put(&mut yaml, DOMAINS, &quoted);
        for input in [&canonical, &canonical, &config_snapshot(&hex), &yaml] {
            let policy = load(input).unwrap();
            assert_eq!(policy.map.canonical.as_ref(), map.as_bytes());
            assert_eq!(policy.canonical_domains, CONFIG_DOMAINS.as_bytes());
            assert_eq!(
                sha256_hex(&policy.map.canonical),
                "35821b7f3c73f4546edb4d5a326d06de9c1028e856c943e25a68fb431045d2da"
            );
            assert_eq!(
                sha256_hex(&policy.canonical_domains),
                "ec31bb885b0178ef527ba95a5984ede06e77b6178e6b2bfd57f3b2176e6419e4"
            );
            assert_eq!(policy.domains.len(), 4);
            assert_eq!(policy.evidence.len(), 7);
            assert_eq!(policy.evidence_profiles.len(), 7);
            policy.check_policy_bytes(&canonical).unwrap();
        }
    }

    #[test]
    fn policy_loader_rejects_invalid_documents_with_the_original_reason() {
        let map = config_filemap();
        let mut data = config_snapshot(&map);
        let old = map.replace("schema_version = 6", "schema_version = 4");
        let unknown = format!("unknown_key = true\n{map}");
        let profile = map.replace("structured-json", "structured-toml");
        for (input, reason) in [
            (old, "schema_version must be 6"),
            (unknown, "unknown keys [unknown_key] or missing keys []"),
            (profile, "unknown Evidence profile for json"),
        ] {
            put(&mut data, MAP, &input);
            let expected = format!("Invalid FILEMAP at {MAP}: {reason}.");
            assert_eq!(load(&data).err().unwrap(), expected);
        }
        put(&mut data, MAP, &map);
        let anchor = CONFIG_DOMAINS.replace("domains:", "domains: &root");
        let tag = CONFIG_DOMAINS.replace("stratum: S0", "stratum: !custom S0");
        let merge = CONFIG_DOMAINS.replace("domains:\n", "domains:\n  <<: {}\n");
        for (input, reason) in [
            (
                format!("{CONFIG_DOMAINS}domains: {{}}\n"),
                "Duplicate key domains",
            ),
            (anchor, "YAML anchor is forbidden in domains.yaml."),
            (
                "domains: *root\n".to_owned(),
                "YAML alias is forbidden in domains.yaml.",
            ),
            (tag, "YAML custom tag is forbidden in domains.yaml."),
            (merge, "YAML merge key is forbidden at domains."),
        ] {
            put(&mut data, DOMAINS, &input);
            assert_eq!(load(&data).err().unwrap(), reason);
        }
        put(&mut data, DOMAINS, CONFIG_DOMAINS);
        load(&data).unwrap().check_policy_bytes(&data).unwrap();
    }

    fn check_path(map: &str, path: &str, matches: i32, error: Option<&str>) {
        use crate::source_entry::rules;

        let policy = load(&config_snapshot(map)).unwrap();
        assert_eq!(policy.lookup(path).1, matches, "{path}");
        let admitted = rules::valid_path(path, &policy).unwrap();
        assert_eq!(admitted, error.is_none(), "{path}");
        let mut current = Snapshot::default();
        put(&mut current, path, "");
        let findings = rules::path_findings(&current, &policy).unwrap();
        assert_eq!(
            findings.len(),
            usize::from(!admitted),
            "{path}: {findings:?}"
        );
        if let Some(message) = error {
            let row = &findings[0];
            assert_eq!((row.rule, row.severity, row.effect), (0, 2, 1));
            assert_eq!(row.path.0, Some(path.encode_utf16().collect()));
            assert_eq!(
                row.message.0,
                Some(message.encode_utf16().collect()),
                "{path}"
            );
        }
    }

    fn registered(map: &str, pattern: &str, kind: &str, plane: &str, verifier: &str) -> String {
        let before = match pattern {
            "D05/**" => "D5/**",
            p if p.starts_with("D8/") => "Directory.Build.props",
            _ => "tools/**",
        };
        let next = format!("[[files]]\npattern = \"{before}\"");
        let mut text = map.to_owned();
        let entry = config_entry(pattern, kind, plane, r#"["Lean"]"#, verifier);
        text.insert_str(map.find(&next).unwrap(), &entry);
        text
    }

    #[test]
    fn strict_sources_require_lean_verified_truth_without_a_gid() {
        let map = config_filemap();
        let glob = "strict/**/*.lean";
        let lean = r#"["lean-build"]"#;
        let strict = "strict sources must be Lean-verified mathematical source files";
        let absent = "path must match exactly one FILEMAP entry; matches=0";
        let other = "unknown top-level artifact";
        for (pattern, path, count, error) in [
            (glob, "strict/OmegaInit.lean", 1, None),
            (
                glob,
                "strict/OmegaMathlib/Logic/Function/Defs.lean",
                1,
                None,
            ),
            (glob, "strict/OmegaInit/Prelude.md", 0, Some(absent)),
            (
                "strict/**",
                "strict/OmegaInit/Prelude.olean",
                1,
                Some(strict),
            ),
            ("strict/tool.py", "strict/tool.py", 1, Some(strict)),
            ("other/**/*.lean", "other/OmegaInit.lean", 1, Some(other)),
        ] {
            let text = registered(&map, pattern, "truth", "content", lean);
            check_path(&text, path, count, error);
            assert_eq!(crate::gid::resolved_gid(path), None, "{path}");
        }
        for (kind, plane, verifier) in [
            ("program", "content", lean),
            ("truth", "judge", lean),
            ("truth", "content", r#"["developer"]"#),
        ] {
            let text = registered(&map, glob, kind, plane, verifier);
            check_path(&text, "strict/OmegaInit.lean", 1, Some(strict));
        }
    }

    #[test]
    fn future_coordinates_require_unique_coverage_before_the_semantic_exemption() {
        let map = config_filemap();
        let ring = "D8/S0/Unregistered/Ring.lean";
        let raw = "D8/S0/Unregistered/raw.lean";
        let register = |text: &str, path: &str| {
            registered(text, path, "truth", "content", r#"["lean-build"]"#)
        };
        let zero = "path must match exactly one FILEMAP entry; matches=0";
        let two = "path must match exactly one FILEMAP entry; matches=2";
        check_path(&map, ring, 0, Some(zero));
        let d05 = register(&map, "D05/**");
        check_path(&d05, "D05/S0/Unregistered/Ring.lean", 1, None);
        let wildcard = register(&map, "D8/**");
        check_path(&wildcard, ring, 1, None);
        check_path(&wildcard, raw, 1, Some("unknown top-level artifact"));
        let both = register(&wildcard, raw);
        check_path(&both, raw, 2, Some(two));
        let literal = register(&map, raw);
        check_path(&literal, raw, 1, None);
    }

    #[test]
    fn target_permissions_and_domain_attribution_survive_policy_reload() {
        use crate::source_entry::rules;

        let cases = [
            ("Library/notes/test.md", true, false),
            ("Library/Carrier/test.md", true, false),
            ("Library/Unknown/test.md", false, false),
            ("D5/S0/Carrier/Ring.lean", true, true),
            ("D5/S1/Carrier/Ring.lean", false, false),
            ("D5/S0/Unknown/Ring.lean", false, false),
            ("D5/X_Assumptions/Ring.lean", true, false),
            ("Blueprint/D5/S1/Phase/Ring.md", true, true),
            ("Blueprint/D5/S0/Phase/Ring.md", false, false),
            ("Evidence/D5/S1/Phase/Ring.result.json", true, true),
            ("Evidence/D5/S1/Carrier/Ring.result.json", false, false),
            ("Evidence/D5/S0/Carrier/Ring.result.unknown", false, false),
            ("Evidence/D5/S0/Carrier/Ring.unknown.json", false, false),
            ("Evidence/D5/kernels/Ring.result.json", true, false),
            ("Evidence/D5/kernels/Ring.result.csv", false, false),
            ("Evidence/D5/X_Frontier/Ring.result.md", true, false),
            ("Evidence/D5/X_Frontier/Ring.result.txt", false, false),
        ];
        let outside = "path is outside the FILEMAP Evidence policy or controlled domain vocabulary";
        let mut config = config_snapshot(&config_filemap());
        // Keep both names registered. Only the three stratum-bound targets lose permission.
        let moved = CONFIG_DOMAINS
            .replace("Carrier:\n    stratum: S0", "Carrier:\n    stratum: S2")
            .replace("Phase:\n    stratum: S1", "Phase:\n    stratum: S2");
        for (domains, shifted) in [
            (CONFIG_DOMAINS, false),
            (moved.as_str(), true),
            (CONFIG_DOMAINS, false),
        ] {
            put(&mut config, DOMAINS, domains);
            let policy = load(&config).unwrap();
            for (path, accepted, attributed) in cases {
                let expected = accepted && !(shifted && attributed);
                assert_eq!(policy.lookup(path).1, 1, "{path}");
                assert_eq!(
                    rules::valid_path(path, &policy).unwrap(),
                    expected,
                    "{path}"
                );
                assert_eq!(rules::resolved(path, &policy).unwrap(), expected, "{path}");

                let mut current = Snapshot::default();
                put(&mut current, path, "");
                let rows = rules::path_findings(&current, &policy).unwrap();
                if expected {
                    assert!(rows.is_empty(), "{path}: {rows:?}");
                    continue;
                }
                let [row] = rows.as_slice() else {
                    panic!("{path}: {rows:?}");
                };
                assert_eq!((row.rule, row.severity, row.effect), (15, 2, 1), "{path}");
                assert_eq!(row.title, "Machine field and GID grammar");
                assert_eq!(row.path.0, Some(path.encode_utf16().collect()));
                assert_eq!(
                    row.message.0,
                    Some(outside.encode_utf16().collect()),
                    "{path}"
                );
            }
        }
    }

    #[test]
    fn reg_keeps_the_outer_diagnostic_and_has_no_independent_gid() {
        let map = config_filemap();
        for (path, admitted) in [
            ("Reg/Support/A.lean", true),
            ("Reg/Catalogs/Family/A2.lean", true),
            ("Reg/Support/A_B.lean", false),
            ("Reg/Catalogs/Family/raw.lean", false),
            ("Reg/D5/S0/Carrier/Ring.lean", true),
            ("Reg/D5/S0/Carrier/Ring.name.lean", false),
            ("Reg/D5/S1/Carrier/Ring.lean", false),
            ("Reg/D5/S0/Unknown/Ring.lean", false),
            ("Reg/D5/X_Assumptions/Ring.lean", true),
            ("Reg/D5/X_Assumptions/raw.lean", false),
        ] {
            let error = (!admitted).then_some("noncanonical Reg declaration artifact");
            check_path(&map, path, 1, error);
            assert_eq!(crate::gid::resolved_gid(path), None, "{path}");
        }
    }

    #[test]
    fn reg_special_owner_requires_filemap_coverage_and_recovers() {
        let map = config_filemap();
        let narrow = map.replace("D5/**\"", "D5/S0/**\"");
        let owner = "D5/X_Assumptions/Ring.lean";
        let reg = "Reg/D5/X_Assumptions/Ring.lean";
        let missing = "path must match exactly one FILEMAP entry; matches=0";
        let outer = "noncanonical Reg declaration artifact";
        for (source, covered) in [(&map, true), (&narrow, false), (&map, true)] {
            check_path(
                source,
                owner,
                i32::from(covered),
                (!covered).then_some(missing),
            );
            check_path(source, reg, 1, (!covered).then_some(outer));
        }
    }

    #[test]
    fn semantic_paths_preserve_first_failure_and_recover_after_domain_registration() {
        use super::super::Policy;
        use crate::source_entry::rules;

        let check = |policy: &Policy, path: &str, expected: Option<(i32, &str)>| {
            assert_eq!(policy.lookup(path).1, 1, "{path}");
            assert_eq!(
                rules::valid_path(path, policy).unwrap(),
                expected.is_none(),
                "{path}"
            );
            let mut current = Snapshot::default();
            put(&mut current, path, "");
            let rows = rules::path_findings(&current, policy).unwrap();
            match (expected, rows.as_slice()) {
                (None, []) => (),
                (Some((rule, message)), [row]) => {
                    assert_eq!((row.rule, row.severity, row.effect), (rule, 2, 1), "{path}");
                    assert_eq!(row.path.0, Some(path.encode_utf16().collect()));
                    assert_eq!(
                        row.message.0,
                        Some(message.encode_utf16().collect()),
                        "{path}"
                    );
                }
                _ => panic!("{path}: expected {expected:?}, got {rows:?}"),
            }
        };
        let mut config = config_snapshot(&config_filemap());
        let policy = load(&config).unwrap();
        let outside = Some((
            15,
            "path is outside the FILEMAP Evidence policy or controlled domain vocabulary",
        ));
        let formal = "D5/S0/Unknown/Ring.lean";
        for (path, expected) in [
            ("Blueprint/D05/S0/Unknown/Ring.md", None),
            ("Evidence/D8/S0/Unknown/Ring.result.json", None),
            (formal, outside),
            (
                "Evidence/D5/S0/Unknown/raw.json",
                Some((
                    0,
                    "noncanonical Evidence artifact: Evidence filename needs module.selector.kind",
                )),
            ),
            (
                "Evidence/D5/S0/Unknown/raw.f.json",
                Some((
                    0,
                    "noncanonical Evidence artifact: formal module must be CamelCase",
                )),
            ),
            (
                "Blueprint/D5/S0/Unknown/raw.md",
                Some((
                    0,
                    concat!(
                        "noncanonical Blueprint artifact: formal address must be ",
                        "Sn/Domain[/SubDomain...]/Module or X_Zone/Module"
                    ),
                )),
            ),
            (".github/workflows/ci-2-x.yml", None),
            (
                ".github/workflows/ci-X.yml",
                Some((0, "unknown GitHub control artifact")),
            ),
        ] {
            check(&policy, path, expected);
        }
        check(&policy, ".github/workflows/ci-x.yml", None);

        // Repair the filenames first. The missing domain must now be the only failure.
        let evidence = "Evidence/D5/S0/Unknown/Ring.result.json";
        let blueprint = "Blueprint/D5/S0/Unknown/Ring.md";
        check(&policy, evidence, outside);
        check(&policy, blueprint, outside);
        let domains = CONFIG_DOMAINS.replace(
            "  Weil:",
            "  Unknown:\n    stratum: S0\n    definition: Test domain.\n  Weil:",
        );
        put(&mut config, DOMAINS, &domains);
        let registered = load(&config).unwrap();
        for path in [formal, evidence, blueprint] {
            check(&registered, path, None);
        }
    }
}
