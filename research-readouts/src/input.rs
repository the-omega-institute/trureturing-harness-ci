use chrono::NaiveDateTime;
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::{One, Zero};
use serde::Deserialize;
use serde::de::{MapAccess, Visitor};
use serde_json::{Map, Value, value::RawValue};
use std::collections::BTreeSet;
use std::fmt;

pub type Result<T> = std::result::Result<T, String>;

pub fn error(code: &str, detail: impl fmt::Display) -> String {
    format!("{code}: {detail}")
}

struct Members(Vec<(String, Box<RawValue>)>);

impl<'de> Deserialize<'de> for Members {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Object;
        impl<'de> Visitor<'de> for Object {
            type Value = Members;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Members, A::Error> {
                let mut entries = Vec::new();
                while let Some(pair) = map.next_entry()? {
                    entries.push(pair);
                }
                Ok(Members(entries))
            }
        }
        d.deserialize_map(Object)
    }
}

fn parse_error(input: &str, cause: serde_json::Error) -> String {
    // Serde rejects non-finite numbers before yielding a value to its visitor.
    // Identify a leading number token at the parser's error location.
    let line = input
        .lines()
        .nth(cause.line().saturating_sub(1))
        .unwrap_or("");
    let offset = cause.column().saturating_sub(1);
    let rest = line.get(offset..).unwrap_or("");
    for token in ["NaN", "Infinity", "-Infinity"] {
        if rest.starts_with(token)
            || (token == "-Infinity"
                && offset > 0
                && line
                    .get(offset - 1..)
                    .is_some_and(|tail| tail.starts_with(token)))
        {
            return error("JSON_NUMBER", token);
        }
    }
    error("JSON", cause)
}

pub fn decode(text: &str) -> Result<Value> {
    let s = text.trim();
    let parse_error = |e: serde_json::Error| parse_error(s, e);
    match s.as_bytes().first() {
        Some(b'{') => {
            let members: Members = serde_json::from_str(s).map_err(parse_error)?;
            let mut obj = Map::new();
            for (key, raw) in members.0 {
                if obj.contains_key(&key) {
                    return Err(error("DUPLICATE_KEY", key));
                }
                obj.insert(key, decode(raw.get())?);
            }
            Ok(Value::Object(obj))
        }
        Some(b'[') => {
            let members: Vec<Box<RawValue>> = serde_json::from_str(s).map_err(parse_error)?;
            Ok(Value::Array(
                members
                    .iter()
                    .map(|v| decode(v.get()))
                    .collect::<Result<_>>()?,
            ))
        }
        _ => serde_json::from_str(s).map_err(parse_error),
    }
}

pub fn fields(value: &Value, names: &[&str], context: &str) -> Result<()> {
    let Some(object) = value.as_object() else {
        return Err(error("FIELDS", context));
    };
    let expected: BTreeSet<_> = names.iter().copied().collect();
    if object.keys().map(String::as_str).collect::<BTreeSet<_>>() != expected {
        return Err(error("FIELDS", context));
    }
    Ok(())
}
pub fn text<'a>(v: &'a Value, context: &str) -> Result<&'a str> {
    v.as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| error("TEXT", context))
}
pub fn time(v: &Value) -> Result<i64> {
    let s = v.as_str().unwrap_or("");
    let invalid = || {
        error(
            "TIMESTAMP",
            format!("{s:?} must be UTC YYYY-MM-DDTHH:MM:SSZ"),
        )
    };
    if s.len() != 20 {
        return Err(invalid());
    }
    let date = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%SZ").map_err(|_| invalid())?;
    if date.format("%Y-%m-%dT%H:%M:%SZ").to_string() != s
        || s.starts_with("0000")
        || &s[17..19] == "60"
    {
        return Err(invalid());
    }
    Ok(date.and_utc().timestamp())
}

pub fn probability(v: &Value, code: &str) -> Result<BigRational> {
    let n = v.as_number().ok_or_else(|| error(code, v))?.to_string();
    let (m, exp) = n.split_once(['e', 'E']).unwrap_or((&n, "0"));
    let exponent: i64 = exp.parse().map_err(|_| error(code, v))?;
    let (integer, fraction) = m.split_once('.').unwrap_or((m, ""));
    let digits: BigInt = format!("{integer}{fraction}")
        .parse()
        .map_err(|_| error(code, v))?;
    if digits.is_zero() {
        return Ok(BigRational::zero());
    }
    let places = i64::try_from(fraction.len())
        .ok()
        .and_then(|len| len.checked_sub(exponent))
        .ok_or_else(|| error(code, v))?;
    if places < 0 || digits < BigInt::zero() {
        return Err(error(code, v));
    }
    let power = u32::try_from(places).map_err(|_| error(code, v))?;
    let q = BigRational::new(digits, BigInt::from(10).pow(power));
    if q > BigRational::one() {
        return Err(error(code, v));
    }
    Ok(q)
}

pub fn event(v: &Value) -> Result<()> {
    fields(v, &["statement", "quantifiers"], "event")?;
    text(&v["statement"], "event.statement")?;
    text(&v["quantifiers"], "event.quantifiers")?;
    Ok(())
}
