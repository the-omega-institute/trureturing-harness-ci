//! Raw declaration grammar shared by the root and literal Not cases.
//! Only the two addressed type materials are read, in that order.
use super::{Assessment, Fault, Result, invalid, source::Definition};
use crate::{report_sources::sha256_hex, source_entry::scoped::AuthenticatedModule};
use std::collections::HashMap;

type Component<'a> = (&'a str, &'a str);
struct Cursor<'a> {
    text: &'a str,
    at: usize,
}
impl<'a> Cursor<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }
    fn error(&self, message: &str) -> String {
        format!("{message} At byte {}.", self.at)
    }
    fn take(&mut self, t: &str) -> Result<()> {
        if !self.rest().starts_with(t) {
            return Err(self.error(&format!("Expected {t}.")));
        }
        self.at += t.len();
        Ok(())
    }
    fn number(&mut self) -> Result<&'a str> {
        let start = self.at;
        self.at += self.rest().bytes().take_while(u8::is_ascii_digit).count();
        let s = &self.text[start..self.at];
        if s.is_empty() {
            return Err(self.error("Expected unsigned integer."));
        }
        if s.len() > 1 && s.starts_with('0') {
            return Err(self.error("Unsigned integer has leading zeroes."));
        }
        Ok(s)
    }
    fn atom(&mut self) -> Result<&'a str> {
        let n = self
            .number()?
            .parse::<i32>()
            .map_err(|_| self.error("Atom length exceeds supported input size."))?
            as usize;
        self.take(":")?;
        let start = self.at;
        while self.at - start < n {
            let Some(c) = self
                .rest()
                .chars()
                .next()
                .filter(|c| c.len_utf8() <= n - (self.at - start))
            else {
                return Err(self.error("Atom does not match its UTF-8 byte length."));
            };
            self.at += c.len_utf8();
        }
        Ok(&self.text[start..self.at])
    }
    fn components(&mut self) -> Result<Vec<Component<'a>>> {
        let mut tags = Vec::new();
        loop {
            if tags.len() > 256 {
                return Err(self.error("Name depth exceeds source bound."));
            }
            if self.rest().starts_with("n0") {
                self.at += 2;
                break;
            }
            let start = self.at;
            let mut units = 0;
            for c in self.rest().chars() {
                units += c.len_utf16();
                self.at += c.len_utf8();
                if units >= 2 {
                    break;
                }
            }
            if units < 2 {
                self.at = start;
                return Err(self.error("Unexpected end."));
            }
            if units > 2 {
                return Err(format!("Expected (. At byte {}.", self.at - 1));
            }
            tags.push(&self.text[start..self.at]);
            self.take("(")?;
        }
        let mut out = Vec::new();
        for tag in tags.into_iter().rev() {
            self.take(",")?;
            let value = match tag {
                "ns" => self.atom()?,
                "nn" => self.number()?,
                _ => return Err(self.error("Unknown name tag.")),
            };
            self.take(")")?;
            out.push((tag, value));
        }
        Ok(out)
    }
}

fn parameters(text: &str) -> Result<(Vec<&str>, &str)> {
    const PREFIX: &str = "statement-v1(uparams=[";
    if !text.starts_with(PREFIX) {
        return invalid("source definition requires raw statement material");
    }
    let mut cur = Cursor {
        text,
        at: PREFIX.len(),
    };
    let mut params = Vec::new();
    if !cur.rest().is_empty() && !cur.rest().starts_with(']') {
        loop {
            if params.len() == 64 {
                return invalid("source definition universe bound");
            }
            let start = cur.at;
            cur.components()?;
            params.push(&text[start..cur.at]);
            if !cur.rest().starts_with(',') {
                break;
            }
            cur.at += 1;
        }
    }
    let Some(rest) = cur.rest().strip_prefix("],type=") else {
        return invalid("source definition universe parameters differ");
    };
    if params
        .iter()
        .enumerate()
        .any(|(i, v)| params[..i].contains(v))
    {
        return invalid("source definition universe parameters differ");
    }
    Ok((params, rest))
}

#[derive(Default)]
struct Identity {
    out: String,
    tokens: HashMap<String, usize>,
    names: HashMap<String, usize>,
    expressions: HashMap<(String, usize), usize>,
    count: usize,
}
fn key(parts: &[Component<'_>]) -> String {
    parts
        .iter()
        .map(|(tag, v)| format!("{tag}{}:{v}", v.encode_utf16().count()))
        .collect()
}
impl Identity {
    fn emit(&mut self, s: &str) {
        if let Some(i) = self.tokens.get(s) {
            self.out.push_str(&format!("@{i}:"));
        } else {
            self.out.push_str(&format!("{}:{s}", s.len()));
            self.tokens.insert(s.into(), self.tokens.len());
        }
    }
    fn name(&mut self, mut parts: &[Component<'_>]) {
        let mut values = Vec::new();
        loop {
            let k = key(parts);
            if let Some(i) = self.names.get(&k).copied() {
                self.emit("name-ref");
                self.emit(&i.to_string());
                break;
            }
            self.emit("name-node");
            self.names.insert(k, self.names.len());
            let Some(((tag, v), parent)) = parts.split_last() else {
                self.emit("anonymous");
                break;
            };
            self.emit(if *tag == "ns" { "str" } else { "num" });
            values.push(*v);
            parts = parent;
        }
        for v in values.into_iter().rev() {
            self.emit(v);
        }
    }
    fn constant(&mut self, name: &[Component<'_>], levels: usize) {
        let k = (key(name), levels);
        if let Some(i) = self.expressions.get(&k).copied() {
            self.emit("expr-ref");
            self.emit(&i.to_string());
            return;
        }
        self.expressions.insert(k, self.count);
        self.count += 1;
        self.emit("expr-node");
        self.emit("const");
        self.name(name);
        self.emit(&levels.to_string());
        for i in 0..levels {
            self.emit("parameter");
            self.emit(&i.to_string());
        }
    }
}
fn identity(parts: &[Component<'_>], levels: usize, negated: bool) -> String {
    let mut dag = Identity::default();
    dag.emit("DTR-source-expr-dag-v2");
    if negated {
        dag.count += 1;
        dag.emit("expr-node");
        dag.emit("app");
        dag.constant(&[("ns", "Not")], 0);
    }
    dag.constant(parts, levels);
    sha256_hex(dag.out.as_bytes())
}
fn check_materials(
    entry: &Definition,
    statement: &str,
    params: &[&str],
    ty: &str,
    definition: &str,
    name: &str,
) -> Result<()> {
    let (other, value) = parameters(definition)?;
    let mut reader = Cursor { text: name, at: 0 };
    let parts = reader.components()?;
    if !reader.rest().is_empty()
        || parts.is_empty()
        || params.len() != entry.levels as usize
        || params.len() != other.len()
        || !value.starts_with("es(l0),value=")
    {
        return invalid("source definition raw declaration differs");
    }
    let levels = params
        .iter()
        .map(|p| format!("lp({p})"))
        .collect::<Vec<_>>()
        .join(",");
    let constant = format!("ec({name},[{levels}])");
    let expected = if entry.negated {
        format!("ea(ec(ns(n0,3:Not),[]),{constant}))")
    } else {
        format!("{constant})")
    };
    if ty != expected {
        return invalid("source definition raw occurrence differs");
    }
    if identity(&parts, params.len(), false) != entry.reference
        || identity(&parts, params.len(), entry.negated) != statement
    {
        return invalid("source definition reference identity differs from current declaration");
    }
    Ok(())
}

pub(super) fn check(
    entry: &Definition,
    statement: &str,
    module: &AuthenticatedModule,
    theorem: usize,
    definition: usize,
) -> Assessment<()> {
    let material = module
        .material_with_fault(theorem)
        .map_err(Fault::material)?;
    let (params, ty) = parameters(&material)?;
    let raw = module
        .material_with_fault(definition)
        .map_err(Fault::material)?;
    check_materials(
        entry,
        statement,
        &params,
        ty,
        &raw,
        &module.row().declarations[definition].name_key,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_not_and_direct_reference_use_separate_identities() {
        let name = [("ns", "test"), ("ns", "D")];
        assert_eq!(
            identity(&name, 0, false),
            "15a15453457ab1d73b4a5faa97aee199ab106b7c712d2d661f0dda1a0b98a305"
        );
        assert_eq!(
            identity(&name, 0, true),
            "5966012ca9427e2161af69e0bbe0e9b2d42a4c4f0b38e581347e58570e71f794"
        );
    }
    #[test]
    fn name_components_keep_utf8_offsets_and_parameter_uniqueness() {
        let mut c = Cursor {
            text: "nn(ns(n0,2:β),42)",
            at: 0,
        };
        assert_eq!(c.components().unwrap(), [("ns", "β"), ("nn", "42")]);
        let mut c = Cursor {
            text: "ns(n0,1:β)",
            at: 0,
        };
        assert_eq!(
            c.components().unwrap_err(),
            "Atom does not match its UTF-8 byte length. At byte 8."
        );
        assert_eq!(
            parameters("statement-v1(uparams=[n0,n0],type=x)").unwrap_err(),
            "DTR-Evidence: source definition universe parameters differ"
        );
        assert_eq!(
            parameters("statement-v1(uparams=[n0],type=x)").unwrap(),
            (vec!["n0"], "x)")
        );
    }
}
