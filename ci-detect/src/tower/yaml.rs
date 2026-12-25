// Grammar and diagnostic order follow Trureturing.Truth.YamlSubsetParser.
use indexmap::IndexMap;

// The ledger consumes the original mapping order, including list continuations.
#[derive(serde::Serialize)]
#[serde(untagged)]
pub(crate) enum Value {
    Map(IndexMap<String, Value>),
    List(Vec<Value>),
    Text(String),
    Integer(i32),
    Null,
}

#[derive(Clone, Copy)]
struct Line<'a> {
    indent: usize,
    text: &'a str,
    number: usize,
}

pub(crate) fn parse(text: &str) -> Result<Value, String> {
    parse_with(text, false)
}

pub(crate) fn parse_ledger(text: &str) -> Result<Value, String> {
    parse_with(text, true)
}

fn parse_with(text: &str, ledger: bool) -> Result<Value, String> {
    let lines: Vec<_> = text
        .split('\n')
        .enumerate()
        .filter_map(|(i, raw)| {
            let text = raw.trim();
            if text.is_empty() || text.starts_with('#') {
                return None;
            }
            Some(Line {
                indent: raw.len() - raw.trim_start_matches(' ').len(),
                text,
                number: i + 1,
            })
        })
        .collect();
    let Some(first) = lines.first() else {
        return Err("document is empty".into());
    };
    let mut parser = Parser {
        lines: &lines,
        next: 0,
        ledger,
    };
    let root = parser.node(first.indent)?;
    if parser.next != lines.len() || !matches!(root, Value::Map(_)) {
        return Err("top-level YAML value must be a mapping".into());
    }
    Ok(root)
}

struct Parser<'a> {
    lines: &'a [Line<'a>],
    next: usize,
    ledger: bool,
}

impl Parser<'_> {
    fn node(&mut self, indent: usize) -> Result<Value, String> {
        if self.lines[self.next].text.starts_with("- ") {
            self.list(indent).map(Value::List)
        } else {
            self.mapping(indent).map(Value::Map)
        }
    }

    fn mapping(&mut self, indent: usize) -> Result<IndexMap<String, Value>, String> {
        let mut map = IndexMap::new();
        while let Some(&line) = self.lines.get(self.next) {
            if line.indent != indent || line.text.starts_with("- ") {
                break;
            }
            let (key, raw) = pair(line.text, line.number)?;
            if map.contains_key(key) {
                return Err(format!("duplicate key '{key}' on line {}", line.number));
            }
            self.next += 1;
            map.insert(key.to_owned(), self.value(raw, indent)?);
        }
        Ok(map)
    }

    fn list(&mut self, indent: usize) -> Result<Vec<Value>, String> {
        let mut values = Vec::new();
        while let Some(&line) = self.lines.get(self.next) {
            if line.indent != indent {
                break;
            }
            let Some(item) = line.text.strip_prefix("- ") else {
                break;
            };
            self.next += 1;
            let item = item.trim();
            if !item.contains(':') {
                values.push(scalar(item, self.ledger));
                continue;
            }
            let (key, raw) = pair(item, line.number)?;
            let mut map = IndexMap::from([(key.to_owned(), self.value(raw, indent)?)]);
            if let Some(child) = self
                .lines
                .get(self.next)
                .filter(|child| child.indent > indent)
            {
                // Parse the entire continuation before inspecting overlap with its first key.
                for (other, value) in self.mapping(child.indent)? {
                    if map.insert(other.clone(), value).is_some() {
                        return Err(format!("duplicate list mapping key '{other}'"));
                    }
                }
            }
            values.push(Value::Map(map));
        }
        Ok(values)
    }

    fn value(&mut self, raw: &str, indent: usize) -> Result<Value, String> {
        if raw.is_empty() {
            return match self.lines.get(self.next) {
                Some(child) if child.indent > indent => self.node(child.indent),
                _ => Ok(Value::Null),
            };
        }
        if matches!(raw, "|" | "|-" | "|+" | ">" | ">-" | ">+") {
            let mut content = Vec::new();
            if let Some(child) = self
                .lines
                .get(self.next)
                .filter(|line| line.indent > indent)
            {
                let first_indent = child.indent;
                while let Some(line) = self
                    .lines
                    .get(self.next)
                    .filter(|line| line.indent >= first_indent)
                {
                    content.push(line.text);
                    self.next += 1;
                }
            }
            return Ok(Value::Text(content.join("\n")));
        }
        Ok(scalar(raw, self.ledger))
    }
}

fn pair(text: &str, number: usize) -> Result<(&str, &str), String> {
    let (key, raw) = text
        .split_once(':')
        .ok_or_else(|| format!("expected key:value on line {number}"))?;
    let key = key.trim();
    let mut chars = key.bytes();
    if !chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'-'))
    {
        return Err(format!("invalid key on line {number}"));
    }
    Ok((key, raw.trim()))
}

fn scalar(raw: &str, ledger: bool) -> Value {
    match raw {
        "[]" => Value::List(Vec::new()),
        "null" | "~" => Value::Null,
        _ if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') => {
            let decoded = serde_json::from_str::<String>(raw)
                .unwrap_or_else(|_| raw[1..raw.len() - 1].to_owned());
            Value::Text(decoded)
        }
        _ if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') => {
            Value::Text(raw[1..raw.len() - 1].to_owned())
        }
        _ => {
            let mut number = raw.trim_end_matches('\0');
            // For the ledger's JsonElement conversion, invariant Int32.TryParse
            // accepts numeric whitespace immediately before the trailing NULs.
            if ledger {
                number = number.trim_end_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
            }
            match number.parse::<i32>() {
                Ok(n) if n >= 0 => Value::Integer(n),
                _ => Value::Text(raw.to_owned()),
            }
        }
    }
}
