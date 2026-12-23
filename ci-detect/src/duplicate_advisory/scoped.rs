//! SL-028 over the authenticated scoped report. No material stream is opened.
use super::{Field, IndexMap, Input, Result, Text};
use crate::{
    git_release::Changes,
    source_entry::scoped::{AuthenticatedModule, Declaration},
};

const INVALID: &str = "invalid native duplicate advisory result";

struct Scoped<'a, T> {
    changes: &'a Changes,
    current: &'a IndexMap<String, T>,
    files: &'a IndexMap<String, AuthenticatedModule>,
}

impl<T> Scoped<'_, T> {
    fn declaration(&self, owner: usize, row: i32) -> Result<&Declaration> {
        self.files
            .get_index(owner)
            .and_then(|(_, f)| f.row().declarations.get(row as usize))
            .ok_or(())
    }
}

impl<T> Input for Scoped<'_, T> {
    fn number(&self, field: Field, owner: i32, row: i32) -> Result<i32> {
        let i = owner as usize;
        let length = match field {
            Field::Changes => self.changes.len(),
            Field::Copied => return Ok(i32::from(*self.changes.get_index(i).ok_or(())?.1 == 3)),
            Field::Present => {
                let (path, _) = self.changes.get_index(i).ok_or(())?;
                return Ok(i32::from(self.current.contains_key(path)));
            }
            Field::Reports => self.files.len(),
            Field::Candidates => self.current.len(),
            Field::Declarations => self
                .files
                .get_index(i)
                .ok_or(())?
                .1
                .row()
                .declarations
                .len(),
            Field::Included => {
                return Ok(i32::from(self.declaration(i, row)?.include_in_statement));
            }
            _ => return Err(()),
        };
        i32::try_from(length).map_err(|_| ())
    }

    fn text(&self, field: Field, owner: i32, row: i32) -> Result<Option<Text>> {
        let i = owner as usize;
        let value = match field {
            Field::ChangePath => self.changes.get_index(i).ok_or(())?.0,
            Field::ReportPath => self.files.get_index(i).ok_or(())?.0,
            Field::CandidatePath => self.current.get_index(i).ok_or(())?.0,
            Field::Kind => &self.declaration(i, row)?.kind,
            Field::Name => &self.declaration(i, row)?.name,
            Field::NameKey => &self.declaration(i, row)?.name_key,
            // Scoped LeanDeclaration.StatementTypeAddress is precomputed.
            Field::Address => &self.declaration(i, row)?.type_sha256,
            _ => return Err(()),
        };
        Ok(Some(value.encode_utf16().collect()))
    }
}

pub(crate) fn evaluate<T>(
    changes: &Changes,
    recheck: bool,
    current: &IndexMap<String, T>,
    files: &IndexMap<String, AuthenticatedModule>,
) -> std::result::Result<Vec<(String, String)>, String> {
    let input = Scoped {
        changes,
        current,
        files,
    };
    let changed = input.changed(recheck).map_err(|()| INVALID)?;
    let mut findings = Vec::new();
    // Both installed report branches use CreateScoped, including an empty report.
    input
        .evaluate(&changed, true, &mut |owner, message| {
            // Preserve the same UTF-16 span bound as the original emitter.
            i32::try_from(message.len()).map_err(|_| ())?;
            let (path, _) = files.get_index(owner).ok_or(())?;
            let message = String::from_utf16(message).map_err(|_| ())?;
            findings.push((path.clone(), message));
            Ok(())
        })
        .map_err(|()| INVALID)?;
    Ok(findings)
}
