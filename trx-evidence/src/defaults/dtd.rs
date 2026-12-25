//! Parse just the internal subset. Keep offsets into the original input for
//! errors, and never load a system or public identifier.
use super::{BTreeMap, Cow, INVALID, MAX_ADDED, SPACE, escape, normalize};
use crate::Result;
use std::ops::Range;

pub(super) struct Rule<'a> {
    pub name: &'a str,
    pub offset: usize,
    pub tokenized: bool,
    pub default: Option<String>,
}

#[derive(Default)]
pub(super) struct Subset<'a> {
    pub rules: BTreeMap<&'a str, Vec<Rule<'a>>>,
    pub edits: Vec<(Range<usize>, String)>,
    pub default_namespace: bool,
    entities: BTreeMap<&'a str, (usize, &'a str)>,
    seen: std::collections::BTreeSet<(&'a str, &'a str)>,
}

pub(super) fn at(text: &str, offset: usize, message: impl std::fmt::Display) -> String {
    let prefix = text[..offset].replace("\r\n", "\n").replace('\r', "\n");
    let line = prefix.bytes().filter(|b| *b == b'\n').count() + 1;
    let col = prefix
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .encode_utf16()
        .count()
        + 1;
    format!("{message} Line {line}, position {col}.")
}

fn name_start(c: char) -> bool {
    c.is_ascii_alphabetic()
        || c == '_'
        || matches!(c as u32,
        0xc0..=0xd6|0xd8..=0xf6|0xf8..=0x2ff|0x370..=0x37d|0x37f..=0x1fff|
        0x200c..=0x200d|0x2070..=0x218f|0x2c00..=0x2fef|0x3001..=0xd7ff|
        0xf900..=0xfdcf|0xfdf0..=0xfffd|0x10000..=0xeffff)
}

fn name_char(c: char) -> bool {
    name_start(c)
        || c.is_ascii_digit()
        || matches!(c, '-'|'.'|':'|'\u{b7}'|'\u{300}'..='\u{36f}'|'\u{203f}'..='\u{2040}')
}

struct Cursor<'a> {
    text: &'a str,
    rest: &'a str,
}

impl<'a> Cursor<'a> {
    fn pos(&self) -> usize {
        self.text.len() - self.rest.len()
    }
    fn error(&self, msg: impl std::fmt::Display) -> String {
        at(self.text, self.pos(), msg)
    }
    fn take(&mut self, prefix: &str) -> bool {
        if let Some(rest) = self.rest.strip_prefix(prefix) {
            self.rest = rest;
            true
        } else {
            false
        }
    }
    fn whitespace(&mut self) -> bool {
        let len = self.rest.len();
        self.rest = self.rest.trim_start_matches(SPACE);
        self.rest.len() != len
    }
    fn space(&mut self) -> Result<()> {
        if !self.whitespace() {
            return Err(self.error("Whitespace is required."));
        }
        Ok(())
    }
    fn expect(&mut self, token: &str) -> Result<()> {
        if self.take(token) {
            return Ok(());
        }
        let first = self.rest.chars().next().ok_or(INVALID)?;
        let end = if name_char(first) {
            self.rest.find(|c| !name_char(c)).unwrap_or(self.rest.len())
        } else {
            first.len_utf8()
        };
        Err(self.error(format!(
            "'{}' is an unexpected token. The expected token is '{token}'.",
            &self.rest[..end]
        )))
    }
    fn name(&mut self, nmtoken: bool) -> Result<&'a str> {
        let first = self.rest.chars().next().ok_or(INVALID)?;
        if !(name_start(first) || nmtoken && name_char(first)) {
            return Err(self.error(format!(
                "Name cannot begin with the '{first}' character, hexadecimal value 0x{:02X}.",
                first as u32
            )));
        }
        let end = self.rest.find(|c| !name_char(c)).unwrap_or(self.rest.len());
        let (name, rest) = self.rest.split_at(end);
        if !nmtoken
            && let Some((_, local)) = name.split_once(':')
            && (!local.starts_with(name_start) || local.contains(':'))
        {
            return Err(INVALID.into());
        }
        self.rest = rest;
        Ok(name)
    }
    fn quoted(&mut self) -> Result<&'a str> {
        let quote = self
            .rest
            .chars()
            .next()
            .filter(|c| matches!(c, '\'' | '"'))
            .ok_or(INVALID)?;
        let (value, rest) = self.rest[1..].split_once(quote).ok_or(INVALID)?;
        self.rest = rest;
        Ok(value)
    }
    fn external(&mut self, notation: bool) -> Result<()> {
        let public = self.take("PUBLIC");
        if !public && !self.take("SYSTEM") {
            return Err(self.error("Expecting a system identifier or a public identifier."));
        }
        self.space()?;
        self.quoted()?;
        if public {
            let spaced = self.whitespace();
            if !(notation && self.rest.starts_with('>')) {
                if !spaced {
                    return Err(INVALID.into());
                }
                self.quoted()?;
            }
        }
        Ok(())
    }
    fn misc(&mut self, subset: bool) -> Result<()> {
        loop {
            self.whitespace();
            if self.take("<!--") {
                let (contents, rest) = self.rest.split_once("-->").ok_or(INVALID)?;
                if subset
                    && let Some(i) = contents
                        .find("--")
                        .or_else(|| contents.strip_suffix('-').map(str::len))
                {
                    return Err(at(
                        self.text,
                        self.pos() + i,
                        "An XML comment cannot contain '--', and '-' cannot be the last character.",
                    ));
                }
                self.rest = rest;
            } else if self.take("<?") {
                if subset {
                    let pos = self.pos();
                    let target = self.name(false)?;
                    if target.eq_ignore_ascii_case("xml") {
                        return Err(at(
                            self.text,
                            pos,
                            format!("'{target}' is an invalid name for processing instructions."),
                        ));
                    }
                    if !self.rest.starts_with("?>") {
                        self.space()?;
                    }
                }
                self.rest = self.rest.split_once("?>").ok_or(INVALID)?.1;
            } else {
                return Ok(());
            }
        }
    }

    // XML children groups allow either sequences or choices at each level.
    fn group(&mut self, depth: usize) -> Result<()> {
        if depth > 64 {
            return Err(INVALID.into());
        }
        self.whitespace();
        if depth == 0 && self.take("#PCDATA") {
            self.whitespace();
            let mut mixed = false;
            while self.take("|") {
                mixed = true;
                self.whitespace();
                self.name(false)?;
                self.whitespace();
            }
            self.expect(")")?;
            if !self.take("*") && mixed {
                return Err(self.error("Invalid content model."));
            }
            return Ok(());
        }
        let mut delimiter = None;
        loop {
            self.whitespace();
            if self.take("(") {
                self.group(depth + 1)?;
            } else {
                self.name(false)?;
            }
            self.quantifier();
            self.whitespace();
            if self.take(")") {
                return Ok(());
            }
            let sep = if self.take(",") {
                ','
            } else if self.take("|") {
                '|'
            } else {
                return Err(self.error("Invalid content model."));
            };
            if delimiter.replace(sep).is_some_and(|prev| prev != sep) {
                return Err(self.error("Invalid content model."));
            }
        }
    }
    fn quantifier(&mut self) {
        if self.rest.starts_with(['?', '*', '+']) {
            self.rest = &self.rest[1..];
        }
    }
    fn element(&mut self) -> Result<()> {
        self.space()?;
        self.name(false)?;
        self.space()?;
        if self.take("(") {
            let mixed = self.rest.trim_start_matches(SPACE).starts_with("#PCDATA");
            self.group(0)?;
            if !mixed {
                self.quantifier();
            }
        } else if !self.take("EMPTY") && !self.take("ANY") {
            return Err(self.error("Invalid content model."));
        }
        Ok(())
    }
    fn attribute_type(&mut self) -> Result<bool> {
        let notation = self.take("NOTATION");
        if notation {
            self.space()?;
        }
        if self.take("(") {
            loop {
                self.whitespace();
                self.name(!notation)?;
                self.whitespace();
                if !self.take("|") {
                    break;
                }
            }
            self.expect(")")?;
            return Ok(true);
        }
        if notation {
            return Err(INVALID.into());
        }
        let pos = self.pos();
        match self.name(false)? {
            "CDATA" => Ok(false),
            "ID" | "IDREF" | "IDREFS" | "ENTITY" | "ENTITIES" | "NMTOKEN" | "NMTOKENS" => Ok(true),
            _ => Err(at(self.text, pos, "'' is an invalid attribute type.")),
        }
    }
}

// Numeric references are consumed when an entity is declared. Named
// references survive until its replacement is parsed in the usage context.
fn numeric(text: &str, pos: usize, body: &str) -> Result<char> {
    let (digits, radix, start) = match body.strip_prefix('x') {
        Some(d) => (d, 16, pos + 1),
        None => (body, 10, pos),
    };
    let invalid = || at(text, start, "Invalid character reference.");
    if digits.starts_with('+') {
        return Err(invalid());
    }
    let code = u32::from_str_radix(digits, radix).map_err(|_| invalid())?;
    match char::from_u32(code) {
        Some(c) if valid(c) => Ok(c),
        _ => {
            let shown = if code == 0 {
                '.'
            } else {
                char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
            };
            Err(at(
                text,
                start,
                format!("'{shown}', hexadecimal value 0x{code:02X}, is an invalid character."),
            ))
        }
    }
}

fn valid(c: char) -> bool {
    (c >= ' ' || SPACE.contains(&c)) && !matches!(c, '\u{fffe}' | '\u{ffff}')
}

fn reference<'a>(text: &'a str, pos: usize, tail: &'a str) -> Result<(&'a str, &'a str)> {
    let n = tail
        .find(|c| !name_char(c) && c != '#')
        .unwrap_or(tail.len());
    let (name, rest) = tail.split_at(n);
    if !rest.starts_with(';') {
        let offset = pos + n;
        let unexpected = text[offset..].chars().next().ok_or(INVALID)?;
        return Err(at(
            text,
            offset,
            format!("'{unexpected}' is an unexpected token. The expected token is ';'."),
        ));
    }
    if !name.starts_with('#') && (!name.starts_with(name_start) || name.contains([':', '#'])) {
        return Err(INVALID.into());
    }
    Ok((name, &rest[1..]))
}

fn replacement<'a>(text: &'a str, offset: usize, raw: &'a str) -> Result<Cow<'a, str>> {
    if !raw.chars().all(valid) || raw.contains('%') {
        return Err(INVALID.into());
    }
    let mut rest = raw;
    let mut out = String::new();
    let mut copied = 0;
    while let Some((_, tail)) = rest.split_once('&') {
        let start = raw.len() - tail.len();
        let (name, next) = reference(text, offset + start, tail)?;
        if let Some(number) = name.strip_prefix('#') {
            let ch = numeric(text, offset + start + 1, number)?;
            out.push_str(&raw[copied..start - 1]);
            out.push(ch);
            copied = raw.len() - next.len();
        }
        rest = next;
    }
    if copied == 0 {
        return Ok(Cow::Borrowed(raw));
    }
    out.push_str(&raw[copied..]);
    Ok(Cow::Owned(out))
}

impl<'a> Subset<'a> {
    // Only expand entity references in a default, and charge even empty
    // replacements so cycles and large fan-outs cannot exhaust the stack.
    fn attribute(
        &self,
        text: &'a str,
        (origin, raw): (usize, &'a str),
        out: &mut String,
        fuel: &mut usize,
        depth: u8,
    ) -> Result<()> {
        if depth > 10 || raw.contains('<') || !raw.chars().all(valid) {
            return Err(INVALID.into());
        }
        *fuel = fuel.checked_sub(raw.len() + 1).ok_or(INVALID)?;
        let mut rest = raw;
        while let Some((chunk, tail)) = rest.split_once('&') {
            push_literal(out, chunk);
            let pos = origin + raw.len() - tail.len();
            let (name, next) = reference(text, pos, tail)?;
            match name {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                _ if name.starts_with('#') => out.push(numeric(text, pos + 1, &name[1..])?),
                _ => self.attribute(
                    text,
                    *self.entities.get(name).ok_or(INVALID)?,
                    out,
                    fuel,
                    depth + 1,
                )?,
            }
            rest = next;
        }
        push_literal(out, rest);
        Ok(())
    }
}

fn push_literal(out: &mut String, input: &str) {
    let mut prev_cr = false;
    for c in input.chars() {
        if c != '\n' || !prev_cr {
            out.push(if SPACE.contains(&c) { ' ' } else { c });
        }
        prev_cr = c == '\r';
    }
}

impl<'a> Cursor<'a> {
    fn attlist(
        &mut self,
        subset: &mut Subset<'a>,
        fuel: &mut usize,
        preparing: bool,
    ) -> Result<()> {
        self.space()?;
        let element = self.name(false)?;
        loop {
            let spaced = self.whitespace();
            if self.rest.starts_with('>') {
                return Ok(());
            }
            if !spaced {
                return Err(INVALID.into());
            }
            let offset = self.pos();
            let name = self.name(false)?;
            self.space()?;
            let tokenized = self.attribute_type()?;
            self.space()?;
            let default = if self.take("#REQUIRED") || self.take("#IMPLIED") {
                None
            } else {
                if self.take("#FIXED") {
                    self.space()?;
                }
                let start = self.pos() + 1;
                let raw = self.quoted()?;
                let mut value = String::new();
                if preparing {
                    // Validate even ignored or duplicate declarations, without
                    // resolving parameter-supplied entities before substitution.
                    if raw.contains('<') || !raw.chars().all(valid) {
                        return Err(INVALID.into());
                    }
                    let mut rest = raw;
                    while let Some((_, tail)) = rest.split_once('&') {
                        let pos = start + raw.len() - tail.len();
                        let (key, next) = reference(self.text, pos, tail)?;
                        if let Some(digits) = key.strip_prefix('#') {
                            numeric(self.text, pos + 1, digits)?;
                        }
                        rest = next;
                    }
                    if raw.contains('>') {
                        subset
                            .edits
                            .push((start..start + raw.len(), raw.replace('>', "&gt;")));
                    }
                } else {
                    subset.attribute(self.text, (start, raw), &mut value, fuel, 0)?;
                    if tokenized {
                        value = normalize(&value);
                    }
                }
                Some(escape(&value))
            };
            if name.starts_with("xmlns:") && default.is_some() {
                return Err(INVALID.into());
            }
            if name == "xmlns" && default.is_some() {
                subset.default_namespace = true;
            }
            if !preparing {
                // The first declaration binds, including #IMPLIED/#REQUIRED.
                let rules = subset.rules.entry(element).or_default();
                if subset.seen.insert((element, name)) {
                    rules.push(Rule {
                        name,
                        offset,
                        tokenized,
                        default,
                    });
                }
            }
        }
    }
}

// Parameter references are accepted only between declarations, and must
// contain a complete internal subset fragment. Never splice partial markup.
pub(super) fn parse(text: &str, preparing: bool) -> Result<Subset<'_>> {
    let mut subset = Subset::default();
    let mut c = Cursor {
        text,
        rest: text.strip_prefix('\u{feff}').unwrap_or(text),
    };
    c.misc(false)?;
    if !c.take("<!DOCTYPE") {
        return Ok(subset);
    }
    c.space()?;
    c.name(false)?;
    if c.whitespace() && c.rest.starts_with(['P', 'S']) {
        c.external(false)?;
        c.whitespace();
    }
    let mut params = BTreeMap::new();
    let mut fuel = MAX_ADDED;
    if c.take("[") {
        loop {
            c.misc(true)?;
            let begin = c.pos();
            if c.take("]") {
                break;
            }
            if c.take("<!ELEMENT") {
                c.element()?;
            } else if c.take("<!NOTATION") {
                c.space()?;
                c.name(false)?;
                c.space()?;
                c.external(true)?;
            } else if c.take("<!ATTLIST") {
                c.attlist(&mut subset, &mut fuel, preparing)?;
            } else if c.take("<!ENTITY") {
                c.space()?;
                let parameter = c.take("%");
                if parameter {
                    c.space()?;
                }
                let name = c.name(false)?;
                if name.contains(':') {
                    return Err(INVALID.into());
                }
                c.space()?;
                if c.rest.starts_with(['\'', '"']) {
                    let start = c.pos();
                    let raw = c.quoted()?;
                    if preparing {
                        let value = replacement(text, start + 1, raw)?;
                        if parameter {
                            params.entry(name).or_insert((start + 1, value));
                        } else if let Cow::Owned(value) = value {
                            let delimiter = if !value.contains('"') {
                                '"'
                            } else if !value.contains('\'') {
                                '\''
                            } else {
                                return Err(INVALID.into());
                            };
                            subset
                                .edits
                                .push((start..c.pos(), format!("{delimiter}{value}{delimiter}")));
                        }
                    } else if !parameter {
                        subset.entities.entry(name).or_insert((start + 1, raw));
                    }
                } else {
                    c.external(false)?;
                    if !parameter && c.whitespace() && c.take("NDATA") {
                        c.space()?;
                        c.name(false)?;
                    }
                }
                if parameter {
                    c.whitespace();
                    c.expect(">")?;
                    if preparing {
                        subset.edits.push((begin..c.pos(), String::new()));
                    }
                    continue;
                }
            } else if preparing && c.take("%") {
                let name = c.name(false)?;
                c.expect(";")?;
                let (origin, value) = params.get(name).ok_or(INVALID)?;
                fuel = fuel.checked_sub(value.len() + 1).ok_or(INVALID)?;
                let content = value.trim_matches(SPACE);
                if !content.is_empty() && !content.starts_with("<!") {
                    return Err(at(text, *origin, "Expected DTD markup was not found."));
                }
                // Only complete declarations, no nested parameter definitions.
                if content.contains('%') || content.contains(']') || content.contains("<!ENTITY") {
                    return Err(INVALID.into());
                }
                // A parameter cannot supply half of a markup declaration.
                let fragment = format!("<!DOCTYPE d [{content}]>");
                parse(&fragment, false)?;
                subset.edits.push((begin..c.pos(), value.to_string()));
                continue;
            } else {
                return Err(c.error("Expected DTD markup was not found."));
            }
            c.whitespace();
            c.expect(">")?;
        }
        c.whitespace();
    }
    c.expect(">")?;
    c.misc(false)?;
    if c.rest.starts_with("<!DOCTYPE") {
        return Err(c.error("Cannot have multiple DTDs."));
    }
    Ok(subset)
}
