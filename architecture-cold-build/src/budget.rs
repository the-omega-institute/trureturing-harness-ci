//! The two observations come from ECMA-335 Constant rows of the issued policy.
//! Never load, link or execute managed code.
use crate::{
    Check, Outcome, difference, error,
    policy::{self, Field},
};
use architecture_policy::dependencies::{assembly_metadata, metadata_only};
use cildec::{Metadata, Rid, TableId, Token, tables::TypeDefRow};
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
const OWNER: &str = "StrataLint.Lean";

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(super) fn from_metadata(bytes: &[u8]) -> Check {
    let invalid = || error("Expected issued StrataLint.Lean metadata.");
    if bytes.len() != 68_172 || !policy::trusted_metadata(&digest(bytes)) {
        return Err(invalid());
    }
    constants(metadata_only(bytes, OWNER).map_err(error)?, invalid)
}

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
    if !policy::trusted(&digest(&bytes), &ISSUED) {
        return Err(invalid());
    }
    constants(assembly_metadata(&bytes, OWNER).map_err(error)?, invalid)
}

fn constants(metadata: Metadata<'_>, invalid: impl Fn() -> Outcome) -> Check {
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
                    .ok_or_else(&invalid)?;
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

    #[test]
    fn metadata_failure_preserves_the_budget_identity_and_read_error() {
        use crate::{Case, TypedOutcome, budget_from_metadata};
        let case = Case::Budget;
        let failure = budget_from_metadata(Err("missing metadata"));
        assert_eq!(
            failure,
            case.observation(TypedOutcome::Standard(error("missing metadata")))
        );
        for len in [0, 68_171, 68_172, 68_173, 150_016] {
            let row = budget_from_metadata(Ok(&vec![0; len]));
            assert_eq!(row.test_id, case.test_id());
            assert!(matches!(
                row.outcome,
                TypedOutcome::Standard(crate::Outcome::Error { .. })
            ));
        }
    }

    #[test]
    fn metadata_pins_exclude_the_original_pe_digests() {
        for digest in [policy::LINUX_X64, policy::LINUX_ARM64, policy::MACOS_ARM64] {
            assert!(policy::trusted_metadata(digest));
            assert!(!policy::trusted(digest, &ISSUED));
            assert!(!policy::trusted_metadata(&digest[..digest.len() - 1]));
            assert!(!policy::trusted_metadata(&format!("{digest}0")));
        }
        for digest in ISSUED {
            assert!(!policy::trusted_metadata(digest));
        }
        assert!(!policy::trusted_metadata(""));
        assert!(!policy::trusted_metadata(&"0".repeat(64)));
    }
}
