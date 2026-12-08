use std::{cmp::Ordering, error::Error, fs, path::Path};

mod decision;
mod project;
mod symbols;
mod tower;
mod yaml;

type Failure = Box<dyn Error>;

fn ordinal(a: &str, b: &str) -> Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

// File.ReadAllText uses BOM detection and replacement fallbacks on malformed code units.
fn decode(bytes: &[u8]) -> String {
    for (bom, big) in [
        (&[0, 0, 0xfe, 0xff][..], true),
        (&[0xff, 0xfe, 0, 0][..], false),
    ] {
        if let Some(bytes) = bytes.strip_prefix(bom) {
            return bytes
                .chunks(4)
                .map(|chunk| {
                    let Ok(unit) = chunk.try_into() else {
                        return char::REPLACEMENT_CHARACTER;
                    };
                    let code = if big {
                        u32::from_be_bytes(unit)
                    } else {
                        u32::from_le_bytes(unit)
                    };
                    char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
                })
                .collect();
        }
    }
    for (bom, big) in [(&[0xfe, 0xff][..], true), (&[0xff, 0xfe][..], false)] {
        if let Some(bytes) = bytes.strip_prefix(bom) {
            let mut units = bytes.chunks_exact(2);
            let odd = !units.remainder().is_empty();
            let mut text: String = char::decode_utf16(units.by_ref().map(|chunk| {
                let unit = [chunk[0], chunk[1]];
                if big {
                    u16::from_be_bytes(unit)
                } else {
                    u16::from_le_bytes(unit)
                }
            }))
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
            if odd {
                text.push(char::REPLACEMENT_CHARACTER);
            }
            return text;
        }
    }
    String::from_utf8_lossy(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes)).into_owned()
}

pub fn inspect_policy(
    host: &Path,
    read: impl Fn(&str) -> Result<Vec<u8>, Box<dyn Error>>,
) -> Result<Vec<String>, Box<dyn Error>> {
    let read_text = |path: &str| read(path).map(|bytes| decode(&bytes));
    let mut findings = tower::inspect(&read_text("tools/TOWER.yaml")?)
        .unwrap_or_else(|error| vec![format!("TOWER: {error}")]);
    let version = project::version(&decode(&fs::read(host.join("Directory.Packages.props"))?))?;
    for (name, require_guid) in [
        ("StrataLint.Engine", true),
        ("StrataLint.Scribe", true),
        ("StrataLint.Cli", false),
    ] {
        let directory = format!("tools/{name}");
        let xml = read_text(&format!("{directory}/{name}.csproj"))?;
        let project = project::project(&xml, require_guid)?;
        let json = read_text(&format!("{directory}/packages.lock.json"))?;
        let lock = project::lock(&json, &version)?;
        findings.extend(
            project
                .into_iter()
                .chain(lock)
                .map(|finding| format!("{name}: {finding}")),
        );
    }
    for name in [
        "BannedSymbols.txt",
        "BannedSymbols.Determinism.txt",
        "BannedSymbols.Guid.txt",
    ] {
        let source = read_text(&format!("tools/Architecture/{name}"))?;
        if !symbols::matches(name, &source) {
            findings.push(format!("{name}: symbol matrix is not canonical"));
        }
    }
    findings.sort_by(|a, b| ordinal(a, b));
    Ok(findings)
}
