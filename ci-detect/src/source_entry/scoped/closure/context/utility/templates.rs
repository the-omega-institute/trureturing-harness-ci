//! DeclaredTemplateBindingRule. Missing or malformed registration evidence
//! observes. Source lexer errors and invalid statement materials escape.
mod collect;
mod definition;
mod names;
mod record;
mod source;
mod wire;

use super::{DeltaRuleContext, admission::Files, process, raw_header, validation, wide};
use crate::{
    policy::template_binding,
    source_entry::{
        Result,
        scoped::{Finding, utility},
    },
};
use record::Record;
use std::collections::HashSet;

fn invalid<T>(reason: &str) -> Result<T> {
    Err(format!("DTR-Evidence: {reason}"))
}
enum Fault {
    Observe(String),
    Escape(String),
}
type Assessment<T> = std::result::Result<T, Fault>;
impl From<String> for Fault {
    fn from(msg: String) -> Self {
        Self::Observe(msg)
    }
}
impl Fault {
    fn evidence(reason: &str) -> Self {
        Self::Observe(format!("DTR-Evidence: {reason}"))
    }
    fn material(reason: String) -> Self {
        // IOException is observed. InvalidDataException (missing, corrupt or
        // mismatched material) is not caught by the original Assess filter.
        if reason == "Unable to read beyond the end of the stream." {
            Self::Observe(reason)
        } else {
            Self::Escape(reason)
        }
    }
}

fn module_name(path: &str) -> String {
    let path = path
        .strip_prefix("tools/lean-inspector/")
        .or_else(|| path.strip_prefix("tools/lean-inspector-interface/"))
        .unwrap_or(path);
    path.strip_suffix(".lean").unwrap_or(path).replace('/', ".")
}

pub(super) fn producers<'a>(ctx: &'a DeltaRuleContext<'_>) -> Vec<&'a str> {
    let mut paths = ctx
        .changes()
        .raw()
        .keys()
        .filter_map(|path| super::producer(ctx, path))
        .collect::<Vec<_>>();
    paths.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    paths.dedup();
    paths
}

struct Observations {
    emitted: HashSet<wire::Key>,
    findings: Vec<Finding>,
}

impl Observations {
    fn emit(&mut self, path: &str, message: &str) {
        self.findings.push(Finding::new(path, message, Some(0)));
    }
    fn assess(&mut self, files: &Files, owner: &str, source: Option<(&str, &str)>) -> Result<bool> {
        let records = match collect::collect(files, owner, source) {
            Ok(records) => records,
            Err(Fault::Escape(e)) => return Err(e),
            Err(Fault::Observe(e)) => {
                self.emit(owner, &format!("DTR-Evidence {e}"));
                return Ok(false);
            }
        };
        let mut rows = records
            .into_iter()
            .map(|r| Ok((wire::encode(&r.key)?, r)))
            .collect::<Result<Vec<_>>>()?;
        rows.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
        let mut validated = false;
        for (key, record) in rows {
            validated |= record.validated()
                && source.is_some_and(|(_, theorem)| theorem == record.key.theorem);
            if self.emitted.insert(record.key.clone()) {
                self.emit(owner, &record.message(&key)?);
            }
        }
        Ok(validated)
    }
}

pub(super) fn evaluate(ctx: &DeltaRuleContext<'_>, files: &Files) -> Result<Vec<Finding>> {
    let mut output = Observations {
        emitted: HashSet::new(),
        findings: Vec::new(),
    };
    for path in producers(ctx) {
        if super::reg(path) {
            output.assess(files, path, None)?;
            continue;
        }
        let Some(module) = files.get(path) else {
            continue;
        };
        let text = process::strict(ctx.current.files[path].bytes())?;
        let authored = names::public(text)?;
        let previous = ctx
            .baseline
            .files
            .get(path)
            .map(|f| names::public(process::strict(f.bytes())?))
            .transpose()?
            .unwrap_or_default();
        let declarations = &module.row().declarations;
        let exempt = raw_header(text, false)
            .flatten()
            .and_then(utility::admission)
            .filter(|d| d.refutes)
            .and_then(|d| d.result)
            .filter(|gid| crate::gid::utility_declaration_path(gid).as_deref() == Some(path))
            .and_then(|gid| validation::resolve(declarations, gid))
            .map(|d| d.name.as_str());
        let mut theorems = declarations
            .iter()
            .filter(|d| {
                template_binding::authored(
                    d.kind == "theorem",
                    d.include_in_statement,
                    d.name.starts_with("_private."),
                    authored.get(&d.name) == Some(&true),
                    exempt == Some(&d.name),
                    previous.get(&d.name) == Some(&true),
                )
            })
            .map(|d| d.name.as_str())
            .collect::<Vec<_>>();
        theorems.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
        theorems.dedup();
        for theorem in theorems {
            let mirror = format!("Reg/{path}");
            let mut owners = Vec::new();
            if ctx.current.files.contains_key(&mirror) {
                for p in collect::closure(files, &mirror)? {
                    if !super::reg(p) || !ctx.current.files.contains_key(p) {
                        continue;
                    }
                    if p == mirror
                        || (if let Some(raw) = files
                            .get(p)
                            .and_then(|m| m.row().information_templates.as_deref())
                        {
                            collect::mentions(raw, theorem)?
                        } else {
                            false
                        })
                    {
                        owners.push(p);
                    }
                }
            }
            owners.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            let mut validated = false;
            for owner in owners {
                // All matching mirrors are assessed even after a valid binding.
                validated |= output.assess(files, owner, Some((path, theorem)))?;
            }
            if !validated {
                output.emit(
                    path,
                    &format!("DTR-Unregistered {}/{theorem}", module_name(path)),
                );
            }
        }
    }
    Ok(output.findings)
}

#[cfg(test)]
mod tests;
