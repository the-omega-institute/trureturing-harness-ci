//! The scoped decoder has already authenticated every declaration. Inspection
//! failures in a hand-built LeanFileReport belong only to the callback reader.
use super::{Field, File, Name, Report, Result, Text, policy, visit};
use crate::{
    lean_closure::AXIOM_DEBT,
    source_entry::scoped::{AuthenticatedModule, Declaration, Finding},
};
use indexmap::IndexMap;

const INVALID: &str = "invalid native proof findings result";

struct Scoped<'a> {
    files: &'a IndexMap<String, AuthenticatedModule>,
    rows: Vec<Finding>,
}

struct Module<'a> {
    path: &'a str,
    declarations: &'a [Declaration],
    rows: &'a mut Vec<Finding>,
}

impl Report for Scoped<'_> {
    fn file(&mut self, index: i32) -> Result<impl File + '_> {
        let (path, module) = self.files.get_index(index as usize).ok_or(())?;
        Ok(Module {
            path,
            declarations: &module.row().declarations,
            rows: &mut self.rows,
        })
    }
}

impl File for Module<'_> {
    fn count(&self, field: Field, row: i32) -> Result<i32> {
        let len = match field {
            Field::Declarations => self.declarations.len(),
            Field::Count => self.declarations.get(row as usize).ok_or(())?.axioms.len(),
            _ => return Err(()),
        };
        i32::try_from(len).map_err(|_| ())
    }

    fn text(&self, field: Field, row: i32, col: i32) -> Result<Name> {
        let declaration = || self.declarations.get(row as usize).ok_or(());
        let s = match field {
            Field::Path => self.path,
            // RawLeanReportArtifact supplies imports and declarations, with Error = null.
            Field::Error => "",
            Field::Kind => &declaration()?.kind,
            Field::Name => &declaration()?.name,
            Field::Axiom => declaration()?.axioms.get(col as usize).ok_or(())?,
            _ => return Err(()),
        };
        Ok(Some(s.encode_utf16().collect()))
    }

    fn emit(&mut self, message: Text, _: i32) -> Result<()> {
        self.rows.push(Finding {
            path: Some(self.path.encode_utf16().collect()),
            message: Some(message),
            effect: None,
        });
        Ok(())
    }
}

pub(crate) fn evaluate(
    rule: u8,
    files: &IndexMap<String, AuthenticatedModule>,
    present: impl FnOnce(&str) -> bool,
) -> std::result::Result<Vec<Finding>, String> {
    let count = i32::try_from(files.len()).map_err(|_| INVALID)?;
    let owner = match rule {
        2 => -1,
        20 => {
            let index = files.get_index_of(AXIOM_DEBT);
            if policy::missing_owner(true, count > 0, present(AXIOM_DEBT), index.is_some()) {
                return Err(format!(
                    "scoped Lean evidence is missing the registered axiom owner {AXIOM_DEBT}"
                ));
            }
            // The checked count bounds every occupied index.
            index.map_or(-1, |i| i as i32)
        }
        _ => return Err(INVALID.into()),
    };
    let mut report = Scoped {
        files,
        rows: Vec::new(),
    };
    visit(i32::from(rule), count, owner, &mut report).map_err(|_| INVALID)?;
    Ok(report.rows)
}
