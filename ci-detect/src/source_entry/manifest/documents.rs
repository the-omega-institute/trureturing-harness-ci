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

// Recover spans for diagnostics only. A duplicate cannot be represented in
// Document, so rename the second key in a scratch copy. Nothing from that
// copy is returned to policy evaluation.
fn duplicate(at: &str, text: &str, span: std::ops::Range<usize>) -> Option<String> {
    let key = text.get(span.clone())?.parse::<toml_edit::Key>().ok()?;
    let marker = format!("__duplicate_at_{}", span.start);
    let mut scratch = text.to_owned();
    scratch.replace_range(span.clone(), &marker);
    let doc = Document::parse(scratch.as_str()).ok()?;
    let mut table: &dyn TableLike = doc.as_table();
    let mut path = String::new();
    let mut inline = false;
    // Table spans can describe just the header. Find the renamed key
    // itself for those rows, and use value spans for inline arrays.
    let has_key = |t: &dyn TableLike| {
        t.key(&marker).and_then(|k| k.span()).map(|s| s.start) == Some(span.start)
    };
    while !has_key(table) {
        let (name, item) = table.iter().find(|(_, item)| {
            item.span().is_some_and(|r| r.contains(&span.start))
                || item.as_table_like().is_some_and(has_key)
                || item
                    .as_array_of_tables()
                    .is_some_and(|rows| rows.iter().any(|t| has_key(t)))
        })?;
        path.push_str(name);
        path.push('.');
        if let Some(tables) = item.as_array_of_tables() {
            let (index, row) = tables.iter().enumerate().find(|(_, t)| has_key(*t))?;
            if index != 0 {
                path.push_str(&format!("[{index}]."));
            }
            table = row;
        } else if let Some(values) = item.as_array() {
            // The original renderer accumulates indices while visiting
            // successive inline rows in an array.
            let (index, value) = values
                .iter()
                .enumerate()
                .find(|(_, v)| v.span().is_some_and(|r| r.contains(&span.start)))?;
            for i in 0..=index {
                path.push_str(&format!("[{i}]."));
            }
            table = value.as_inline_table()?;
            inline = true;
        } else {
            inline = item.is_inline_table();
            table = item.as_table_like()?;
        }
    }
    let key = key.get();
    let prior = table.key(key)?.span()?.start;
    let end = table.get(key)?.span()?.end;
    let (row, col) = position(text, span.start);
    let (first_row, first_col) = position(text, prior);
    let previous = if inline {
        let suffix = text.get(end..span.start)?;
        let spaces = suffix.len() - suffix.trim_start_matches([' ', '\t']).len();
        &text[prior..end + spaces]
    } else {
        let start = text[..prior].rfind('\n').map_or(0, |p| p + 1);
        let tail = text.get(end..span.start)?;
        let mut size = 0;
        for (i, line) in tail.split_inclusive('\n').enumerate() {
            let trimmed = line.trim_start();
            if i > 0 && !trimmed.is_empty() && !trimmed.starts_with('#') {
                size += line.len() - trimmed.len();
                break;
            }
            size += line.len();
        }
        text[start..end + size].trim_end_matches('\n')
    };
    let previous = previous.replace('\n', "␤");
    Some(format!(
        "{at}({row},{col}) : error : The key `{path}{key}` is already defined at ({first_row},{first_col}) with `{previous}` and cannot be redefined\n"
    ))
}

// Distinguish a missing value from a missing delimiter using the same
// grammar, including comments, trailing commas and nested arrays.
fn array_eof(at: &str, text: &str) -> Option<String> {
    let mut closed = format!("{text}\n");
    let mut previous = None;
    loop {
        closed.push(']');
        match Document::parse(closed.as_str()) {
            Ok(_) => break,
            Err(e) if e.message().contains("unclosed array") => {
                let pos = e.span()?.start;
                if pos < text.len() || previous.is_some_and(|p| pos <= p) {
                    return None;
                }
                previous = Some(pos);
            }
            Err(_) => return None,
        }
    }
    let depth = closed.len() - text.len() - 1;
    closed.insert(text.len() + 1, '0');
    let (row, col) = position(text, text.len());
    let mut out = String::new();
    let mut location = (row, col);
    if Document::parse(closed.as_str()).is_ok() {
        out.push_str(&format!(
            "{at}({row},{col}) : error : Unexpected token `<eof>` for a value\n"
        ));
        location = (1, 1);
    }
    let (row, col) = location;
    out.push_str(&format!("{at}({row},{col}) : error : Unexpected token `<eof>` (token: `Eof`). Expecting a closing `]` for an array\n").repeat(depth));
    Some(out)
}

fn syntax(at: &str, text: &str, error: toml_edit::TomlError) -> String {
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
    if error.message().contains("duplicate key")
        && let Some(s) = error.span().and_then(|s| duplicate(at, text, s))
    {
        return s;
    }
    if error.message().contains("unclosed array")
        && let Some(s) = array_eof(at, text)
    {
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
    Document::parse(text)
        .map_err(|e| parse_error(at, &format!("invalid TOML: {}", syntax(at, text, e))))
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
    let version = root
        .get("schema_version")
        .and_then(Item::as_integer)
        .filter(|v| (2..=6).contains(v))
        .ok_or_else(|| parse_error(&at, "root schema_version must be 2, 3, 4, 5 or 6"))?;
    let mut docs = vec![];
    let mut paths = vec![];
    if let Some(include) = root.get("include") {
        let bad = || {
            parse_error(
                &at,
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
                &at,
                "include names must be unique and ordinally sorted",
            ));
        }
    }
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
                indexed: true,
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
}
