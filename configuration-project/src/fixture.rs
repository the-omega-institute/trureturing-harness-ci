//! The inputs are the literal TestFileMap data. No host files participate.
use crate::{Check, policy, require};
use sha2::{Digest, Sha256};
use std::{cell::OnceCell, collections::BTreeMap};
use toml_edit::Document;
use trureturing_ci_detect::source_entry::RepositoryConfiguration;
use yaml_rust2::YamlLoader;

pub const INPUT: &str = include_str!("../fixtures/FILEMAP.toml");
const DOMAINS: &str = include_str!("../fixtures/domains.yaml");

#[derive(Default)]
pub struct Fixture {
    loaded: OnceCell<Result<Validated, String>>,
}

pub struct Validated {
    pub policy: RepositoryConfiguration,
    domains: BTreeMap<String, String>,
    artifacts: Document<String>,
}

fn load(map: &str, domains: &str) -> Result<RepositoryConfiguration, String> {
    RepositoryConfiguration::parse(
        map.as_bytes().to_vec(),
        domains.as_bytes().to_vec(),
        |path| Err(format!("unexpected fixture include {path}")),
    )
}

fn accepted<T>(result: Result<T, String>) -> Result<T, String> {
    result.map_err(|message| format!("repository policy load failed: {message}"))
}

fn text(bytes: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(bytes).map_err(|e| e.to_string())
}

impl Fixture {
    pub fn get(&self) -> Result<&Validated, String> {
        self.loaded
            .get_or_init(|| {
                let policy = accepted(load(INPUT, DOMAINS))?;
                let (map, domains) = policy.canonical();
                let artifacts =
                    Document::parse(text(map)?.to_owned()).map_err(|e| e.to_string())?;
                let docs = YamlLoader::load_from_str(text(domains)?).map_err(|e| e.to_string())?;
                let root = docs.first().ok_or("empty vocabulary")?;
                let records = root["domains"].as_hash().ok_or("missing domain mapping")?;
                let mut domains = BTreeMap::new();
                for (name, record) in records {
                    domains.insert(
                        name.as_str().ok_or("domain key")?.into(),
                        record["stratum"].as_str().ok_or("stratum")?.into(),
                    );
                }
                Ok(Validated {
                    policy,
                    domains,
                    artifacts,
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }
}
impl Validated {
    pub fn stratum(&self, name: &str) -> Option<&str> {
        self.domains.get(name).map(String::as_str)
    }
    fn kinds(&self) -> Result<&toml_edit::Table, String> {
        self.artifacts
            .get("evidence")
            .and_then(|item| item.get("artifact_kinds"))
            .and_then(|v| v.as_table())
            .ok_or_else(|| "missing evidence kinds".into())
    }
    pub fn supports(&self, artifact: &str, scope: &str, selector: &str) -> bool {
        self.kinds()
            .ok()
            .and_then(|k| k.get(artifact))
            .is_some_and(|a| {
                [("selectors", selector), ("path_selectors", scope)]
                    .iter()
                    .all(|(name, v)| {
                        a.get(name)
                            .and_then(|s| s.as_array())
                            .is_some_and(|xs| xs.iter().any(|x| x.as_str() == Some(*v)))
                    })
            })
    }
    fn map(&self) -> Result<&str, String> {
        text(self.policy.canonical().0)
    }
}

pub fn stable(f: &Fixture) -> Check {
    let config = f.get()?;
    let raw = config.map()?;
    let first = accepted(load(raw, DOMAINS))?;
    let second = accepted(load(raw, DOMAINS))?;
    let (map, domains) = first.canonical();
    let (next_map, next_domains) = second.canonical();
    require(
        policy::policy_snapshot(
            raw.ends_with('\n') && map == raw.as_bytes() && domains == DOMAINS.as_bytes(),
            map == next_map && domains == next_domains,
            Sha256::digest(map) == Sha256::digest(next_map)
                && Sha256::digest(domains) == Sha256::digest(next_domains),
            config.domains.len(),
            config.kinds()?.len(),
        ),
        "canonical policy bytes, hashes or vocabulary changed",
    )
}
pub fn normalize(f: &Fixture, mutate_map: bool) -> Check {
    let raw = f.get()?.map()?;
    let (map, domains) = if mutate_map {
        (
            raw.replace("schema_version = 6", "schema_version = 0x6"),
            DOMAINS.into(),
        )
    } else {
        (
            raw.into(),
            DOMAINS.replace("stratum: S0", "stratum: \"S0\""),
        )
    };
    require(
        map != raw || domains != DOMAINS,
        "unchanged normalization input",
    )?;
    let loaded = accepted(load(&map, &domains))?;
    require(
        loaded.canonical() == (raw.as_bytes(), DOMAINS.as_bytes()),
        "normalization changed the original policy",
    )
}

#[derive(Clone, Copy)]
pub enum Invalid {
    Schema,
    Unknown,
    Duplicate,
    Anchor,
    Alias,
    Tag,
    Merge,
    Profile,
}
use Invalid::*;
pub const INVALID: [Invalid; 8] = [
    Schema, Unknown, Duplicate, Anchor, Alias, Tag, Merge, Profile,
];
impl Invalid {
    pub fn documents(self, canonical: &str) -> (String, String, &'static str) {
        let mut map = canonical.to_owned();
        let mut domains = DOMAINS.to_owned();
        let marker = match self {
            Schema => {
                map = map.replace("schema_version = 6", "schema_version = 4");
                "schema_version"
            }
            Unknown => {
                map.insert_str(0, "unknown_key = true\n");
                "unknown"
            }
            Duplicate => {
                domains.push_str("domains: {}\n");
                "duplicate"
            }
            Anchor => {
                domains = domains.replace("domains:", "domains: &root");
                "anchor"
            }
            Alias => {
                domains = "domains: *root\n".into();
                "alias"
            }
            Tag => {
                domains = domains.replace("stratum: S0", "stratum: !custom S0");
                "tag"
            }
            Merge => {
                domains = domains.replace("domains:\n", "domains:\n  <<: {}\n");
                "merge"
            }
            Profile => {
                map = map.replace(
                    "profile = \"structured-json\"",
                    "profile = \"structured-toml\"",
                );
                "profile"
            }
        };
        (map, domains, marker)
    }
}
pub fn reject(f: &Fixture, bad: Invalid, via_helper: bool) -> Check {
    let (map, domains, marker) = bad.documents(f.get()?.map()?);
    let result = load(&map, &domains);
    let fault = if via_helper { accepted(result) } else { result };
    let reason = fault
        .err()
        .ok_or_else(|| format!("accepted invalid {marker} input"))?;
    require(reason.to_ascii_lowercase().contains(marker), &reason)
}
pub fn strict(
    f: &Fixture,
    pattern: &str,
    value: &str,
    admitted: bool,
    kind: &str,
    plane: &str,
    verifier: &str,
) -> Check {
    let entry = format!(
        r#"[[files]]
pattern = "{pattern}"
kind = "{kind}"
admission_plane = "{plane}"
produced_by = "none"
consumed_by = ["Lean"]
verified_by = ["{verifier}"]
artifact_id = "none"
runtime_disposition = "committed-source"
"#
    );
    let next = "[[files]]\npattern = \"tools/**\"";
    let raw = f.get()?.map()?;
    require(
        raw.matches(next).count() == 1,
        "missing insertion site in FILEMAP",
    )?;
    let loaded = accepted(load(&raw.replace(next, &(entry + next)), DOMAINS))?;
    require(
        loaded.path_rule(value)?.is_none() == admitted
            && RepositoryConfiguration::inverse(value).is_none(),
        value,
    )
}

impl Validated {
    pub fn profile(&self, kind: &str) -> Result<&str, String> {
        self.kinds()?
            .get(kind)
            .and_then(|a| a.get("profile"))
            .and_then(|p| p.as_str())
            .ok_or_else(|| format!("missing profile for {kind}"))
    }
}
