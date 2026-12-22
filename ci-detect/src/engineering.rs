use crate::policy;
use serde::Deserialize;
use std::collections::HashSet;

// The managed wire reader has already projected the fields consumed by this
// revision. A historical base need not carry the candidate's full schema.
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Declaration {
    path: Option<String>,
    assembly: Option<String>,
    role: Option<String>,
    references: Option<Vec<Option<String>>>,
    owner: Option<Owner>,
    owned_test_assembly: Option<String>,
    test_partition: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Owner {
    path: Option<String>,
    assembly: Option<String>,
}

fn path(value: &str) -> bool {
    policy::repository_path(&value.encode_utf16().collect::<Vec<_>>())
}

fn project(value: &str) -> bool {
    path(value) && value.ends_with(".csproj") && !value.contains([':', '*'])
}

fn trimmed(value: &str) -> bool {
    !value.is_empty() && value == value.trim()
}

fn assembly(value: &str) -> bool {
    trimmed(value) && !value.contains(['/', '\\', ':']) && !value.chars().any(char::is_control)
}

fn state<T>(value: Option<T>, valid: impl FnOnce(T) -> bool) -> u8 {
    match value {
        None => 0,
        Some(item) => {
            if valid(item) {
                1
            } else {
                2
            }
        }
    }
}

fn inputs(items: Option<Vec<Option<String>>>) -> bool {
    items.is_some_and(|values| {
        let mut seen = HashSet::new();
        values.iter().all(|item| {
            item.as_deref().is_some_and(|value| {
                policy::input_path(
                    path(value),
                    trimmed(value),
                    value.bytes().all(|b| (b' '..=b'~').contains(&b))
                        && !value.contains([':', '*', '?']),
                    seen.insert(value),
                )
            })
        })
    })
}

fn declarations(rows: &[Option<Declaration>]) -> u64 {
    let mut seen = HashSet::new();
    for (index, row) in rows.iter().enumerate() {
        let offset = (index as u64) << 8;
        let Some(row) = row else { return offset | 1 };
        let role = match row.role.as_deref() {
            Some("production") => 1,
            Some("owned-test") => 2,
            Some("cross-cutting-test") => 3,
            Some("test-support") => 4,
            Some("compile-fail-proof") => 5,
            _ => 0,
        };
        let mut refs = HashSet::new();
        let error = policy::declaration_error(
            row.path
                .as_deref()
                .is_some_and(|p| project(p) && seen.insert(p)),
            row.assembly.as_deref().is_some_and(assembly),
            role,
            state(row.owned_test_assembly.as_deref(), assembly),
            state(row.owner.as_ref(), |owner| {
                owner.path.as_deref().is_some_and(project)
                    && owner.assembly.as_deref().is_some_and(assembly)
            }),
            state(row.test_partition.as_deref(), trimmed),
            row.references.as_ref().is_some_and(|values| {
                values.iter().all(|value| {
                    value
                        .as_deref()
                        .is_some_and(|p| project(p) && refs.insert(p))
                })
            }),
        );
        if error != 0 {
            return offset | u64::from(error);
        }
    }
    0
}

const INVALID_REQUEST: u64 = u64::MAX;

pub(crate) fn evaluate(operation: u32, units: &[u16]) -> u64 {
    if operation == 0 {
        return u64::from(!policy::repository_path(units));
    }
    let Ok(text) = String::from_utf16(units) else {
        return INVALID_REQUEST;
    };
    match operation {
        1 => serde_json::from_str(&text)
            .map(|paths| u64::from(!inputs(paths)))
            .unwrap_or(INVALID_REQUEST),
        2 => serde_json::from_str::<Vec<Option<Declaration>>>(&text)
            .map(|rows| declarations(&rows))
            .unwrap_or(INVALID_REQUEST),
        _ => INVALID_REQUEST,
    }
}

/// The low byte identifies the diagnostic. High bits hold its zero-based row.
/// A single path is borrowed directly, including embedded NULs.
///
/// # Safety
/// The managed caller pins a UTF-16 string for this call and passes its code-unit count.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_engineering_v1(
    operation: u32,
    data: *const u16,
    len: i32,
) -> u64 {
    if data.is_null() || len < 0 || !data.is_aligned() {
        return INVALID_REQUEST;
    }
    let units = unsafe { std::slice::from_raw_parts(data, len as usize) };
    std::panic::catch_unwind(|| evaluate(operation, units)).unwrap_or(INVALID_REQUEST)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call(operation: u32, value: &str) -> u64 {
        let units: Vec<u16> = value.encode_utf16().collect();
        unsafe { trureturing_engineering_v1(operation, units.as_ptr(), units.len() as i32) }
    }

    #[test]
    fn path_machine_matches_the_segment_contract() {
        fn visit(text: &mut String, remaining: u8) {
            let valid = !text.contains(['\\', '\0'])
                && text.split('/').all(|p| !matches!(p, "" | "." | ".."));
            assert_eq!(call(0, text) == 0, valid, "{text:?}");
            if remaining > 0 {
                for c in ['.', '/', '\\', '\0', 'x', '\u{1f680}'] {
                    text.push(c);
                    visit(text, remaining - 1);
                    text.pop();
                }
            }
        }
        visit(&mut String::new(), 6);
    }

    #[test]
    fn inputs_are_unique_printable_literal_paths() {
        assert_eq!(call(1, &json!(["a/f.cs", "A/f.cs"]).to_string()), 0);
        for set in [
            json!(null),
            json!([null]),
            json!(["a", "a"]),
            json!(["../D"]),
            json!(["b?"]),
            json!(["a "]),
            json!(["a\n"]),
        ] {
            assert_eq!(call(1, &set.to_string()), 1);
        }
        assert_eq!(call(2, "bad-json"), INVALID_REQUEST);
        assert_eq!(call(8, "[]"), INVALID_REQUEST);
    }

    #[test]
    fn first_error_retains_order_across_current_and_historical_projects() {
        let first = json!({"Path":"P.csproj","Assembly":"P","Role":"production","OwnedTestAssembly":"T","References":[]});
        let test = json!({"Path":"T.csproj","Assembly":"T","Role":"owned-test","Owner":{"Path":"P.csproj","Assembly":"P"},"TestPartition":"t","References":["P.csproj"]});
        assert_eq!(call(2, &json!([first, test]).to_string()), 0);
        for (key, value, code) in [
            ("Path", json!("P.csproj"), 1),
            ("Assembly", json!("A:B"), 2),
            ("Role", json!("test"), 2),
            ("OwnedTestAssembly", json!("T"), 3),
            ("Owner", json!(null), 4),
            ("TestPartition", json!("bad "), 5),
            ("References", json!(["P.csproj", "P.csproj"]), 6),
        ] {
            let mut bad = test.clone();
            bad[key] = value;
            assert_eq!(call(2, &json!([first, bad, null]).to_string()), 256 + code);
        }
    }
}
