//! Utility dependencies for PullRequestLeanChecks.AddAffectedModules.
//! A malformed declaration contributes no edges, even after a valid basis.
use super::seeds;
use crate::{gid, policy};
use regex::Regex;
use std::sync::LazyLock;

pub(super) fn references(text: &str) -> Vec<String> {
    paths(text, true)
        .iter()
        .map(|path| seeds::module(path).map(|(_, name)| name))
        .collect::<Option<_>>()
        .unwrap_or_default()
}

pub(super) fn paths(text: &str, root: bool) -> Vec<String> {
    use policy::lean_plan::{ReportReferences, report_references};
    let Some(mut declaration) = header(text) else {
        return Vec::new();
    };
    match report_references(
        root,
        declaration.refutes,
        declaration.result.is_some(),
        declaration.claim.is_some(),
    ) {
        ReportReferences::All => declaration.paths,
        // UtilitySyntax requires the claim to be the last field.
        ReportReferences::Claim => declaration.paths.pop().into_iter().collect(),
        ReportReferences::None => Vec::new(),
    }
}

pub(super) struct Declaration<'a> {
    pub kind: &'a str,
    pub basis: &'a str,
    pub target: &'a str,
    pub instance: bool,
    pub premises: bool,
    pub paths: Vec<String>,
    pub references: Vec<&'a str>,
    pub refutes: bool,
    pub claim: Option<&'a str>,
    pub result: Option<&'a str>,
}

impl Declaration<'_> {
    pub(super) fn kind_id(&self) -> i32 {
        match self.kind {
            "bounded-enumeration" => 1,
            "checker" => 2,
            "numeric-reduction" => 3,
            "certified-instance" => 4,
            _ => 0,
        }
    }
}

pub(super) fn admission(text: &str) -> Option<Declaration<'_>> {
    if text != "none" {
        return declaration(text);
    }
    Some(Declaration {
        kind: "none",
        basis: "none",
        target: "none",
        instance: false,
        premises: false,
        paths: vec![],
        references: vec![],
        refutes: false,
        claim: None,
        result: None,
    })
}

/// The body begins after the full ordinary header, including its optional LF.
pub(super) fn utility_and_body(text: &str) -> Option<(Option<&str>, &str)> {
    let found = captures(text, false)?;
    Some((
        found.name("utility").map(|v| v.as_str()),
        &text[found.get(0)?.end()..],
    ))
}

pub(super) fn refutation(text: &str) -> Option<(&str, &str)> {
    let d = header(text)?;
    if !d.refutes {
        return None;
    }
    Some((d.claim?, d.result?))
}

fn header(text: &str) -> Option<Declaration<'_>> {
    // Dependency discovery only uses ordinary headers with a utility field.
    declaration(raw_header(text, false)??)
}

fn pattern(anchors: &str) -> Regex {
    Regex::new(&format!(
        concat!(
            r"\A/- GID: (?<gid>[^\n]+)\n",
            r"   generality: (?<generality>[GIE])\n",
            r"   mirror-B: (?<mirrorB>[^\n]+)\n",
            r"   mirror-E: (?<mirrorE>[^\n]+)\n",
            r"   anchors: \[(?<anchors>{})\]\n",
            r"(?:   utility: (?<utility>[^\n]*)\n)?",
            r"   digest: (?<digest>[^\n]+) -/\n?",
        ),
        anchors
    ))
    .expect("Lean header grammar")
}

pub(super) fn canonical_anchor(value: &str) -> bool {
    static ANCHOR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"\A(?:lit/[a-z]+[0-9]{4}[a-z][a-z0-9]*|",
            r"(?:lake/module|mathlib/(?:module|decl))/",
            r"[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)+)\z",
        ))
        .expect("canonical external anchor grammar")
    });
    ANCHOR.is_match(value)
}

fn captures(text: &str, wrapped: bool) -> Option<regex::Captures<'_>> {
    static ORDINARY: LazyLock<Regex> = LazyLock::new(|| pattern(r"[^\n]*"));
    static WRAPPED: LazyLock<Regex> = LazyLock::new(|| pattern(r"[^\]\n]*(?:,\n[ \t]+[^\]\n]*)+"));
    let found = if wrapped { &WRAPPED } else { &ORDINARY }.captures(text)?;
    if !policy::lean_closure::nonblank(&found["digest"].encode_utf16().collect::<Vec<_>>()) {
        return None;
    }
    if wrapped
        && !found["anchors"]
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .all(canonical_anchor)
    {
        return None;
    }
    Some(found)
}

pub(super) fn content_fields(text: &str) -> Option<(&str, &str)> {
    let found = captures(text, false)?;
    Some((
        found.name("gid")?.as_str().trim(),
        found.name("anchors")?.as_str(),
    ))
}

pub(super) fn mirror_fields(text: &str) -> Option<(&str, &str)> {
    let found = captures(text, false)?;
    Some((
        found.name("mirrorB")?.as_str().trim(),
        found.name("mirrorE")?.as_str().trim(),
    ))
}

// The outer option records header validity. A valid legacy header has no
// utility capture, while a present, empty utility is an ordinal empty string.
pub(super) fn raw_header(text: &str, wrapped: bool) -> Option<Option<&str>> {
    Some(captures(text, wrapped)?.name("utility").map(|m| m.as_str()))
}

// TryHeader(RepositoryFile) reads six lines, or seven if line six introduces
// utility. A wrapped anchor list is allowed only on the protected side.
pub(super) fn ordinary_prefix(bytes: &[u8]) -> &[u8] {
    let mut end = 0;
    for line in 0..7 {
        let rest = &bytes[end..];
        let Some(lf) = rest.iter().position(|&b| b == b'\n') else {
            return bytes;
        };
        end += lf + 1;
        if line == 5 && !rest.starts_with(b"   utility: ") {
            break;
        }
    }
    &bytes[..end]
}

pub(super) fn header_gid(bytes: &[u8]) -> Result<Option<&str>, String> {
    let prefix = crate::source_entry::process::strict(ordinary_prefix(bytes))?;
    Ok(captures(prefix, false)
        .and_then(|m| m.name("gid"))
        .map(|gid| gid.as_str().trim()))
}

pub(super) fn generality(bytes: &[u8]) -> Result<u16, String> {
    let prefix = crate::source_entry::process::strict(ordinary_prefix(bytes))?;
    Ok(captures(prefix, false).map_or(0, |m| u16::from(m["generality"].as_bytes()[0])))
}

fn declaration(text: &str) -> Option<Declaration<'_>> {
    let fields = text
        .split("; ")
        .map(|field| field.split_once('='))
        .collect::<Option<Vec<_>>>()?;
    const KEYS: [&str; 6] = ["kind", "basis", "instance", "premises", "result", "claim"];
    let ids: Vec<_> = fields
        .iter()
        .map(|(field, _)| {
            KEYS.iter()
                .position(|key| key == field)
                .unwrap_or(KEYS.len())
        })
        .collect();
    if !policy::lean_plan::utility_fields(&ids) || fields.iter().any(|(_, value)| value.is_empty())
    {
        return None;
    }
    let [(_, kind), (_, basis), optional @ ..] = fields.as_slice() else {
        return None;
    };
    if !matches!(
        *kind,
        "bounded-enumeration" | "checker" | "numeric-reduction" | "certified-instance"
    ) {
        return None;
    }

    let mut paths = Vec::new();
    let mut references = Vec::new();
    let mut reference = |value| {
        paths.push(gid::utility_declaration_path(value)?);
        references.push(value);
        Some(())
    };
    let (relation, target) = basis.split_once('=')?;
    match (relation, target) {
        ("consumer", value) => reference(value)?,
        ("refutes" | "terminal", target) => match target.split_once(':')? {
            ("gid", value) => reference(value)?,
            ("atom", id) if policy::release_hex(id.as_bytes(), true) => (),
            ("task", code) if policy::gid_digits(code.strip_prefix("D5-T")?.as_bytes(), 4) => (),
            _ => return None,
        },
        _ => return None,
    }
    for (key, value) in optional {
        if *key == "premises" {
            for premise in value.split(',') {
                reference(premise)?;
            }
        } else {
            reference(value)?;
        }
    }
    let field = |name: &str| {
        optional
            .iter()
            .find(|(key, _)| *key == name)
            .map(|&(_, value)| value)
    };
    Some(Declaration {
        kind,
        basis: relation,
        target,
        instance: field("instance").is_some(),
        premises: field("premises").is_some(),
        references,
        paths,
        refutes: basis.starts_with("refutes="),
        result: field("result"),
        claim: field("claim"),
    })
}

#[cfg(test)]
mod tests {
    use super::{generality, references};

    const GID: &str = "D5/S0/Carrier/Ring.goldenRing";

    fn header(utility: &str) -> String {
        format!(
            "/- GID: owner\n   generality: G\n   mirror-B: none\n   mirror-E: none\n   anchors: []\n   utility: {utility}\n   digest: x -/"
        )
    }

    #[test]
    fn generality_uses_only_the_ordinary_header_and_complete_digest_line() {
        let legacy = header("").replace("   utility: \n", "");
        for text in [legacy.clone(), header("not a declaration")] {
            let mut bytes = text.into_bytes();
            bytes.push(0xff);
            assert!(generality(&bytes).is_err());
            bytes.insert(bytes.len() - 1, b'\n');
            assert_eq!(generality(&bytes), Ok(71));
        }
        assert_eq!(
            generality(legacy.replace("digest: x", "digest: \u{a0}").as_bytes()),
            Ok(0)
        );
        let wrapped = legacy.replace("[]", "[lit/abc2023a,\n    lit/abc2023b]");
        assert_eq!(generality(wrapped.as_bytes()), Ok(0));
    }

    #[test]
    fn references_follow_declaration_order_with_repetitions() {
        let text = header(&format!(
            "kind=checker; basis=refutes=gid:{GID}; instance=D5/X_Frontier/Probe._x2; premises=D5/S3/Zeros/GRH.α,{GID},{GID}; result=D5/S1/A/R.界; claim=D5/S0/A/C.z"
        ));
        assert_eq!(
            references(&text),
            [
                "D5.S0.Carrier.Ring",
                "D5.X_Frontier.Probe",
                "D5.S3.Zeros.GRH",
                "D5.S0.Carrier.Ring",
                "D5.S0.Carrier.Ring",
                "D5.S1.A.R",
                "D5.S0.A.C",
            ]
        );
    }

    #[test]
    fn non_gid_targets_are_checked_but_only_optional_gids_add_edges() {
        for (kind, target) in [
            ("bounded-enumeration", "terminal=task:D5-T0000".to_owned()),
            (
                "certified-instance",
                format!("refutes=atom:{}", "af01".repeat(16)),
            ),
        ] {
            let text = header(&format!("kind={kind}; basis={target}; claim={GID}"));
            assert_eq!(references(&text), ["D5.S0.Carrier.Ring"]);
        }
        for target in [
            format!("refutes=atom:{}", "A".repeat(64)),
            format!("terminal=atom:{}", "0".repeat(63)),
            "terminal=task:D5-T123４".into(),
            "refutes=task:D5-T00000".into(),
            format!("consumer=gid:{GID}"),
            format!("terminal={GID}"),
        ] {
            let text = header(&format!("kind=checker; basis={target}; result={GID}"));
            assert!(references(&text).is_empty(), "{target}");
        }
    }

    #[test]
    fn invalid_late_fields_discard_every_reference() {
        let valid = format!("kind=numeric-reduction; basis=consumer={GID}");
        assert_eq!(references(&header(&valid)), ["D5.S0.Carrier.Ring"]);
        for suffix in [
            format!("; claim={GID}; result={GID}"),
            format!("; instance={GID}; instance={GID}"),
            format!("; premises={GID},"),
            format!("; premises={GID}, {GID}"),
            format!("; result={GID},{GID}"),
            format!("; result={GID}; claim=D5/S0/Carrier/Ring"),
            format!("; other={GID}"),
            format!(";claim={GID}"),
            "; claim=D5/E/kernels/Foo.value--json".into(),
            "; claim=D5/S0/A/A/B.x".into(),
            "; claim=D5/S0/A/B.Ⅷ".into(),
            "; claim=D5/S0/A/B.𐐀".into(),
            "; claim=D5/S0/A/B.α\u{345}".into(),
        ] {
            assert!(
                references(&header(&format!("{valid}{suffix}"))).is_empty(),
                "{suffix}"
            );
        }
    }

    #[test]
    fn only_an_ordinary_header_at_byte_zero_with_a_nonblank_digest_counts() {
        let text = header(&format!("kind=checker; basis=consumer={GID}"));
        let greedy = text.replace("x -/", "  -/ later -/suffix");
        assert_eq!(references(&greedy), ["D5.S0.Carrier.Ring"]);
        for malformed in [
            format!("\u{feff}{text}"),
            text.replace('\n', "\r\n"),
            text.replace("[]", "[a,\n    b]"),
            text.replace("G\n", "g\n"),
            text.replace("x -/", "\u{3000}\t -/"),
            text.replace("checker", "Checker"),
            text.replace("; ", ";  "),
            header("none"),
            header("EDIT-ME"),
            header(""),
        ] {
            assert!(references(&malformed).is_empty(), "{malformed}");
        }
    }
}
