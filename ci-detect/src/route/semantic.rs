use serde::Serialize;

use super::{RouteResult, decision, policy::Policy};

pub(super) struct Manifest {
    pub theory: String,
    pub plane: String,
    pub domain: String,
    pub module: String,
    pub generality: String,
    pub selector: String,
    pub artifact: String,
    pub tag: String,
    pub subdomain: Option<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Plane {
    Formal,
    Blueprint,
    Evidence,
    Chronicle,
    Library,
    Paper,
}

pub(super) struct Coordinate {
    plane: Plane,
    gid: String,
    path: String,
    pub stratum: Option<&'static str>,
}

const NONCANONICAL: &str = "routed GID is not canonical";

pub(super) fn camel(value: &str) -> bool {
    value.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
        && value.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

pub(super) fn safe_segment(value: &str) -> bool {
    !matches!(value, "" | "." | "..")
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

pub(super) fn artifact_kind(value: &str) -> bool {
    value.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn numbered(value: &str, prefix: &str, digits: usize) -> bool {
    value
        .strip_prefix(prefix)
        .is_some_and(|tail| tail.len() == digits && tail.bytes().all(|byte| byte.is_ascii_digit()))
}

fn declaration(value: &str) -> bool {
    value
        .as_bytes()
        .first()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn special(domain: &str) -> bool {
    matches!(domain, "X_Assumptions" | "X_Certificates" | "X_Frontier")
}

impl Manifest {
    pub(super) fn check_subdomain(&self) -> RouteResult<()> {
        match self.subdomain.as_deref() {
            None => Ok(()),
            Some("") => Err("subdomain must not be empty".into()),
            Some(_)
                if matches!(self.plane.as_str(), "F" | "B")
                    || self.plane == "E"
                        && !matches!(self.domain.as_str(), "experiments" | "kernels") =>
            {
                Ok(())
            }
            Some(_) => Err("subdomain is only allowed for F, B, or formal E manifests".into()),
        }
    }

    fn coordinates(&self, policy: &Policy) -> RouteResult<(String, Option<&'static str>)> {
        if !camel(&self.module) {
            return Err("module must be CamelCase".into());
        }
        if special(&self.domain) {
            if self.subdomain.is_some() {
                return Err("special-zone route cannot have a subdomain".into());
            }
            return Ok((format!("{}/{}", self.domain, self.module), None));
        }
        if let Some(chain) = &self.subdomain {
            if !chain.split('/').all(camel) {
                return Err("subdomain must be CamelCase".into());
            }
            if chain.split('/').next() == Some(&self.domain) {
                return Err("subdomain must differ from domain".into());
            }
            let mut segments = chain.split('/');
            if segments
                .clone()
                .zip(segments.by_ref().skip(1))
                .any(|(a, b)| a == b)
            {
                return Err("subdomain segments must not repeat".into());
            }
        }
        let stratum = policy
            .domains
            .get(&self.domain)
            .ok_or("formal route requires a controlled domain")?;
        let mut address = format!("{stratum}/{}", self.domain);
        if let Some(chain) = &self.subdomain {
            address.push('/');
            address.push_str(chain);
        }
        address.push('/');
        address.push_str(&self.module);
        Ok((address, Some(*stratum)))
    }

    fn plain_markdown(&self) -> bool {
        self.artifact == "markdown" && self.selector.is_empty() && self.tag.is_empty()
    }
}

impl Coordinate {
    pub(super) fn route(policy: &Policy, manifest: &Manifest) -> RouteResult<Self> {
        match decision::eligibility(
            manifest.theory == "D5",
            matches!(manifest.generality.as_str(), "G" | "I" | "E"),
        ) {
            decision::Eligibility::Uninstantiated => {
                return Err(format!(
                    "SL-021 route: {} is uninstantiated under D5-T0009",
                    manifest.theory
                ));
            }
            decision::Eligibility::BadGenerality => {
                return Err("SL-015 route: generality must be G, I, or E".into());
            }
            decision::Eligibility::Eligible => {}
        }
        Self::construct(policy, manifest).map_err(|message| format!("SL-015 route: {message}"))
    }

    fn construct(policy: &Policy, manifest: &Manifest) -> RouteResult<Self> {
        let (plane, gid, path, stratum) = match manifest.plane.as_str() {
            "F" | "B" => {
                let (address, stratum) = manifest.coordinates(policy)?;
                if manifest.plane == "F" {
                    if manifest.artifact != "lean" || !manifest.tag.is_empty() {
                        return Err("F manifest requires artifact=lean and empty tag".into());
                    }
                    let mut gid = format!("D5/{address}");
                    if !manifest.selector.is_empty() {
                        if !declaration(&manifest.selector) {
                            return Err("F selector is not a canonical declaration".into());
                        }
                        gid.push('.');
                        gid.push_str(&manifest.selector);
                    }
                    (Plane::Formal, gid, format!("D5/{address}.lean"), stratum)
                } else {
                    if !manifest.plain_markdown() {
                        return Err("B manifest requires markdown and empty selector/tag".into());
                    }
                    (
                        Plane::Blueprint,
                        format!("D5/B/{address}"),
                        format!("Blueprint/D5/{address}.md"),
                        stratum,
                    )
                }
            }
            "E" => {
                let Some(artifact) = policy
                    .artifacts
                    .get(&manifest.artifact)
                    .filter(|_| manifest.tag.is_empty() && safe_segment(&manifest.selector))
                else {
                    return Err("E manifest references an unknown artifact kind or selector".into());
                };
                let (scope, address, stratum) = match manifest.domain.as_str() {
                    "experiments" => {
                        if !numbered(&manifest.module, "D5-X", 4) {
                            return Err("experiment id is not canonical".into());
                        }
                        (
                            "experiments",
                            format!("experiments/{}", manifest.module),
                            None,
                        )
                    }
                    "kernels" => {
                        if !camel(&manifest.module) {
                            return Err("kernel module is not CamelCase".into());
                        }
                        ("kernels", format!("kernels/{}", manifest.module), None)
                    }
                    _ => {
                        let (address, stratum) = manifest.coordinates(policy)?;
                        let scope = if special(&manifest.domain) {
                            "special"
                        } else {
                            "formal"
                        };
                        (scope, address, stratum)
                    }
                };
                let selector = &manifest.selector;
                let kind = &manifest.artifact;
                if !artifact.selectors.contains(selector) || !artifact.scopes.contains(scope) {
                    return Err(format!(
                        "artifact kind {kind} does not allow selector {selector} in scope {scope}"
                    ));
                }
                // Gid.ParseEvidence accepts exactly one dot before the artifact separator.
                if selector.contains('.')
                    || selector.contains("--")
                    || selector.ends_with('-')
                    || kind.contains("--")
                {
                    return Err(NONCANONICAL.into());
                }
                (
                    Plane::Evidence,
                    format!("D5/E/{address}.{selector}--{kind}"),
                    format!("Evidence/D5/{address}.{selector}.{kind}"),
                    stratum,
                )
            }
            "C" => {
                let parts: Vec<_> = manifest.domain.split('-').collect();
                if !matches!(parts.as_slice(), [year, month, day]
                    if numbered(year, "", 4) && numbered(month, "", 2) && numbered(day, "", 2))
                    || !safe_segment(&manifest.module)
                    || !manifest.plain_markdown()
                {
                    return Err("C manifest is not canonical".into());
                }
                if manifest.module.contains("--") {
                    return Err(NONCANONICAL.into());
                }
                (
                    Plane::Chronicle,
                    format!("D5/C/{}/{}", manifest.domain, manifest.module),
                    format!(
                        "Chronicle/{}/{}-{}.md",
                        parts[..2].join("/"),
                        parts[2],
                        manifest.module
                    ),
                    None,
                )
            }
            "L" => {
                if !safe_segment(&manifest.module) || !manifest.plain_markdown() {
                    return Err("L manifest is not canonical".into());
                }
                let (gid_bucket, path_bucket) = if manifest.domain == "Notes" {
                    (String::new(), "notes")
                } else {
                    if !policy.domains.contains_key(&manifest.domain) {
                        return Err("L split bucket requires a controlled domain".into());
                    }
                    (format!("{}/", manifest.domain), manifest.domain.as_str())
                };
                if manifest.module.contains("--")
                    || (path_bucket != "notes" && path_bucket.eq_ignore_ascii_case("notes"))
                {
                    return Err(NONCANONICAL.into());
                }
                (
                    Plane::Library,
                    format!("D5/L/{gid_bucket}{}", manifest.module),
                    format!("Library/{path_bucket}/{}.md", manifest.module),
                    None,
                )
            }
            "P" => {
                if manifest.domain != "Papers"
                    || !numbered(&manifest.module, "D5-P", 3)
                    || !manifest.selector.is_empty()
                    || !matches!(
                        (manifest.artifact.as_str(), manifest.tag.as_str()),
                        ("recipe", "") | ("frozen", "frozen")
                    )
                {
                    return Err("P manifest is not canonical".into());
                }
                let module = &manifest.module;
                if manifest.tag == "frozen" {
                    (
                        Plane::Paper,
                        format!("D5/P/{module}--frozen"),
                        format!("Papers/frozen/{module}/manifest.sha256"),
                        None,
                    )
                } else {
                    (
                        Plane::Paper,
                        format!("D5/P/{module}"),
                        format!("Papers/recipes/{module}.yaml"),
                        None,
                    )
                }
            }
            _ => return Err("unknown manifest plane".into()),
        };
        let inverse = path_gid(&path).unwrap_or_default();
        if !decision::canonical_inverse(gid.as_bytes(), inverse.as_bytes()) {
            return Err("routed path does not have a canonical GID inverse".into());
        }
        Ok(Self {
            plane,
            gid,
            path,
            stratum,
        })
    }

    pub(super) fn structural_stem(&self) -> Option<&str> {
        match self.plane {
            Plane::Formal => self.path.strip_suffix(".lean"),
            Plane::Blueprint => self.path.strip_prefix("Blueprint/")?.strip_suffix(".md"),
            _ => None,
        }
    }

    pub(super) fn render(&self, manifest: &Manifest) -> RouteResult<Vec<u8>> {
        let gid = &self.gid;
        let module = &manifest.module;
        let skeleton = match self.plane {
            Plane::Formal => vec![
                format!("/- GID: {gid}"),
                format!("   generality: {}", manifest.generality),
                format!("   mirror-B: D5/B/{}", &gid[3..]),
                "   mirror-E: none(waiver:evidence-not-specified-by-formal-manifest)".into(),
                "   anchors: []".into(),
                "   utility: EDIT-ME".into(),
                "   digest: EDIT-ME -/".into(),
            ],
            Plane::Blueprint | Plane::Chronicle | Plane::Library => vec![
                format!("<!-- GID: {gid} -->"),
                format!("# {module}"),
                String::new(),
                "EDIT-ME".into(),
            ],
            Plane::Evidence if manifest.artifact == "json" => vec![
                "{".into(),
                format!("  \"gid\": \"{gid}\","),
                "  \"result\": \"EDIT-ME\"".into(),
                "}".into(),
            ],
            Plane::Evidence => vec![format!("gid: {gid}"), "result: EDIT-ME".into()],
            Plane::Paper if manifest.tag == "frozen" => vec!["EDIT-ME  manifest.sha256".into()],
            Plane::Paper => vec![
                format!("id: {module}"),
                "decls: []".into(),
                "blueprint: []".into(),
                "evidence: []".into(),
                "venue: EDIT-ME".into(),
            ],
        };
        #[derive(Serialize)]
        struct Output<'a> {
            gid: &'a str,
            path: &'a str,
            stratum: Option<&'a str>,
            skeleton: Vec<String>,
        }
        let json = serde_json::to_string_pretty(&Output {
            gid,
            path: &self.path,
            stratum: self.stratum,
            skeleton,
        })
        .map_err(|error| error.to_string())?;
        // The validated ASCII surface introduces no other encoder-sensitive characters.
        let mut output = json
            .replace("\\\"", "\\u0022")
            .replace('<', "\\u003C")
            .replace('>', "\\u003E")
            .into_bytes();
        output.push(b'\n');
        Ok(output)
    }
}

fn path_gid(path: &str) -> Option<String> {
    let (root, relative) = path.split_once('/')?;
    Some(match root {
        "D5" => path.strip_suffix(".lean")?.into(),
        "Blueprint" => format!(
            "D5/B/{}",
            relative.strip_prefix("D5/")?.strip_suffix(".md")?
        ),
        "Evidence" => {
            let (directory, file) = relative.strip_prefix("D5/")?.rsplit_once('/')?;
            let (base, kind) = file.rsplit_once('.')?;
            format!("D5/E/{directory}/{base}--{kind}")
        }
        "Chronicle" => {
            let (year, rest) = relative.split_once('/')?;
            let (month, leaf) = rest.split_once('/')?;
            let (day, stem) = leaf.strip_suffix(".md")?.split_once('-')?;
            format!("D5/C/{year}-{month}-{day}/{stem}")
        }
        "Library" => {
            let stem = relative.strip_suffix(".md")?;
            format!("D5/L/{}", stem.strip_prefix("notes/").unwrap_or(stem))
        }
        "Papers" => {
            if let Some(recipe) = relative.strip_prefix("recipes/") {
                format!("D5/P/{}", recipe.strip_suffix(".yaml")?)
            } else {
                format!(
                    "D5/P/{}--frozen",
                    relative
                        .strip_prefix("frozen/")?
                        .strip_suffix("/manifest.sha256")?
                )
            }
        }
        _ => return None,
    })
}
