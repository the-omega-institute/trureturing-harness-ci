use super::position;
use toml_edit::{Document, Item, TableLike, Value};

// Only diagnostics visit the repaired document. The parser stops at the
// first duplicate, whereas the installed reader reports all duplicates.
// Keep the first occurrence intact so every repeated key refers to it.
struct Duplicate {
    key: toml_edit::Key,
    marker: String,
    offset: usize,
    extra: usize,
}

impl Duplicate {
    fn in_table<'a>(
        &self,
        table: &'a dyn TableLike,
        prefix: &str,
        inline: bool,
    ) -> Option<(&'a dyn TableLike, String, bool)> {
        if table
            .key(&self.marker)
            .and_then(|k| k.span())
            .is_some_and(|s| s.start == self.offset)
        {
            return Some((table, prefix.to_owned(), inline));
        }
        table.iter().find_map(|(name, item)| {
            let path = format!("{prefix}{name}.");
            match item {
                Item::ArrayOfTables(rows) => rows.iter().enumerate().find_map(|(i, row)| {
                    let (found, suffix, inline) = self.in_table(row, "", false)?;
                    // A separate subtable header sees the already appended
                    // row. Dotted fields belong to the row under construction.
                    let subtable = row.iter().any(|(field, item)| {
                        suffix.starts_with(&format!("{field}."))
                            && item.as_table().is_some_and(|t| !t.is_dotted())
                    });
                    let index = i + usize::from(subtable);
                    let path = if index == 0 {
                        path.clone()
                    } else {
                        format!("{path}[{index}].")
                    };
                    Some((found, path + &suffix, inline))
                }),
                Item::Table(t) => self.in_table(t, &path, false),
                Item::Value(v) => self.in_value(v, path),
                Item::None => None,
            }
        })
    }

    fn in_value<'a>(
        &self,
        value: &'a Value,
        mut path: String,
    ) -> Option<(&'a dyn TableLike, String, bool)> {
        match value {
            Value::InlineTable(t) => self.in_table(t, &path, true),
            Value::Array(items) if value.span()?.contains(&self.offset) => {
                // The installed reader accumulates indices across inline rows.
                for (i, item) in items.iter().enumerate() {
                    path.push_str(&format!("[{i}]."));
                    if item.span()?.contains(&self.offset) {
                        return self.in_value(item, path);
                    }
                }
                None
            }
            _ => None,
        }
    }
}

fn declaration(text: &str, start: usize, end: usize, next: usize, inline: bool) -> Option<String> {
    let tail = text.get(end..next)?;
    if inline {
        let spaces = tail.len() - tail.trim_start_matches([' ', '\t']).len();
        return Some(text.get(start..end + spaces)?.to_string());
    }
    let mut size = 0;
    for (i, line) in tail.split_inclusive('\n').enumerate() {
        let trimmed = line.trim_start();
        if i > 0 && !trimmed.is_empty() && !trimmed.starts_with('#') {
            size += line.len() - trimmed.len();
            break;
        }
        size += line.len();
    }
    Some(
        text.get(start..end + size)?
            .trim_end_matches('\n')
            .replace('\n', "␤"),
    )
}

pub(super) fn render(at: &str, text: &str, mut span: std::ops::Range<usize>) -> Option<String> {
    let mut scratch = text.to_owned();
    let mut duplicates = Vec::new();
    let doc = loop {
        let key = scratch.get(span.clone())?.parse::<toml_edit::Key>().ok()?;
        let mut marker = format!("__duplicate_at_{}", span.start);
        marker.extend(std::iter::repeat_n(
            '_',
            span.len().saturating_sub(marker.len()),
        ));
        while text.contains(&marker) {
            marker.push('_');
        }
        scratch.replace_range(span.clone(), &marker);
        let next = span.start + marker.len();
        duplicates.push(Duplicate {
            key,
            offset: span.start,
            extra: marker.len() - span.len(),
            marker,
        });
        match Document::parse(scratch.as_str()) {
            Ok(doc) => break doc,
            Err(err) if err.message().contains("duplicate key") => {
                span = err.span()?;
                if span.start < next {
                    return None;
                }
            }
            Err(_) => return None,
        }
    };
    let original = |pos: usize| {
        pos - duplicates
            .iter()
            .take_while(|d| d.offset < pos)
            .map(|d| d.extra)
            .sum::<usize>()
    };
    let mut out = String::new();
    for d in &duplicates {
        let (table, prefix, inline) = d.in_table(doc.as_table(), "", false)?;
        let key = d.key.get();
        let prior = original(table.key(key)?.span()?.start);
        let item = table.get(key)?;
        let offset = original(d.offset);
        let line = |pos| {
            if inline {
                let before = &text[..pos];
                // Commas and braces can also occur in quoted key segments.
                let start = before
                    .rmatch_indices([',', '{'])
                    .find_map(|(p, _)| {
                        let prefix = before[p + 1..].trim();
                        (prefix.is_empty()
                            || prefix
                                .strip_suffix('.')
                                .is_some_and(|key| toml_edit::Key::parse(key.trim_end()).is_ok()))
                        .then_some(p + 1)
                    })
                    .unwrap_or(pos);
                start + before[start..].len() - before[start..].trim_start().len()
            } else {
                text[..pos].rfind('\n').map_or(0, |p| p + 1)
            }
        };
        let indent = |pos| {
            let s = &text[line(pos)..pos];
            line(pos) + s.len() - s.trim_start().len()
        };
        let (row, col) = position(text, indent(offset));
        let (first_row, first_col) = position(text, indent(prior));
        let previous = if let (Some(dotted), Some(header)) = (
            item.as_table().filter(|t| t.is_dotted()),
            table.get(&d.marker)?.as_table(),
        ) {
            let end = text[prior..offset].match_indices('=').find_map(|(p, _)| {
                let end = prior + p;
                toml_edit::Key::parse(text[prior..end].trim_end())
                    .ok()
                    .map(|_| end)
            })?;
            let name = text[prior..end].trim_end();
            out.push_str(&format!(
                "{at}({row},{col}) : error : The key `{prefix}{key}` is already defined at ({first_row},{first_col}) with `{name}` and cannot be redefined\n"
            ));
            for (field, _) in header.iter() {
                if let Some(value) = dotted.get(field) {
                    let start = original(dotted.key(field)?.span()?.start);
                    let next = original(header.key(field)?.span()?.start);
                    let (r, c) = position(text, indent(next));
                    let (fr, fc) = position(text, indent(start));
                    let declaration =
                        declaration(text, line(start), original(value.span()?.end), next, false)?;
                    out.push_str(&format!(
                        "{at}({r},{c}) : error : The key `{prefix}{key}.{field}` is already defined at ({fr},{fc}) with `{declaration}` and cannot be redefined\n"
                    ));
                }
            }
            continue;
        } else {
            declaration(
                text,
                line(prior),
                original(item.span()?.end),
                offset,
                inline,
            )?
        };
        out.push_str(&format!(
            "{at}({row},{col}) : error : The key `{prefix}{key}` is already defined at ({first_row},{first_col}) with `{previous}` and cannot be redefined\n"
        ));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inline_paths_and_explicit_headers_retain_the_original_positions() {
        let check = |text: &str| {
            let error = Document::parse(text).unwrap_err();
            super::super::syntax("map", text, error)
        };
        let dotted = check("files=[{symlink . target='a', symlink.target='b'}]\n");
        assert_eq!(
            dotted,
            "map(1,31) : error : The key `files.[0].symlink.target` is already defined at (1,9) with `symlink . target='a'` and cannot be redefined\n"
        );
        let nested =
            check("[[files]]\npattern='a'\n[[files]]\n[files.symlink]\ntarget='b'\ntarget='c'\n");
        assert!(nested.contains("The key `files.[2].symlink.target`"));
        for name in ["sy,m", "sy{m"] {
            let input = format!("files=[{{\"{name}\".target='a',\"{name}\".target='b'}}]\n");
            assert_eq!(
                check(&input),
                format!(
                    "map(1,27) : error : The key `files.[0].{name}.target` is already defined at (1,9) with `\"{name}\".target='a'` and cannot be redefined\n"
                )
            );
        }
        assert!(check("'foo=x'.a=1\n['foo=x']\na=2\n").contains("with `'foo=x'.a`"));
        let collision = check("foo.a=1\n[foo]\na=2\n");
        assert_eq!(
            collision,
            concat!(
                "map(2,1) : error : The key `foo` is already defined at (1,1) with `foo.a` and cannot be redefined\n",
                "map(3,1) : error : The key `foo.a` is already defined at (1,1) with `foo.a=1` and cannot be redefined\n",
            )
        );
    }
}
