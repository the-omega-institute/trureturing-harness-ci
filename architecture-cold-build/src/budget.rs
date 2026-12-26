//! The two observations come from ECMA-335 Constant rows of the issued policy.
//! Never load, link or execute managed code.
use crate::{
    Check, difference, error,
    policy::{self, Field},
};
use architecture_policy::dependencies::assembly_metadata;
use cildec::{Rid, TableId, Token, tables::TypeDefRow};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path};

// compiled-judge-runtime-v0.1.0-alpha.66.pr.839.from.451
// managed/StrataLint.Lean.dll in Linux x64, Linux arm64 and macOS arm64 order.
const ISSUED: [&str; 3] = [
    "9631c45ff38c75a77488565bb55c0ead5d074863b9393a1bcf268be4cfc24578",
    "9f53823e34f51bcde11e18afdbbe24d9cc5988e67361f44512f0ad64cd0c3f87",
    "96bb296a43f94c76f5123eebf44e6932d0e5a7ddc1f831d88c489ddfde59f558",
];
const MEMBER_SIZE: u64 = 150_016;

pub(super) fn execute(path: &Path) -> Check {
    let invalid = || {
        error(format!(
            "Expected an issued StrataLint.Lean.dll at '{}'.",
            path.display()
        ))
    };
    if !path.is_file() {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MEMBER_SIZE + 1)
        .read_to_end(&mut bytes)?;
    let digest: String = Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !policy::trusted(&digest, &ISSUED) {
        return Err(invalid());
    }
    let metadata = assembly_metadata(&bytes, "StrataLint.Lean").map_err(error)?;
    let tables = metadata.tables();
    let strings = metadata.strings();
    let invalid_row = |e: cildec::Error| error(e.to_string());
    for (rid, row) in tables.iter::<TypeDefRow>() {
        let ty = row.map_err(invalid_row)?;
        if !policy::policy_type(
            strings.str(ty.type_namespace).map_err(invalid_row)?,
            strings.str(ty.type_name).map_err(invalid_row)?,
        ) {
            continue;
        }
        let fields = tables.field_range(Rid::new(rid)).map_err(invalid_row)?;
        let read = |selected| {
            for id in fields.clone() {
                let field = tables.field(id).map_err(invalid_row)?;
                if !policy::matches_field(strings.str(field.name).map_err(invalid_row)?, selected) {
                    continue;
                }
                let value = tables
                    .constant_of(Token::new(TableId::Field, id))
                    .map_err(invalid_row)?
                    .ok_or_else(invalid)?;
                // ELEMENT_TYPE_I4 with zero padding (ECMA-335 II.22.9).
                if !policy::int32_literal(field.is_static(), field.is_literal(), value.type_raw) {
                    return Err(invalid());
                }
                let data = metadata.blobs().get(value.value).map_err(invalid_row)?;
                return Ok(i32::from_le_bytes(data.try_into().map_err(|_| invalid())?));
            }
            Err(error(format!(
                "Missing LeanCacheBudgetPolicy constant for {selected:?}."
            )))
        };
        return compare(read(Field::Cutoff)?, read(Field::Floor)?);
    }
    Err(invalid())
}

fn compare(cutoff: i32, floor: i32) -> Check {
    match policy::budget(cutoff, floor) {
        Some((expected, actual)) => Err(difference(expected, actual)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn either_constant_can_fail_and_the_cutoff_is_first() {
        for (cutoff, floor, expected, actual) in [
            (21_599, 300, 21_600, 21_599),
            (21_601, 300, 21_600, 21_601),
            (21_600, 299, 300, 299),
            (21_600, 301, 300, 301),
            (300, 21_600, 21_600, 300),
            (i32::MIN, i32::MAX, 21_600, i32::MIN),
        ] {
            assert_eq!(
                compare(cutoff, floor),
                Err(crate::assertion(format!(
                    "Assert.Equal() Failure: Values differ\nExpected: {expected}\nActual:   {actual}"
                )))
            );
            assert_eq!(compare(21_600, 300), Ok(()));
        }
    }
}
