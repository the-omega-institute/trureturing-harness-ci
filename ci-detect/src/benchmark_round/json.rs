use super::{Result, digest_bytes, require};
use serde::de::{Deserialize, Deserializer, Error, MapAccess, Visitor};
use serde_json::value::RawValue;
use std::{collections::BTreeMap, fmt, io::Write};

/// Cgroup paths must cross the report boundary as text, including on Unix.
#[cfg(any(target_os = "linux", test))]
pub(super) fn cgroup_name(path: &std::path::Path) -> Result<&str> {
    path.file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or_else(|| "cgroup has no UTF-8 leaf name".into())
}

// Preserve every JSON number token until its Python-compatible representation
// is chosen. This also keeps arbitrary-length integers out of float conversion.
pub(super) fn semantic_digest(value: &RawValue) -> Result<String> {
    let mut output = Vec::new();
    canonical(value, &mut output)?;
    Ok(digest_bytes(&output))
}

pub(super) fn object<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T> {
    let raw: &RawValue = serde_json::from_slice(bytes)?;
    require(raw.get().starts_with('{'), "expected a JSON object")?;
    Ok(serde_json::from_str(raw.get())?)
}

pub(super) fn unique_map<'de, D, T>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Unique<T>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Unique<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("an object with unique keys")
        }

        fn visit_map<M: MapAccess<'de>>(
            self,
            mut map: M,
        ) -> std::result::Result<Self::Value, M::Error> {
            let mut result = BTreeMap::new();
            while let Some((name, value)) = map.next_entry::<String, T>()? {
                if result.insert(name, value).is_some() {
                    return Err(M::Error::custom("duplicate JSON key"));
                }
            }
            Ok(result)
        }
    }
    deserializer.deserialize_map(Unique(std::marker::PhantomData))
}

// The historical plan uses json.dumps(sort_keys=True), including ensure_ascii.
pub(super) fn historical_line(value: &RawValue) -> Result<Vec<u8>> {
    let mut utf8 = Vec::new();
    canonical(value, &mut utf8)?;
    let mut line = Vec::with_capacity(utf8.len() + 1);
    for unit in std::str::from_utf8(&utf8)?.encode_utf16() {
        if unit < 127 {
            line.push(unit as u8);
        } else {
            write!(line, "\\u{unit:04x}")?;
        }
    }
    line.push(b'\n');
    Ok(line)
}

fn canonical(value: &RawValue, output: &mut Vec<u8>) -> Result<()> {
    let token = value.get();
    match token.as_bytes()[0] {
        b'{' => {
            // Python json.loads keeps the last value of a duplicate key.
            let entries: BTreeMap<String, &RawValue> = serde_json::from_str(token)?;
            output.push(b'{');
            for (index, (key, value)) in entries.into_iter().enumerate() {
                if index != 0 {
                    output.extend_from_slice(b", ");
                }
                serde_json::to_writer(&mut *output, &key)?;
                output.extend_from_slice(b": ");
                canonical(value, output)?;
            }
            output.push(b'}');
        }
        b'[' => {
            let entries: Vec<&RawValue> = serde_json::from_str(token)?;
            output.push(b'[');
            for (index, value) in entries.into_iter().enumerate() {
                if index != 0 {
                    output.extend_from_slice(b", ");
                }
                canonical(value, output)?;
            }
            output.push(b']');
        }
        b'"' => serde_json::to_writer(&mut *output, &serde_json::from_str::<String>(token)?)?,
        b'-' | b'0'..=b'9' if token.contains(['.', 'e', 'E']) => {
            python_float(token.parse()?, output)?;
        }
        _ => output.extend_from_slice(if token == "-0" {
            b"0"
        } else {
            token.as_bytes()
        }),
    }
    Ok(())
}

fn python_float(value: f64, output: &mut Vec<u8>) -> Result<()> {
    if value.is_infinite() {
        output.extend_from_slice(if value.is_sign_negative() {
            b"-Infinity"
        } else {
            b"Infinity"
        });
        return Ok(());
    }
    let shortest = format!("{value:?}");
    if let Some((_, exponent)) = shortest.split_once('e') {
        let exponent: i32 = exponent.parse()?;
        // Rust's shortest formatter can break decimal ties upward. Ask its
        // precision formatter for the same number of digits with ties to even.
        let digits = shortest
            .split_once('e')
            .unwrap()
            .0
            .bytes()
            .filter(u8::is_ascii_digit)
            .count()
            - 1;
        let rounded = format!("{value:.digits$e}");
        let mantissa = if rounded.parse::<f64>()? == value {
            rounded.split_once('e').unwrap().0
        } else {
            shortest.split_once('e').unwrap().0
        };
        write!(output, "{mantissa}e{exponent:+03}")?;
    } else if let Some((_, fraction)) = shortest.split_once('.') {
        let rounded = format!("{value:.digits$}", digits = fraction.len());
        let canonical = if rounded.parse::<f64>()? == value {
            &rounded
        } else {
            &shortest
        };
        output.extend_from_slice(canonical.as_bytes());
    } else {
        output.extend_from_slice(shortest.as_bytes());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_cgroup_names_are_json_strings() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt, path::Path};
        // Original observer and request leaves from the four 218-module samples.
        let parent = Path::new("/sys/fs/cgroup/delegated");
        for name in [
            "report-bd766d5ec23b40bd92752a42048f4660",
            "report-2ee5d33a607341aeb4bb67db1e046877",
            "report-1d7aef5a4c9249bea5db45e5ccbc820b",
            "report-5b987ff4ce5741c1b5b7d844e652998e",
        ] {
            let request = parent.join(name);
            let observer = parent.join("observer");
            assert_eq!(
                serde_json::json!([
                    cgroup_name(&request).unwrap(),
                    cgroup_name(&observer).unwrap()
                ]),
                serde_json::json!([name, "observer"])
            );
        }
        assert!(cgroup_name(Path::new("/")).is_err());
        assert!(cgroup_name(Path::new(OsStr::from_bytes(&[0xff]))).is_err());
    }

    #[test]
    fn canonical_python_json() {
        let raw = RawValue::from_string(
            r#"{"z":[1e-7,1E16,1.0,-0,-0.0,100000000000000000001,2e99,1e999,0.0001,true,null,1.0000000000000002],"α":"\u03b2\t/\r\f\u000f\n","a":{"b":2,"a":1}}"#.into(),
        ).unwrap();
        let mut output = Vec::new();
        canonical(&raw, &mut output).unwrap();
        assert_eq!(
            std::str::from_utf8(&output).unwrap(),
            r#"{"a": {"a": 1, "b": 2}, "z": [1e-07, 1e+16, 1.0, 0, -0.0, 100000000000000000001, 2e+99, Infinity, 0.0001, true, null, 1.0000000000000002], "α": "β\t/\r\f\u000f\n"}"#
        );
    }
}
