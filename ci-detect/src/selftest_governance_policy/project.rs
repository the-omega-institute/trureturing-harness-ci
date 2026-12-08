use super::{
    Failure,
    decision::{Reference, analyzer_reference, valid_includes},
};
use roxmltree::{Document, Node, ParsingOptions};
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use std::fmt;

const PACKAGE: &str = "Microsoft.CodeAnalysis.BannedApiAnalyzers";
const DENYLISTS: [&str; 3] = [
    "../Architecture/BannedSymbols.txt",
    "../Architecture/BannedSymbols.Determinism.txt",
    "../Architecture/BannedSymbols.Guid.txt",
];

fn xml(text: &str) -> Result<Document<'_>, Failure> {
    Ok(Document::parse_with_options(
        text,
        ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )?)
}

fn attribute<'doc, 'input>(node: Node<'doc, 'input>, name: &str) -> Option<&'doc str> {
    node.attributes()
        .find(|attr| attr.namespace().is_none() && attr.name() == name)
        .map(|attr| attr.value())
}

fn includes<'doc, 'input: 'doc>(
    document: &'doc Document<'input>,
    element: &'static str,
    include: &'static str,
) -> impl Iterator<Item = Node<'doc, 'input>> {
    document.descendants().filter(move |node| {
        node.is_element()
            && node.tag_name().namespace().is_none()
            && node.tag_name().name() == element
            && attribute(*node, "Include") == Some(include)
    })
}

pub(super) fn version(text: &str) -> Result<String, Failure> {
    let doc = xml(text)?;
    let mut versions = includes(&doc, "PackageVersion", PACKAGE);
    let first = versions
        .next()
        .and_then(|node| attribute(node, "Version"))
        .filter(|v| !v.is_empty());
    match (first, versions.next()) {
        (Some(version), None) => Ok(version.to_owned()),
        _ => Err(format!("expected exactly one central version for {PACKAGE}").into()),
    }
}

pub(super) fn project(text: &str, require_guid: bool) -> Result<Vec<String>, Failure> {
    let doc = xml(text)?;
    let refs: Vec<_> = includes(&doc, "PackageReference", PACKAGE).collect();
    let private = refs
        .first()
        .and_then(|node| attribute(*node, "PrivateAssets"))
        == Some("all");
    let mut findings = match analyzer_reference(refs.len(), private) {
        Reference::WrongCount => vec![format!("expected exactly one {PACKAGE} PackageReference")],
        Reference::PrivateAssets => vec![format!(
            "{PACKAGE} PackageReference must set PrivateAssets=all"
        )],
        Reference::Accepted => vec![],
    };
    for path in DENYLISTS {
        let required = require_guid || path != DENYLISTS[2];
        if !valid_includes(includes(&doc, "AdditionalFiles", path).count(), required) {
            findings.push(if required {
                format!("expected exactly one AdditionalFiles include for {path}")
            } else {
                format!("CLI must not include {path}")
            });
        }
    }
    Ok(findings)
}

// JsonElement.EnumerateObject retains duplicate framework names whereas TryGetProperty returns the last match.
struct Properties<'a>(Vec<(String, &'a RawValue)>);

impl<'de> Deserialize<'de> for Properties<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor;
        impl<'de> Visitor<'de> for ObjectVisitor {
            type Value = Properties<'de>;
            fn expecting(&self, fmt: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt.write_str("a JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Properties(entries))
            }
        }
        deserializer.deserialize_map(ObjectVisitor)
    }
}

impl<'a> Properties<'a> {
    fn get(&self, name: &str) -> Option<&'a RawValue> {
        self.0
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| *value)
    }
}

// System.Text.Json's default maximum document depth is 64. RawValue handles JSON syntax.
fn check_depth(text: &str) -> Result<(), Failure> {
    let mut depth = 0usize;
    let mut string = false;
    let mut escaped = false;
    for byte in text.bytes() {
        if escaped {
            escaped = false;
        } else if byte == b'\\' && string {
            escaped = true;
        } else if byte == b'"' {
            string = !string;
        } else if !string {
            match byte {
                b'{' | b'[' => {
                    depth += 1;
                    if depth > 64 {
                        return Err("JSON document exceeds maximum depth 64".into());
                    }
                }
                b'}' | b']' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    Ok(())
}

pub(super) fn lock(text: &str, version: &str) -> Result<Vec<String>, Failure> {
    check_depth(text)?;
    let document: Properties = serde_json::from_str(text)?;
    let missing = || vec!["lock file is missing framework dependencies".to_owned()];
    let Some(deps) = document
        .get("dependencies")
        .filter(|value| value.get().starts_with('{'))
    else {
        return Ok(missing());
    };
    let frameworks: Properties = serde_json::from_str(deps.get())?;
    if frameworks.0.is_empty() {
        return Ok(missing());
    }
    let mut findings = Vec::new();
    for (name, value) in frameworks.0 {
        let framework: Properties = serde_json::from_str(value.get())?;
        let Some(package) = framework.get(PACKAGE) else {
            findings.push(format!(
                "lock file framework {name} is missing direct {PACKAGE} dependency"
            ));
            continue;
        };
        let package: Properties = serde_json::from_str(package.get())?;
        let requested = format!("[{version}, )");
        for (key, expected) in [
            ("type", "Direct"),
            ("requested", requested.as_str()),
            ("resolved", version),
        ] {
            let value = package
                .get(key)
                .map(|raw| serde_json::from_str::<Option<String>>(raw.get()))
                .transpose()?
                .flatten();
            if value.as_deref() != Some(expected) {
                let actual = value.as_deref().unwrap_or("missing");
                findings.push(format!(
                    "locked {PACKAGE} {key} is {actual}, expected {expected}"
                ));
            }
        }
    }
    Ok(findings)
}
