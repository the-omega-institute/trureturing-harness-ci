//! Select only the registered blobs. Never unpack or run the archive.
#![forbid(unsafe_code)]
use flate2::read::GzDecoder;
use repository_contract_project::inputs::{self, HANDLERS, Inputs};
use std::{
    collections::BTreeMap,
    env,
    fs::File,
    io::{self, Read, Write},
    path::Path,
};

const ROOT: &str = "trureturing-tools-0fec2a109572746575deca258deb22cbe4aa9116";

fn handlers(source: &str) -> io::Result<String> {
    let body = source
        .split_once(">> Handlers =")
        .and_then(|(_, s)| s.split_once("}.ToImmutableDictionary(StringComparer.Ordinal);"))
        .ok_or_else(|| io::Error::other("missing dispatch declaration"))?
        .0;
    let keys = body.lines().filter_map(|line| {
        line.trim()
            .strip_prefix("[\"")?
            .split_once("\"] = static ")
            .map(|(key, _)| key)
    });
    Ok(keys.collect::<Vec<_>>().join("\n"))
}

fn extract(reader: impl Read) -> io::Result<Vec<u8>> {
    let mut required: BTreeMap<_, _> = include_str!("../inputs.sha256")
        .lines()
        .map(|line| {
            let (digest, path) = line.split_once("  ").unwrap();
            (path, digest)
        })
        .collect();
    let mut result = Inputs::new();
    for entry in tar::Archive::new(GzDecoder::new(reader)).entries()? {
        let entry = entry?;
        let path = entry.path()?.into_owned();
        let Some(name) = path.strip_prefix(ROOT).ok().and_then(Path::to_str) else {
            continue;
        };
        if result.contains_key(name) {
            return Err(io::Error::other(format!("duplicate input {name}")));
        }
        let Some(&expected) = required.get(name) else {
            continue;
        };
        if !entry.header().entry_type().is_file() || entry.size() > 2 * 1024 * 1024 {
            return Err(io::Error::other(format!("unexpected input {name}")));
        }
        let mut data = Vec::new();
        entry.take(2 * 1024 * 1024).read_to_end(&mut data)?;
        if inputs::digest(&data) != expected {
            return Err(io::Error::other(format!("invalid input {name}")));
        }
        required.remove(name);
        if name == "LICENSE" {
            if data != include_bytes!("../LICENSE") {
                return Err(io::Error::other("license mismatch"));
            }
            continue;
        }
        let text = String::from_utf8(data).map_err(io::Error::other)?;
        result.insert(
            name.to_owned(),
            if name == HANDLERS {
                handlers(&text)?
            } else {
                text
            },
        );
    }
    if let Some((name, _)) = required.first_key_value() {
        return Err(io::Error::other(format!("missing input {name}")));
    }
    let json = serde_json::to_vec(&result)?;
    inputs::check(&json)?;
    Ok(json)
}

fn main() -> io::Result<()> {
    let [source, target]: [_; 2] = env::args_os()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| io::Error::other("usage: prepare-callers SOURCE.tar.gz callers.json"))?;
    let data = extract(File::open(source)?)?;
    let mut tmp =
        tempfile::NamedTempFile::new_in(Path::new(&target).parent().unwrap_or(Path::new(".")))?;
    tmp.write_all(&data)?;
    tmp.persist_noclobber(target).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_keys_from_dispatch_and_no_partial_bundle() {
        let source = r#">> Handlers =
        ["one"] = static handler,
        ["two"] = static handler,
        }.ToImmutableDictionary(StringComparer.Ordinal);
        ["other"] = static handler,"#;
        assert_eq!(handlers(source).unwrap(), "one\ntwo");
        assert!(handlers("no table").is_err());
        assert!(extract(&b"corrupt"[..]).is_err());
        assert!(inputs::check(b"{}").is_err());
    }
}
