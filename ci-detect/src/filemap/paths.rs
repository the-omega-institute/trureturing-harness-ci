use super::{
    ROOT, Registry, Result,
    conform::{Candidate, EXPERIMENTAL, Finding, REPORTS, add, is_policy_path, registration},
    entry::{Entry, Kind, Plane},
    facts::read_bytes,
};
use crate::policy::{self, EvidenceScope, Registration};
use regex::Regex;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};
use yaml_rust2::parser::{Event, EventReceiver, Parser};

#[derive(Default)]
struct Events(Vec<Event>);

impl EventReceiver for Events {
    fn on_event(&mut self, event: Event) {
        self.0.push(event);
    }
}

pub(super) const DOMAIN_PATH: &str = "Meta/domains.yaml";
pub(super) type Domains = HashMap<String, String>;

enum YamlNode {
    Mapping(Vec<(YamlNode, YamlNode)>),
    Scalar(String),
    Sequence,
}

fn node(events: &mut std::vec::IntoIter<Event>, depth: usize) -> Result<YamlNode> {
    if depth > 128 {
        return Err("domain vocabulary nesting exceeds 128 levels.".into());
    }
    match events.next() {
        Some(Event::Scalar(value, ..)) => Ok(YamlNode::Scalar(value)),
        Some(Event::MappingStart(..)) => {
            let mut fields = Vec::new();
            while !matches!(events.as_slice().first(), Some(Event::MappingEnd)) {
                fields.push((node(events, depth + 1)?, node(events, depth + 1)?));
            }
            events.next();
            Ok(YamlNode::Mapping(fields))
        }
        Some(Event::SequenceStart(..)) => {
            while !matches!(events.as_slice().first(), Some(Event::SequenceEnd)) {
                node(events, depth + 1)?;
            }
            events.next();
            Ok(YamlNode::Sequence)
        }
        _ => Err("domain vocabulary must contain exactly one mapping document.".into()),
    }
}

fn scalar(value: YamlNode, location: &str) -> Result<String> {
    match value {
        YamlNode::Scalar(value) => Ok(value),
        _ => Err(format!("{location} must be a scalar.")),
    }
}

fn mapping(value: YamlNode, location: &str) -> Result<Vec<(String, YamlNode)>> {
    let YamlNode::Mapping(fields) = value else {
        return Err(format!("{location} must be a mapping."));
    };
    let mut names = HashSet::new();
    fields
        .into_iter()
        .map(|(key, value)| {
            let key = scalar(key, &format!("{location} key"))?;
            if key == "<<" {
                return Err(format!("YAML merge key is forbidden at {location}."));
            }
            if !names.insert(key.clone()) {
                return Err(format!("Duplicate key {key}"));
            }
            Ok((key, value))
        })
        .collect()
}

fn exact(fields: &[(String, YamlNode)], expected: &[&str], location: &str) -> Result<()> {
    let unknown: Vec<_> = fields
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|name| !expected.contains(name))
        .collect();
    let missing: Vec<_> = expected
        .iter()
        .copied()
        .filter(|expected| !fields.iter().any(|(name, _)| name == expected))
        .collect();
    if unknown.is_empty() && missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{location} has unknown keys [{}] or missing keys [{}].",
            unknown.join(", "),
            missing.join(", ")
        ))
    }
}

pub(super) fn parse_domains(bytes: &[u8]) -> Result<Domains> {
    let text = std::str::from_utf8(bytes).map_err(|error| {
        let index = error.valid_up_to();
        let invalid = bytes[index..index + error.error_len().unwrap_or(bytes.len() - index)].iter()
            .map(|byte| format!("[{byte:02X}]")).collect::<String>();
        format!("Unable to translate bytes {invalid} at index {index} from specified code page to Unicode.")
    })?;
    let mut parser = Parser::new_from_str(text.trim_start_matches('\u{feff}'));
    let mut events = Events::default();
    parser
        .load(&mut events, true)
        .map_err(|error| match error.info() {
            "while parsing a node, did not find expected node content" => {
                "While parsing a node, did not find expected node content.".to_owned()
            }
            _ => error.to_string(),
        })?;
    for event in &events.0 {
        match event {
            Event::Alias(_) => return Err("YAML alias is forbidden in domains.yaml.".into()),
            Event::Scalar(_, _, anchor, tag)
            | Event::MappingStart(anchor, tag)
            | Event::SequenceStart(anchor, tag) => {
                if *anchor != 0 {
                    return Err("YAML anchor is forbidden in domains.yaml.".into());
                }
                if tag.as_ref().is_some_and(|tag| {
                    !matches!(
                        (tag.handle.as_str(), tag.suffix.as_str()),
                        ("!", "") | ("", "?")
                    )
                }) {
                    return Err("YAML custom tag is forbidden in domains.yaml.".into());
                }
            }
            _ => {}
        }
    }
    let mut events = events.0.into_iter();
    events.next(); // StreamStart
    let mut root = if matches!(events.next(), Some(Event::DocumentStart)) {
        let root = node(&mut events, 0)?;
        if matches!(events.as_slice(), [Event::DocumentEnd, Event::StreamEnd])
            && matches!(root, YamlNode::Mapping(_))
        {
            mapping(root, "domain vocabulary root")?
        } else {
            return Err("domain vocabulary must contain exactly one mapping document.".into());
        }
    } else {
        return Err("domain vocabulary must contain exactly one mapping document.".into());
    };
    exact(&root, &["domains"], "domain vocabulary root")?;

    let rows = mapping(root.pop().unwrap().1, "domains")?;
    let mut domains = Domains::new();
    let mut seen = HashSet::new();
    let mut definitions = Vec::new();
    for (name, fields) in rows {
        let location = format!("domain {name}");
        let fields = mapping(fields, &location)?;
        exact(&fields, &["stratum", "definition"], &location)?;
        let mut values: HashMap<_, _> = fields.into_iter().collect();
        let stratum = scalar(
            values.remove("stratum").unwrap(),
            &format!("{location} stratum"),
        )?;
        let definition = scalar(
            values.remove("definition").unwrap(),
            &format!("{location} definition"),
        )?;
        if !camel(name.strip_suffix('\n').unwrap_or(&name))
            || !is_stratum(&stratum)
            || definition.trim().is_empty()
        {
            return Err(format!("Invalid domain entry: {name}."));
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(format!("Duplicate or case-colliding domain: {name}."));
        }
        definitions.push((name.clone(), definition));
        domains.insert(name, stratum);
    }
    if domains.is_empty() {
        return Err("Domain vocabulary must not be empty.".into());
    }
    definitions.sort_by(|(a, _), (b, _)| super::ordinal(a, b));
    for (name, definition) in definitions {
        if definition.trim() != definition
            || definition.contains(['\r', '\n', ':', '#'])
            || matches!(definition.as_str(), "null" | "~" | "[]")
        {
            return Err(format!(
                "Domain {name} definition is not a canonical plain scalar."
            ));
        }
    }
    Ok(domains)
}

pub(super) fn read_domains() -> Result<Result<Domains>> {
    Ok(parse_domains(&read_bytes(DOMAIN_PATH)?))
}

pub(super) fn inspect(
    candidate: &Candidate,
    domains: Result<Domains>,
    findings: &mut Vec<Finding>,
) {
    match domains {
        Ok(domains) => {
            for row in candidate.selected() {
                let path = &row.path;
                if let Err(message) =
                    validate(path, candidate.matches(path), candidate.registry, &domains)
                {
                    add(findings, "FILEMAP-PATH-POLICY", path, message);
                }
            }
        }
        Err(message) => add(findings, "FILEMAP-POLICY-INVALID", ROOT, message),
    }
}

fn camel(value: &str) -> bool {
    policy::coordinate_segment(value.as_bytes(), true)
}

fn is_stratum(value: &str) -> bool {
    matches!(value, "S0" | "S1" | "S2" | "S3" | "S4")
}

fn special(value: &str) -> bool {
    matches!(value, "X_Assumptions" | "X_Certificates" | "X_Frontier")
}

fn safe(value: &str) -> bool {
    policy::coordinate_segment(value.as_bytes(), false)
}

fn formal(parts: &[&str]) -> bool {
    let Some((module, prefix)) = parts.split_last() else {
        return false;
    };
    if !camel(module) {
        return false;
    }
    match prefix {
        [zone] => special(zone),
        [stratum, buckets @ ..] => {
            is_stratum(stratum)
                && !buckets.is_empty()
                && buckets.iter().all(|part| camel(part))
                && buckets.windows(2).all(|pair| pair[0] != pair[1])
        }
        [] => false,
    }
}

fn controlled(parts: &[&str], domains: &Domains) -> bool {
    matches!(parts, [stratum, domain, ..] if domains.get(*domain).is_some_and(|value| value == stratum))
}

#[cfg(test)]
mod coordinate_tests {
    use super::*;

    #[test]
    fn external_material_overrides_registration_and_report_exceptions_are_narrow() {
        for path in [
            "experiments/new/probe.py",
            "Evidence/D5/experiments/D5-X0001.run.json",
            "docs/reports/new/README.md",
            "docs/reports/licenses/results.json",
            "docs/reports/new/results-LICENSE.json",
            "docs/reports/NOTICE/draft.txt",
            "docs/reports/new/data.txt",
            "docs/reports/new/LICENSE.TXT",
        ] {
            for count in [0, 1, 2] {
                assert!(
                    matches!(registration(path, count), Registration::External),
                    "{path}"
                );
            }
        }
        for path in [
            "docs/reports/README.md",
            "docs/reports/licenses/third-party.md",
            "docs/reports/library-notice.txt",
            "docs/reports/new/License-MIT.txt",
        ] {
            assert!(matches!(registration(path, 0), Registration::MissingReport));
            assert!(matches!(registration(path, 1), Registration::Unique));
            assert!(matches!(registration(path, 2), Registration::Ambiguous));
        }
        assert!(matches!(
            registration("experiments-old/probe.py", 0),
            Registration::Missing
        ));
    }

    #[test]
    fn coordinate_segments_match_the_original_byte_predicates() {
        let compare = |value: &str| {
            let original_camel = value.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
                && value.bytes().all(|b| b.is_ascii_alphanumeric());
            let original_safe = !matches!(value, "" | "." | "..")
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'));
            assert_eq!(camel(value), original_camel, "{value:?}");
            assert_eq!(safe(value), original_safe, "{value:?}");
        };
        for a in 0..=127 {
            for b in 0..=127 {
                compare(std::str::from_utf8(&[a, b]).unwrap());
            }
        }
        for value in [
            "",
            ".",
            "..",
            "D5",
            "X_Frontier",
            "Foo-Bar",
            "A\u{e9}",
            "Good/../Bad",
        ] {
            compare(value);
        }
    }

    #[test]
    fn evidence_scope_requires_the_right_depth_and_formal_domain() {
        use policy::evidence_scope;
        assert!(matches!(
            evidence_scope(2, true, false, false, false),
            EvidenceScope::Experiments
        ));
        assert!(matches!(
            evidence_scope(2, false, true, false, false),
            EvidenceScope::Kernels
        ));
        assert!(matches!(
            evidence_scope(2, false, false, true, false),
            EvidenceScope::Special
        ));
        assert!(matches!(
            evidence_scope(3, false, false, false, true),
            EvidenceScope::Formal
        ));
        assert!(matches!(
            evidence_scope(3, true, false, false, false),
            EvidenceScope::Invalid
        ));
        assert!(matches!(
            evidence_scope(2, false, false, false, true),
            EvidenceScope::Invalid
        ));
        assert!(!formal(&["S1", "Phase", "Phase", "Basic"]));
        assert!(formal(&["S1", "Phase", "Basic"]));
    }
}

enum Coordinate<'a> {
    Formal(Vec<&'a str>),
    Evidence {
        parts: Vec<&'a str>,
        selector: &'a str,
        kind: &'a str,
    },
    Library(Option<&'a str>),
    Other,
}

static CHRONICLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\AChronicle/[0-9]{4}/[0-9]{2}/[0-9]{2}-([A-Za-z0-9_.-]+)\.md\z").unwrap()
});
static PAPER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\APapers/(?:recipes/D5-P[0-9]{3}\.yaml|frozen/D5-P[0-9]{3}/manifest\.sha256)\z")
        .unwrap()
});
static EXPERIMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\AD5-X[0-9]{4}\z").unwrap());
static ARTIFACT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\A[a-z][a-z0-9-]*\z").unwrap());
static FUTURE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A((?:Blueprint/|Evidence/)?)(D[0-9]+)/").unwrap());

const NOT_SEMANTIC: &str = "path is not a canonical semantic artifact";

fn coordinate(
    path: &str,
) -> Option<std::result::Result<Coordinate<'_>, (&'static str, &'static str)>> {
    for (prefix, suffix, label) in [
        ("D5/", ".lean", "formal"),
        ("Blueprint/", ".md", "Blueprint"),
    ] {
        if let Some(relative) = path.strip_prefix(prefix) {
            let relative = if label == "Blueprint" {
                relative.strip_prefix("D5/")
            } else {
                Some(relative)
            };
            let Some(stem) = relative.and_then(|relative| relative.strip_suffix(suffix)) else {
                return Some(Err((label, NOT_SEMANTIC)));
            };
            let parts: Vec<_> = stem.split('/').collect();
            return Some(if formal(&parts) {
                Ok(Coordinate::Formal(parts))
            } else {
                let reason = if label == "formal" && !module_camel(path) {
                    "formal module must be CamelCase"
                } else {
                    "formal address must be Sn/Domain[/SubDomain...]/Module or X_Zone/Module"
                };
                Err((label, reason))
            });
        }
    }
    if let Some(relative) = path.strip_prefix("Evidence/") {
        let label = "Evidence";
        let Some(relative) = relative.strip_prefix("D5/") else {
            return Some(Err((label, NOT_SEMANTIC)));
        };
        let mut parts: Vec<_> = relative.split('/').collect();
        let filename: Vec<_> = parts.pop().unwrap().split('.').collect();
        let [module, selector, kind] = filename.as_slice() else {
            return Some(Err((label, "Evidence filename needs module.selector.kind")));
        };
        let module_valid = match parts.as_slice() {
            ["experiments"] => EXPERIMENT.is_match(module),
            ["kernels"] => camel(module),
            _ => {
                parts.push(module);
                let valid = formal(&parts);
                parts.pop();
                valid
            }
        };
        if module_valid
            && safe(selector)
            && ARTIFACT.is_match(kind)
            && !relative.contains("--")
            && !kind.starts_with('-')
        {
            parts.push(module);
            return Some(Ok(Coordinate::Evidence {
                parts,
                selector,
                kind,
            }));
        }
        return Some(Err((
            label,
            if module_camel(path) {
                NOT_SEMANTIC
            } else {
                "formal module must be CamelCase"
            },
        )));
    }
    if path.starts_with("Chronicle/") {
        let valid = CHRONICLE
            .captures(path)
            .is_some_and(|capture| safe(&capture[1]) && !capture[1].contains("--"));
        return Some(
            valid
                .then_some(Coordinate::Other)
                .ok_or(("Chronicle", NOT_SEMANTIC)),
        );
    }
    if let Some(relative) = path.strip_prefix("Library/") {
        let library = relative
            .strip_suffix(".md")
            .and_then(|stem| stem.split_once('/'))
            .filter(|(_, note)| safe(note) && !note.contains("--"))
            .and_then(|(bucket, _)| {
                if bucket == "notes" {
                    Some(None)
                } else if camel(bucket) && !bucket.eq_ignore_ascii_case("notes") {
                    Some(Some(bucket))
                } else {
                    None
                }
            });
        return Some(
            library
                .map(Coordinate::Library)
                .ok_or(("Library", NOT_SEMANTIC)),
        );
    }
    path.starts_with("Papers/").then(|| {
        PAPER
            .is_match(path)
            .then_some(Coordinate::Other)
            .ok_or(("Papers", NOT_SEMANTIC))
    })
}

fn module_camel(path: &str) -> bool {
    camel(path.rsplit('/').next().unwrap().split('.').next().unwrap())
}

fn allows(coordinate: Coordinate, registry: &Registry, domains: &Domains) -> bool {
    match coordinate {
        Coordinate::Formal(parts) => !is_stratum(parts[0]) || controlled(&parts, domains),
        Coordinate::Evidence {
            parts,
            selector,
            kind,
        } => {
            let zone = parts.first().copied().unwrap_or_default();
            let scope = match policy::evidence_scope(
                parts.len(),
                zone == "experiments",
                zone == "kernels",
                special(zone),
                controlled(&parts, domains),
            ) {
                EvidenceScope::Experiments => "experiments",
                EvidenceScope::Kernels => "kernels",
                EvidenceScope::Special => "special",
                EvidenceScope::Formal => "formal",
                EvidenceScope::Invalid => return false,
            };
            registry.evidence.iter().any(|artifact| {
                artifact.name == kind
                    && artifact.selectors.contains(selector)
                    && artifact.scopes.contains(scope)
            })
        }
        Coordinate::Library(bucket) => bucket.is_none_or(|bucket| domains.contains_key(bucket)),
        Coordinate::Other => true,
    }
}

const EXPLICIT: &[&str] = &[
    "Meta/domains.yaml",
    "Meta/BACKFILL.yaml",
    ROOT,
    "Library/queries.yaml",
    "D5/X_Assumptions/REGISTRY.md",
    "D5/X_Frontier/HeartsAuthorizations.md",
    "Golden/gate-authority-roots.toml",
    ".github/actions/lean-cache-produce/action.yml",
    ".github/workflows/lean-cache-publish.yml",
    ".github/workflows/truth-release-publish.yml",
    ".github/workflows/ci-publication-verify.yml",
    ".github/workflows/lean-analysis-fixtures.yml",
    ".github/CODEOWNERS",
];
const PREFIXES: &[&str] = &[
    "src/",
    "tools/",
    "skills/",
    ".codex/skills/",
    REPORTS,
    "docs/develop/theory/",
    "Meta/Digestion/backfill/",
    "docs/develop/spec/",
];
static PROBLEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\AProblems/[a-z0-9]+(?:-[a-z0-9]+)*\.md\n?\z").unwrap());
static FROZEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\AGolden/Frozen/state/(?:[A-Z][A-Za-z0-9_]*/)*[A-Z][A-Za-z0-9_]*\.lean\.json\z")
        .unwrap()
});
static PROJECTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\AGolden/Projection/[A-Za-z0-9_-]+\.json\z").unwrap());
static CI_WORKFLOW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\A\.github/workflows/ci-[a-z0-9-]+\.yml\n?\z").unwrap());

fn opaque_digest(path: &str) -> bool {
    path.strip_prefix("Meta/Digestion/atoms/sha256/")
        .is_some_and(|digest| {
            let digest = digest.strip_suffix('\n').unwrap_or(digest);
            digest.len() == 64
                && digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        })
}

fn validate(path: &str, matches: &[&Entry], registry: &Registry, domains: &Domains) -> Result<()> {
    let entry = match registration(path, matches.len()) {
        Registration::External => return Err(EXPERIMENTAL.into()),
        Registration::Unique => matches[0],
        _ => {
            return Err(format!(
                "path must match exactly one FILEMAP entry; matches={}",
                matches.len()
            ));
        }
    };
    if crate::policy::filemap_exact_entry(
        !path.contains('/'),
        path.starts_with("agents/"),
        entry.pattern() == path,
    ) {
        return Err("root files and agent charters require an exact FILEMAP entry".into());
    }
    if path.starts_with("strict/") {
        return if crate::policy::filemap_strict_source(
            path.ends_with(".lean"),
            entry.kind == Kind::Truth,
            entry.plane == Plane::Content,
            entry.consumers.iter().any(|name| name == "Lean"),
            entry.verifies("lean-build"),
            entry.row.runtime_disposition == "committed-source",
        ) {
            Ok(())
        } else {
            Err("strict sources must be Lean-verified mathematical source files".into())
        };
    }

    if entry.pattern() == path
        && ![
            "D5/",
            "Blueprint/",
            "Evidence/",
            "Library/",
            "Papers/",
            "Chronicle/",
            "Meta/Digestion/",
            "Golden/",
        ]
        .iter()
        .any(|prefix| path.starts_with(prefix))
        && (!path.starts_with("Reg/")
            || matches!(path, "Reg/lakefile.toml" | "Reg/lake-manifest.json"))
    {
        return Ok(());
    }
    if let Some(relative) = path.strip_prefix("Reg/") {
        let valid = if relative.starts_with("D5/") {
            matches!(coordinate(relative), Some(Ok(Coordinate::Formal(parts))) if !is_stratum(parts[0]) || controlled(&parts, domains))
                && validate(relative, &registry.matches(relative), registry, domains).is_ok()
        } else {
            relative
                .strip_prefix("Support/")
                .or_else(|| relative.strip_prefix("Catalogs/"))
                .and_then(|stem| stem.strip_suffix(".lean"))
                .is_some_and(|stem| {
                    stem.split('/')
                        .all(|part| camel(part.strip_suffix('\n').unwrap_or(part)))
                })
        };
        return if valid {
            Ok(())
        } else {
            Err("noncanonical Reg declaration artifact".into())
        };
    }

    if EXPLICIT.contains(&path)
        || PREFIXES.iter().any(|prefix| path.starts_with(prefix))
        || is_policy_path(path)
        || PROBLEM.is_match(path)
        || FROZEN.is_match(path)
        || PROJECTION.is_match(path)
        || path.starts_with("docs/develop/archive/theory/") && path.ends_with(".md")
        || opaque_digest(path)
        || CI_WORKFLOW.is_match(path)
    {
        return Ok(());
    }
    if let Some(parts) = FUTURE.captures(path) {
        if &parts[2] != "D5" {
            let equivalent = format!("{}D5/{}", &parts[1], &path[parts.get(0).unwrap().end()..]);
            if matches!(coordinate(&equivalent), Some(Ok(_))) {
                return Ok(());
            }
        }
    }
    if let Some(leaf) = path.strip_prefix("Blueprint/") {
        if leaf
            .strip_suffix(".scribe.cs")
            .is_some_and(|stem| matches!(coordinate(&format!("Blueprint/{stem}.md")), Some(Ok(_))))
            || (!leaf.contains('/')
                && (matches!(leaf, "Program.cs" | "packages.lock.json")
                    || leaf
                        .strip_suffix(".csproj")
                        .is_some_and(|name| !name.is_empty())))
        {
            return Ok(());
        }
    }
    match coordinate(path) {
        Some(Ok(coordinate)) => {
            if allows(coordinate, registry, domains) {
                Ok(())
            } else {
                Err(
                    "path is outside the FILEMAP Evidence policy or controlled domain vocabulary"
                        .into(),
                )
            }
        }
        Some(Err((label, reason))) => Err(format!("noncanonical {label} artifact: {reason}")),
        None => Err(match path.split('/').next().unwrap() {
            ".github" => "unknown GitHub control artifact",
            "Meta" => "unknown Meta artifact",
            "tools" => "unknown tools artifact",
            _ => "unknown top-level artifact",
        }
        .into()),
    }
}
