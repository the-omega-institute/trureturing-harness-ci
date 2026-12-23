//! The anomaly policy asks for one fact at a time. TryGetProperty chooses
//! the last duplicate, whereas traversal still sees every property.
use super::{Result, materials, wide};
use crate::{
    ledger_anomaly,
    policy::ledger::{self, Field, Step},
};
use regex::Regex;
use std::sync::LazyLock;

pub(super) type Members<'a> = Vec<(&'a [u8], &'a [u8])>;

const FIELDS: [&str; 13] = [
    "kind",
    "type",
    "category",
    "record_type",
    "anomalies",
    "exceptions",
    "failures",
    "tensions",
    "anomaly",
    "exception",
    "failure",
    "tension",
    "unresolved",
];

pub(super) fn schema(key: &str) -> bool {
    FIELDS.contains(&key)
        || matches!(
            key,
            "case" | "case_id" | "evidence_type" | "resolution" | "state"
        )
}

pub(super) fn bearing(value: &str) -> bool {
    // CultureInvariant casing of the monitored ASCII words. A preceding
    // "ex" suppresses precisely that occurrence of "tension".
    let s = value.to_ascii_lowercase();
    s.contains("anomal")
        || s.contains("exception")
        || s.contains("failure")
        || s.match_indices("tension")
            .any(|(i, _)| !s[..i].ends_with("ex"))
}

fn strict(value: &str) -> bool {
    static KIND: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A(?:[a-z0-9]+-)*(?:anomaly|exception|failure|tension)(?:-[a-z0-9]+)*\z")
            .unwrap()
    });
    KIND.is_match(value.strip_suffix('\n').unwrap_or(value))
}

pub(super) fn kind(bytes: &[u8]) -> i32 {
    match bytes.first() {
        None => 0,
        Some(b'{') => 1,
        Some(b'[') => 2,
        Some(b'"') => 3,
        Some(b't') => 5,
        Some(b'f') => 6,
        Some(b'n') => 7,
        _ => 4,
    }
}

pub(super) fn name(token: &[u8]) -> Result<String> {
    materials::document_string(token)?.ok_or_else(|| "invalid native ledger property".into())
}

pub(super) fn lookup<'a>(fields: &Members<'a>, key: &str) -> Result<Option<&'a [u8]>> {
    for &(raw, value) in fields.iter().rev() {
        if name(raw)? == key {
            return Ok(Some(value));
        }
    }
    Ok(None)
}

pub(super) fn classify(fields: &Members<'_>) -> Result<i32> {
    let mut value: &[u8] = &[];
    let mut error = None;
    let mut fact = |field: Field, step: Step| -> Result<Step> {
        let key = FIELDS[field as usize];
        let answer = match step {
            Step::Lookup => {
                value = lookup(fields, key)?.unwrap_or_default();
                return Ok(ledger::lookup(field, kind(value)));
            }
            Step::Exists => i32::from(lookup(fields, key)?.is_some()),
            Step::Strict | Step::Bearing => {
                let decoded = materials::document_string(value)?.unwrap_or_default();
                i32::from(if step == Step::Strict {
                    strict(&decoded)
                } else {
                    bearing(&decoded)
                })
            }
            Step::Text | Step::State => {
                let token = if step == Step::State {
                    lookup(fields, "state")?.unwrap_or(b"null")
                } else {
                    value
                };
                let text = materials::document_string(token)?.unwrap_or_default();
                return Ok(ledger_anomaly::string(step, &wide(&text)));
            }
            Step::ArrayLength => i32::try_from(materials::document_array(value)?.len())
                .map_err(|_| "invalid native anomaly classification")?,
            Step::ObjectAny => i32::from(!materials::document_members(value)?.is_empty()),
            _ => return Ok(Step::Invalid),
        };
        Ok(ledger::answer(step, answer))
    };
    let code = ledger_anomaly::decide(|field, step| match fact(field, step) {
        Ok(n) => n,
        Err(e) => {
            error = Some(e);
            Step::Invalid
        }
    });
    if let Some(e) = error {
        return Err(e);
    }
    if code < 0 {
        return Err("invalid native anomaly classification".into());
    }
    Ok(code)
}
