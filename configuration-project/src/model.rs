//! Exercise the same path and address policies as the repository selector.
use crate::{Check, fixture::Fixture, policy, require};
use serde::Deserialize;
use trureturing_ci_detect::{
    policy::{self as native, blueprint},
    source_entry::{RepositoryConfiguration as Repository, scoped},
};

fn valid(path: &str) -> bool {
    native::repository_path(&path.encode_utf16().collect::<Vec<_>>())
}

fn observe(ctx: &Fixture, path: &str, expected: Option<i32>, target: bool) -> Check {
    require(valid(path), path)?;
    let repo = &ctx.get()?.policy;
    let rule = repo.path_rule(path)?;
    let resolved = repo.resolves(path)?;
    if !policy::path_observation(rule, resolved, expected, target) {
        return Err(format!("{path}: rule {rule:?}, resolved {resolved}"));
    }
    Ok(())
}

pub fn content(ctx: &Fixture, value: &str) -> Check {
    observe(ctx, value, None, false)?;
    require(Repository::inverse(value).is_none(), value)
}
pub fn blocked(ctx: &Fixture, value: &str) -> Check {
    observe(ctx, value, Some(0), false)?;
    require(Repository::inverse(value).is_none(), value)
}
/// Several negative cases assert rejection without prescribing a particular rule.
pub fn invalid_path(ctx: &Fixture, value: &str) -> Check {
    let repo = &ctx.get()?.policy;
    require(
        valid(value) && repo.path_rule(value)?.is_some() && !repo.resolves(value)?,
        value,
    )
}
pub fn formal(ctx: &Fixture, path: &str, gid: &str) -> Check {
    observe(ctx, path, None, true)?;
    require(Repository::inverse(path).as_deref() == Some(gid), path)?;
    mapping(gid, path)
}

pub fn mapping(text: &str, path: &str) -> Check {
    // The GID parser checks the typed target's serialization before returning a path.
    let actual = Repository::path(text).ok_or_else(|| format!("invalid GID {text}"))?;
    require(actual == path, text)
}
pub fn invalid_gid(text: &str) -> Check {
    require(Repository::path(text).is_none(), text)
}
pub fn paths(_: &Fixture) -> Check {
    require(
        !valid("../D5/S0/Carrier/Ring.lean") && !valid(r"D5\S0\Carrier\Ring.lean"),
        "traversal or backslash accepted",
    )
}

fn direct_project(path: &str) -> bool {
    let Some(name) = path.strip_prefix("Blueprint/") else {
        return false;
    };
    blueprint::classify(
        !name.contains('/'),
        false,
        name.ends_with(".csproj"),
        name.len() > ".csproj".len(),
        false,
        false,
    ) == 2
}
pub fn ordinal(_: &Fixture) -> Check {
    require(
        direct_project("Blueprint/trureturing.content.csproj")
            && !direct_project("Blueprint/D5/Future.Content.csproj")
            && !direct_project("Blueprint/FOO.CSPROJ")
            && !valid("Blueprint/Trureturing.Content.csproj/"),
        "invalid composition root shape",
    )
}
pub fn composition(ctx: &Fixture) -> Check {
    let findings = ctx.get()?.policy.path_findings(&[
        ("Blueprint/One.csproj", "<Project />\n"),
        ("Blueprint/Two.csproj", "<Project />\n"),
    ])?;
    let (rule, path, message) = findings.first().ok_or("missing composition diagnostic")?;
    require(
        policy::single_path(findings.len(), path.as_bytes(), b"Blueprint/Two.csproj")
            && *rule == 15
            && message == "Blueprint composition root allows at most one direct .csproj",
        "unexpected Blueprint composition diagnostic",
    )
}

pub fn protected(ctx: &Fixture, path: &str) -> Check {
    content(ctx, path)?;
    let selected = scoped::protected_change(path)?.ok_or_else(|| format!("unprotected: {path}"))?;
    let first = selected.first().ok_or("empty protected change set")?;
    require(
        ctx.get()?.policy.matches(path) == 1
            && policy::single_path(selected.len(), first.as_bytes(), path.as_bytes()),
        path,
    )
}

fn parse_rule(value: &str) -> Option<u16> {
    let digits = value.strip_prefix("SL-")?;
    if !native::gid_digits(digits.as_bytes(), 3) {
        return None;
    }
    digits.parse().ok().filter(|n| policy::rule_id(*n))
}
pub fn known(number: u16, expected: bool) -> Check {
    let printed = format!("SL-{number:03}");
    require(parse_rule(&printed) == expected.then_some(number), &printed)
}
pub fn codes(_: &Fixture) -> Check {
    for value in [
        "SL-022", "SL-023", "SL-025", "SL-028", "SL-031", "SL-032", "SL-033", "SL-034",
    ] {
        require(parse_rule(value).is_some(), value)?;
    }
    for value in ["SL-024", "SL-027"] {
        require(parse_rule(value).is_none(), value)?;
    }
    let case = "D5-T0016";
    require(
        case.strip_prefix("D5-T")
            .is_some_and(|n| native::gid_digits(n.as_bytes(), 4)),
        case,
    )
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
enum ValidationProfile {
    StructuredJson,
    StructuredYaml,
    LeanModule,
    OpaqueText,
}

pub fn profiles(ctx: &Fixture) -> Check {
    let raw = ctx.get()?.profile("json")?;
    let profile = ValidationProfile::deserialize(serde::de::value::StrDeserializer::<
        serde::de::value::Error,
    >::new(raw))
    .map_err(|e| e.to_string())?;
    let label = match profile {
        ValidationProfile::StructuredJson => "structured-json",
        ValidationProfile::StructuredYaml => "structured-yaml",
        ValidationProfile::LeanModule => "lean-module",
        ValidationProfile::OpaqueText => "opaque-text",
    };
    require(
        label == "structured-json",
        "wrong structured JSON validation profile",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bootstrap_distinguishes_protected_changes_from_neighbors() {
        assert_eq!(
            scoped::protected_change("Makefile").unwrap(),
            Some(vec![String::from("Makefile")])
        );
        assert_eq!(scoped::protected_change("Makefile.local").unwrap(), None);
    }

    #[test]
    fn composition_requires_a_complete_inventory_and_uses_ordinal_order() {
        let fixture = Fixture::default();
        let policy = &fixture.get().unwrap().policy;
        let one = ("Blueprint/One.csproj", "<Project />\n");
        let two = ("Blueprint/Two.csproj", "<Project />\n");
        assert!(policy.path_findings(&[two]).unwrap().is_empty());
        assert!(policy.path_findings(&[one, one]).is_err());
        let reversed = policy.path_findings(&[two, one]).unwrap();
        assert_eq!(reversed.len(), 1);
        assert_eq!(reversed[0].0, 15);
        assert_eq!(reversed[0].1, two.0);
    }
}
