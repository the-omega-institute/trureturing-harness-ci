use super::git::PIN;
use toml_edit::{Document, TableLike, Value};

// Match the root key's source spelling, but compare the decoded pattern value.
fn surrounding_text(text: &str) -> Option<(&str, &str)> {
    let document = Document::parse(text).ok()?;
    let root: &dyn TableLike = document.as_table();
    let key = root.key("files")?.span()?;
    if text.get(key)?.trim() != "files" {
        return None;
    }
    let rows = root.get("files")?.as_array()?;
    let mut matched = None;
    for (index, row) in rows.iter().enumerate() {
        let pattern = row
            .as_inline_table()
            .and_then(|table| table.get("pattern"))
            .and_then(Value::as_str);
        if pattern != Some(PIN) {
            continue;
        }
        if matched.is_some() {
            return None;
        }
        matched = Some((index, row));
    }
    let (index, row) = matched?;

    // Tomlyn's array item includes its comma. toml_edit spans just the value.
    let span = row.span()?;
    let prefix = text.get(..span.start)?.trim_end_matches([' ', '\t']);
    if !prefix.is_empty() && !prefix.ends_with('\n') {
        return None;
    }
    let mut tail = text.get(span.end..)?.trim_start_matches([' ', '\t']);
    if index + 1 < rows.len() || rows.trailing_comma() {
        tail = tail.strip_prefix(',')?.trim_start_matches([' ', '\t']);
    }
    Some((prefix, tail.strip_prefix('\n')?))
}

pub(super) fn removed(before: &[u8], after: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(before) else {
        return false;
    };
    let Some((prefix, suffix)) = surrounding_text(text) else {
        return false;
    };
    // Both slices end on UTF-8 boundaries. Exact equality also excludes invalid UTF-8.
    after.strip_prefix(prefix.as_bytes()) == Some(suffix.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::{Document, TableLike, removed};

    const PIN_ROW: &str = "  { pattern = 'Meta/tools-release.json' },\n";
    const OTHER: &str = "  { pattern = 'Reg.lean' },\n";

    #[test]
    fn only_the_registration_can_disappear() {
        let header = "# 雪🚀\nschema_version = 6\ninclude = ['FILEMAP.docs.toml']\nfiles = [\n";
        let before = format!("{header}{PIN_ROW}{OTHER}]\n");
        let after = format!("{header}{OTHER}]\n");
        assert!(removed(before.as_bytes(), after.as_bytes()));
        for changed in [
            before.clone(),
            format!("{header}{PIN_ROW}]\n"),
            format!("{header}]\n"),
            after.replace("Reg.lean", "reg.lean"),
            after.replace("  {", "\t{"),
            after.replace("docs", "other"),
            after.trim_end().to_owned(),
            format!("# extra\n{after}"),
        ] {
            assert!(!removed(before.as_bytes(), changed.as_bytes()));
        }
    }

    #[test]
    fn final_member_with_or_without_comma_preserves_surrounding_bytes() {
        let prefix = "files = [\r\n# keep this comment\n";
        let suffix = "# and this one\n]";
        for end in [",\n", " \t,\t \n", "\t\n"] {
            let row = r#"{ kind = "data", "pattern" = "Meta/tools-release\u002Ejson" }"#;
            let before = format!("{prefix}\t{row}{end}{suffix}");
            let after = format!("{prefix}{suffix}");
            assert!(removed(before.as_bytes(), after.as_bytes()));
        }
    }

    #[test]
    fn comments_shared_lines_and_crlf_are_not_part_of_the_deletion() {
        for line in [
            "{ pattern = 'Meta/tools-release.json' }, # note\n",
            "{ pattern = 'Meta/tools-release.json' } # note\n",
            "{ pattern = 'Meta/tools-release.json' },\r\n",
            "# { pattern = 'Meta/tools-release.json' },\n",
            "{ pattern = 'a' }, { pattern = 'Meta/tools-release.json' },\n",
        ] {
            let before = format!("files = [\n{line}]\n");
            assert!(!removed(before.as_bytes(), b"files = [\n]\n"));
        }
        let inline = b"files = [{ pattern = 'Meta/tools-release.json' }]\n";
        assert!(!removed(inline, b"files = []\n"));
    }

    #[test]
    fn root_key_spelling_and_location() {
        for (key, spelling) in [
            ("files", Some("files")),
            ("'files'", Some("'files'")),
            ("\"files\"", Some("\"files\"")),
            ("nested.files", None),
            ("other", None),
        ] {
            let before = format!("{key} = [\n{PIN_ROW}]\n");
            let after = format!("{key} = [\n]\n");
            let doc = Document::parse(before.as_str()).unwrap();
            let root: &dyn TableLike = doc.as_table();
            let raw = root.key("files").and_then(|k| before.get(k.span()?));
            assert_eq!(raw, spelling, "key span for {key}");
            assert_eq!(
                removed(before.as_bytes(), after.as_bytes()),
                key == "files",
                "root key {key}"
            );
        }
    }

    #[test]
    fn only_one_actual_member_of_the_root_array_matches() {
        let before = format!("files = [\n{PIN_ROW}{PIN_ROW}]\n");
        let after = format!("files = [\n{PIN_ROW}]\n");
        assert!(!removed(before.as_bytes(), after.as_bytes()), "two matches");
        for row in [
            "{ pattern = 'meta/tools-release.json' }",
            "{ nested = { pattern = 'Meta/tools-release.json' } }",
            "{ pattern = 'Meta/tools-release.json', pattern = 'other' }",
            "{ pattern = 'Meta/tools-release.json' ",
        ] {
            let before = format!("files = [\n{row}\n]\n");
            assert!(!removed(before.as_bytes(), b"files = [\n]\n"), "{row}");
        }
        assert!(!removed(
            b"files = [\n{pattern='Meta/tools-release.json', note='\xff'}\n]\n",
            b"files = [\n]\n"
        ));
        assert!(!removed(after.as_bytes(), b"files = [\n]\xff"));
    }
}
