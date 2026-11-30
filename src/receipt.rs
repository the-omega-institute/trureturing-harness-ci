use crate::{Result, required};
use serde::de::{Error as _, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    base: String,
    candidate: String,
    plan: String,
    run: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    binding: Binding,
    unit: String,
    exit_code: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    binding: Binding,
    #[serde(deserialize_with = "unique_units")]
    selected: BTreeMap<String, bool>,
    receipts: Vec<Receipt>,
}

fn unique_units<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, bool>, D::Error> {
    struct Units;
    impl<'de> Visitor<'de> for Units {
        type Value = BTreeMap<String, bool>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("distinct CI unit names with boolean selections")
        }
        fn visit_map<A: MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut units = BTreeMap::new();
            while let Some((name, hit)) = map.next_entry::<String, bool>()? {
                if units.insert(name, hit).is_some() {
                    return Err(A::Error::custom("duplicate planned CI unit"));
                }
            }
            Ok(units)
        }
    }
    deserializer.deserialize_map(Units)
}

impl Binding {
    fn validate(&self) -> Result<()> {
        let lower_hex = |text: &str, size| {
            text.len() == size
                && text
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        };
        let Some((run, attempt)) = self.run.split_once('-') else {
            return Err("expected a run ID and attempt".into());
        };
        if !lower_hex(&self.base, 40)
            || !lower_hex(&self.candidate, 40)
            || !lower_hex(&self.plan, 64)
            || ![run, attempt]
                .iter()
                .all(|s| s.parse::<u64>().is_ok_and(|n| n > 0 && n.to_string() == *s))
        {
            return Err("invalid CI receipt binding".into());
        }
        Ok(())
    }

    fn identity(&self, unit: &str) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&(self, unit))?)
    }
}

fn valid_unit(name: &str) -> bool {
    name.split('-').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

pub fn run(args: &[OsString]) -> Result<()> {
    match args {
        [op, file, unit, exit] if op == "record-unit" => {
            let binding: Binding = serde_json::from_slice(&fs::read(file)?)?;
            binding.validate()?;
            let unit = unit
                .to_str()
                .filter(|u| valid_unit(u))
                .ok_or("invalid unit")?
                .to_owned();
            let exit_code = exit.to_str().ok_or("invalid unit exit")?.parse()?;
            serde_json::to_writer(
                io::stdout().lock(),
                &Receipt {
                    binding,
                    unit,
                    exit_code,
                },
            )?;
            println!();
            Ok(())
        }
        [op, file] if op == "check-required" => {
            let request: Request = serde_json::from_slice(&fs::read(file)?)?;
            check(request)
        }
        _ => Err("expected record-unit BINDING UNIT EXIT or check-required REQUEST".into()),
    }
}

fn check(mut request: Request) -> Result<()> {
    request.binding.validate()?;
    if request.selected.is_empty() || !request.selected.keys().all(|unit| valid_unit(unit)) {
        return Err("expected a nonempty CI unit registry".into());
    }
    let expected = request
        .selected
        .iter()
        .filter(|(_, hit)| **hit)
        .map(|(unit, _)| request.binding.identity(unit))
        .collect::<Result<Vec<_>>>()?;
    request.receipts.sort_by(|a, b| a.unit.cmp(&b.unit));
    let observed = request
        .receipts
        .iter()
        .map(|row| Ok((row.binding.identity(&row.unit)?, row.exit_code)))
        .collect::<Result<Vec<_>>>()?;
    if !required::required_passes(&expected, &observed) {
        return Err("missing, extra, unsuccessful or mismatched CI unit receipt".into());
    }
    println!("required passed for {} scheduled units", expected.len());
    Ok(())
}
