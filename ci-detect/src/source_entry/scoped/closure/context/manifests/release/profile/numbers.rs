//! The profile consumes strings only. Tomlyn also accepts unsigned 64-bit
//! integers and converts out-of-range floating-point values to infinity.
//! Keep the numeric type and token width for TOML structure and positions.
use super::{Result, syntax};
use toml_edit::Value;

fn width(text: &str, offset: usize, raw: &str) -> Result<()> {
    for (prefix, kind, limit) in [
        ("0x", "hexadecimal", 16),
        ("0o", "octal", 21),
        ("0b", "binary", 64),
    ] {
        if let Some(digits) = raw.strip_prefix(prefix)
            && digits.bytes().filter(|&x| x != b'_').count() > limit
        {
            return Err(format!(
                "{}Invalid size of {kind} integer. Expecting less than or equal {limit} {kind} digits\n",
                syntax::at(text, offset)
            ));
        }
    }
    Ok(())
}

// Only an overflow reported by the TOML parser reaches this conversion.
// A malformed number must remain a syntax error.
pub(super) fn overflow(text: &str, start: usize, raw: &str, float: bool) -> Result<String> {
    let token = raw.replace('_', "");
    let repr = if float {
        let n = token.parse::<f64>().map_err(|_| super::MISSING)?;
        if !n.is_infinite() {
            return Err(super::MISSING.into());
        }
        if n.is_sign_negative() { "-inf" } else { "inf" }
    } else {
        width(text, start, raw)?;
        let parsed = if let Some(hex) = token.strip_prefix("0x") {
            u64::from_str_radix(hex, 16)
        } else if let Some(bits) = token.strip_prefix("0b") {
            u64::from_str_radix(bits, 2)
        } else {
            token.parse::<u64>()
        };
        if parsed.is_err() {
            return Err(format!(
                "{}Unable to parse integer `{token}`\n",
                syntax::at(text, start)
            ));
        }
        // The projection asks only whether this value is a string.
        "0"
    };
    Ok(format!("{repr:width$}", width = raw.len()))
}

// A long prefixed integer with leading zeros can fit in i64. Tomlyn
// still enforces the written digit count in that case.
pub(super) fn check(text: &str, value: &Value) -> Result<()> {
    match value {
        Value::Integer(_) => {
            if let Some(s) = value.span() {
                width(text, s.start, &text[s])?;
            }
        }
        Value::Array(items) => {
            for item in items {
                check(text, item)?;
            }
        }
        Value::InlineTable(items) => {
            for (_, item) in items {
                check(text, item)?;
            }
        }
        _ => {}
    }
    Ok(())
}
