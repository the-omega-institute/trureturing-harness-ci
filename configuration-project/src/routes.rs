//! The synthetic policy routes to an address before any artifact exists.
//! Admission of a repository file is a separate operation.
use crate::{
    Check,
    fixture::{Fixture, Validated},
    policy::{self, Route},
    require,
};
use serde::{Deserialize, Serialize};
use trureturing_ci_detect::source_entry::RepositoryConfiguration as Codec;
use yaml_rust2::parser::{Event, Parser};

const NONFORMAL: &str = "subdomain is only allowed for F, B, or formal E manifests";
type Input<'a> = (&'a str, &'a str, &'a str, &'a str, &'a str, &'a str);

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct Manifest {
    theory: String,
    plane: String,
    domain: String,
    module: String,
    generality: String,
    selector: String,
    artifact: String,
    tag: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    subdomain: Option<String>,
}

fn yaml(text: &str) -> Result<serde_json::Value, String> {
    let mut parser = Parser::new_from_str(text);
    let mut next = || {
        parser
            .next_token()
            .map(|(event, _)| event)
            .map_err(|e| e.to_string())
    };
    for expected in [
        Event::StreamStart,
        Event::DocumentStart,
        Event::MappingStart(0, None),
    ] {
        require(next()? == expected, "manifest YAML must be one mapping")?;
    }
    let mut fields = serde_json::Map::new();
    loop {
        let key = match next()? {
            Event::MappingEnd => break,
            Event::Scalar(s, _, 0, None) if s != "<<" => s,
            _ => return Err("invalid manifest key".into()),
        };
        let Event::Scalar(value, _, 0, None) = next()? else {
            return Err("invalid manifest value".into());
        };
        require(
            fields.insert(key, value.into()).is_none(),
            "duplicate manifest keys",
        )?;
    }
    require(
        next()? == Event::DocumentEnd && next()? == Event::StreamEnd,
        "expected one YAML document",
    )?;
    Ok(fields.into())
}

impl Manifest {
    fn new((plane, domain, module, selector, artifact, tag): Input<'_>, sub: Option<&str>) -> Self {
        Self {
            theory: "D5".into(),
            plane: plane.into(),
            domain: domain.into(),
            module: module.into(),
            generality: "G".into(),
            selector: selector.into(),
            artifact: artifact.into(),
            tag: tag.into(),
            subdomain: sub.map(String::from),
        }
    }

    fn parse(text: &str) -> Result<Self, String> {
        let manifest: Self = if text.trim_start().starts_with('{') {
            serde_json::from_str(text)
        } else {
            serde_json::from_value(yaml(text)?)
        }
        .map_err(|e| format!("manifest keys or values: {e}"))?;
        manifest.applicable()?;
        Ok(manifest)
    }

    fn applicable(&self) -> Result<(), &'static str> {
        let formal = matches!(self.plane.as_str(), "F" | "B")
            || (self.plane == "E" && !matches!(self.domain.as_str(), "experiments" | "kernels"));
        match policy::subdomain(
            self.subdomain.is_some(),
            self.subdomain.as_deref() == Some(""),
            formal,
        ) {
            0 => Ok(()),
            1 => Err("subdomain must not be empty"),
            _ => Err(NONFORMAL),
        }
    }

    fn address(&self, config: &Validated) -> Result<String, &'static str> {
        let d = self.domain.as_str();
        let parts: Vec<_> = self.subdomain.iter().flat_map(|s| s.split('/')).collect();
        let level = config.stratum(d);
        match policy::formal_route(
            policy::route_camel(self.module.as_bytes()),
            matches!(d, "X_Assumptions" | "X_Certificates" | "X_Frontier"),
            self.subdomain.is_some(),
            parts.iter().all(|s| policy::route_camel(s.as_bytes())),
            parts.first() == Some(&d),
            parts.windows(2).any(|pair| pair[0] == pair[1]),
            level.is_some(),
        ) {
            Route::BadModule => Err("module must be CamelCase"),
            Route::SpecialChain => Err("special-zone route cannot have a subdomain"),
            Route::BadChain => Err("subdomain must be CamelCase"),
            Route::RepeatsDomain => Err("subdomain must differ from domain"),
            Route::RepeatsSegment => Err("subdomain segments must not repeat"),
            Route::Uncontrolled => Err("formal route requires a controlled domain"),
            Route::Special => Ok(format!("{d}/{}", self.module)),
            Route::Ordinary => {
                let mut coords = vec![level.ok_or("unregistered domain")?, d];
                coords.extend(parts);
                coords.push(&self.module);
                Ok(coords.join("/"))
            }
        }
    }

    fn gid(&self, config: &Validated) -> Result<String, &'static str> {
        self.applicable()?;
        let (d, m) = (self.domain.as_str(), self.module.as_str());
        let plain = self.selector.is_empty() && self.tag.is_empty();
        let md = plain && self.artifact == "markdown";
        match self.plane.as_str() {
            "F" if self.artifact == "lean" && plain => Ok(format!("D5/{}", self.address(config)?)),
            "B" if md => Ok(format!("D5/B/{}", self.address(config)?)),
            "E" if self.tag.is_empty() => {
                let (scope, coordinates) = match d {
                    "kernels" | "experiments" => (d, format!("{d}/{m}")),
                    _ => (
                        if d.starts_with("X_") {
                            "special"
                        } else {
                            "formal"
                        },
                        self.address(config)?,
                    ),
                };
                if !config.supports(&self.artifact, scope, &self.selector) {
                    return Err("E manifest references an unknown artifact kind or selector");
                }
                Ok(format!(
                    "D5/E/{coordinates}.{}--{}",
                    self.selector, self.artifact
                ))
            }
            "C" if md => Ok(format!("D5/C/{d}/{m}")),
            "L" if md && d == "Notes" => Ok(format!("D5/L/{m}")),
            "L" if md && config.stratum(d).is_some() => Ok(format!("D5/L/{d}/{m}")),
            "P" if d == "Papers" && self.selector.is_empty() => {
                match (self.artifact.as_str(), self.tag.as_str()) {
                    ("recipe", "") => Ok(format!("D5/P/{m}")),
                    ("frozen", "frozen") => Ok(format!("D5/P/{m}--frozen")),
                    _ => Err("P manifest is not canonical"),
                }
            }
            _ => Err("invalid route coordinates"),
        }
    }

    fn route(&self, config: &Validated) -> Result<Target, Rejection> {
        match policy::route_error(
            self.theory == "D5",
            matches!(self.generality.as_str(), "G" | "I" | "E"),
        ) {
            21 => return Err(Rejection(21, "uninstantiated theory")),
            15 => return Err(Rejection(15, "invalid generality")),
            _ => (),
        }
        let gid = self.gid(config).map_err(|reason| Rejection(15, reason))?;
        let path = Codec::path(&gid).ok_or(Rejection(15, "routed GID is not canonical"))?;
        if Codec::inverse(&path).as_deref() != Some(&gid) {
            return Err(Rejection(
                15,
                "routed path does not have a canonical GID inverse",
            ));
        }
        Ok(Target { gid, path })
    }
}

#[derive(Debug)]
struct Rejection(u8, &'static str);
#[derive(Debug)]
struct Target {
    gid: String,
    path: String,
}

fn probe(sub: Option<&str>) -> Manifest {
    Manifest::new(("F", "Carrier", "Probe", "", "lean", ""), sub)
}
fn routed(ctx: &Fixture, manifest: &Manifest) -> Result<Target, String> {
    manifest
        .route(ctx.get()?)
        .map_err(|Rejection(id, reason)| format!("SL-{id:03} {reason}"))
}

fn rejected(ctx: &Fixture, m: &Manifest, id: u8, message: Option<&str>) -> Check {
    match m.route(ctx.get()?) {
        Err(Rejection(code, reason)) if code == id && message.is_none_or(|s| s == reason) => Ok(()),
        actual => Err(format!("expected SL-{id:03} {message:?}, got {actual:?}")),
    }
}
fn pair(ctx: &Fixture, m: Manifest, gid: &str, path: &str) -> Check {
    let target = routed(ctx, &m)?;
    require(
        policy::route_matches(
            target.gid.as_bytes(),
            target.path.as_bytes(),
            gid.as_bytes(),
            path.as_bytes(),
        ),
        "route does not match GID and path",
    )
}
pub fn plane(ctx: &Fixture, input: Input<'_>, gid: &str, path: &str) -> Check {
    pair(ctx, Manifest::new(input, None), gid, path)
}
pub fn chain(
    ctx: &Fixture,
    sub: &str,
    plane: &str,
    artifact: &str,
    selector: &str,
    gid: &str,
    path: &str,
) -> Check {
    pair(
        ctx,
        Manifest::new(
            (plane, "Carrier", "Probe", selector, artifact, ""),
            Some(sub),
        ),
        gid,
        path,
    )
}
pub fn bad_chain(ctx: &Fixture, domain: &str, sub: &str, expected: &str) -> Check {
    let manifest = Manifest::new(("F", domain, "Probe", "", "lean", ""), Some(sub));
    rejected(ctx, &manifest, 15, Some(expected))
}
pub fn nonformal(ctx: &Fixture, input: Input<'_>, from_json: bool) -> Check {
    let manifest = Manifest::new(input, Some("Algebra"));
    if from_json {
        invalid_input(
            &serde_json::to_string(&manifest).map_err(|e| e.to_string())?,
            NONFORMAL,
        )
    } else {
        rejected(ctx, &manifest, 15, Some(NONFORMAL))
    }
}

fn formal_skeleton(m: &Manifest, target: &Target) -> Vec<String> {
    let gid = target.gid.split('.').next().unwrap_or_default();
    let address = gid.strip_prefix("D5/").unwrap_or_default();
    vec![
        format!("/- GID: {gid}"),
        format!("   generality: {}", m.generality),
        format!("   mirror-B: D5/B/{address}"),
        "   mirror-E: none(waiver:evidence-not-specified-by-formal-manifest)".into(),
        "   anchors: []".into(),
        "   utility: EDIT-ME".into(),
        "   digest: EDIT-ME -/".into(),
    ]
}
pub fn skeleton(ctx: &Fixture) -> Check {
    let m = probe(None);
    let body = formal_skeleton(&m, &routed(ctx, &m)?);
    require(
        body.get(4..7).is_some_and(|lines| {
            lines
                == [
                    "   anchors: []",
                    "   utility: EDIT-ME",
                    "   digest: EDIT-ME -/",
                ]
        }),
        "unexpected formal skeleton",
    )
}
pub fn optional(ctx: &Fixture, include: bool, expected: Option<&str>) -> Check {
    let json =
        serde_json::to_string(&probe(include.then_some("Algebra"))).map_err(|e| e.to_string())?;
    let syntax = Manifest::parse(&json)?;
    require(
        syntax.subdomain.as_deref() == expected,
        "wrong optional subdomain",
    )?;
    let gid = if include {
        "D5/S0/Carrier/Algebra/Probe"
    } else {
        "D5/S0/Carrier/Probe"
    };
    require(routed(ctx, &syntax)?.gid == gid, gid)
}
pub fn yaml_subdomain(ctx: &Fixture) -> Check {
    let m = Manifest::parse(
        "artifact: lean\ndomain: Carrier\ngenerality: G\nmodule: Probe\nplane: F\nselector: ''\nsubdomain: Algebra\ntag: ''\ntheory: D5",
    )?;
    require(
        m.subdomain.as_deref() == Some("Algebra")
            && routed(ctx, &m)?.gid == "D5/S0/Carrier/Algebra/Probe",
        "YAML route",
    )
}
pub fn invalid_input(text: &str, message: &str) -> Check {
    let err = Manifest::parse(text)
        .err()
        .ok_or("accepted invalid manifest")?;
    require(err == message, &err)
}
pub fn keys(_: &Fixture) -> Check {
    let input = r#"{"artifact":"lean","domain":"Carrier","generality":"G","module":"Probe","plane":"F","selector":"","tag":"","theory":"D5","extra":"forbidden"}"#;
    let err = Manifest::parse(input)
        .err()
        .ok_or("accepted extra manifest key")?;
    require(err.contains("keys"), &err)
}
pub fn uncontrolled(ctx: &Fixture) -> Check {
    rejected(
        ctx,
        &Manifest::new(
            ("L", "Unknown", "sample2026paper", "", "markdown", ""),
            None,
        ),
        15,
        None,
    )
}
pub fn unroutable(ctx: &Fixture) -> Check {
    let mut future = probe(None);
    future.theory = "D8".into();
    rejected(ctx, &future, 21, None)?;
    rejected(
        ctx,
        &Manifest::new(("E", "Carrier", "Probe", "result", "toml", ""), None),
        15,
        None,
    )
}
