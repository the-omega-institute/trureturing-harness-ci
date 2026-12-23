use crate::coordinates::{Issue, PathRule};
use crate::policy;
use serde::Serialize;

#[path = "canonical_headers.rs"]
mod canonical_headers;
pub(crate) use canonical_headers::evaluate as evaluate_headers;
#[path = "mirror_checks.rs"]
mod mirror_checks;
pub(crate) use mirror_checks::message as mirror_message;
#[path = "reg_path.rs"]
mod reg_path;
#[path = "semantic_path.rs"]
pub(crate) mod semantic_path;

fn camel(s: &str) -> bool {
    policy::coordinate_segment(s.as_bytes(), true)
}
fn safe(s: &str) -> bool {
    policy::coordinate_segment(s.as_bytes(), false)
}
fn digits(s: &str, count: usize) -> bool {
    policy::gid_digits(s.as_bytes(), count)
}
fn date(s: &str) -> bool {
    let mut parts = s.split('-');
    parts.next().is_some_and(|p| digits(p, 4))
        && parts.next().is_some_and(|p| digits(p, 2))
        && parts.next().is_some_and(|p| digits(p, 2))
        && parts.next().is_none()
}
fn paper(s: &str) -> bool {
    s.strip_prefix("D5-P").is_some_and(|n| digits(n, 3))
}
fn formal(parts: &[&str]) -> bool {
    let [zone, buckets @ .., module] = parts else {
        return false;
    };
    policy::gid_formal_address(
        matches!(*zone, "S0" | "S1" | "S2" | "S3" | "S4"),
        matches!(*zone, "X_Assumptions" | "X_Certificates" | "X_Frontier"),
        camel(module),
        &buckets.iter().map(|p| camel(p)).collect::<Vec<_>>(),
        &buckets.windows(2).map(|w| w[0] == w[1]).collect::<Vec<_>>(),
    )
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "PascalCase")]
struct Address<'a> {
    plane: &'a str,
    path: String,
    coordinates: Vec<&'a str>,
    selector: Option<&'a str>,
    tag: Option<&'a str>,
}

// The wire reader classifies non-ASCII declaration letters with the CLR's Unicode table.
fn parse(value: &str) -> Option<Address<'_>> {
    let (base, tag) = value
        .split_once("--")
        .map_or((value, None), |(s, t)| (s, Some(t)));
    let relative = base.strip_prefix("D5/")?;
    let (plane, tail) = match relative.split_once('/') {
        Some((p @ ("B" | "E" | "C" | "L" | "P"), rest)) => (p, rest),
        _ => ("F", relative),
    };
    let kind = tag.is_some_and(|s| {
        s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            && !s.contains("--")
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    });
    if !policy::gid_tag(
        plane.as_bytes()[0],
        tag.is_some(),
        kind,
        tag == Some("frozen"),
    ) {
        return None;
    }
    let mut coordinates: Vec<_> = tail.split('/').collect();
    let mut selector = None;
    let path = match plane {
        "F" | "B" => {
            let leaf = coordinates.last_mut()?;
            if let Some((module, declaration)) = leaf.split_once('.') {
                if plane != "F"
                    || declaration.is_empty()
                    || !declaration.chars().enumerate().all(|(i, c)| {
                        c == '_'
                            || c.is_ascii_alphabetic()
                            || (!c.is_ascii() && c.is_alphabetic())
                            || (i != 0 && c.is_ascii_digit())
                    })
                {
                    return None;
                }
                selector = Some(declaration);
                *leaf = module;
            }
            if !formal(&coordinates) {
                return None;
            }
            let address = coordinates.join("/");
            if plane == "F" {
                format!("D5/{address}.lean")
            } else {
                format!("Blueprint/D5/{address}.md")
            }
        }
        "E" => {
            let leaf = coordinates.last_mut()?;
            let (module, field) = leaf.split_once('.')?;
            if field.contains('.') || !safe(field) {
                return None;
            }
            *leaf = module;
            let accepted = match coordinates.as_slice() {
                ["experiments", id] => id.strip_prefix("D5-X").is_some_and(|n| digits(n, 4)),
                ["kernels", name] => camel(name),
                _ => formal(&coordinates),
            };
            if !accepted {
                return None;
            }
            selector = Some(field);
            format!("Evidence/D5/{tail}.{}", tag?)
        }
        "C" => {
            let [day, name] = coordinates.as_slice() else {
                return None;
            };
            if !date(day) || !safe(name) {
                return None;
            }
            format!("Chronicle/{}-{name}.md", day.replace('-', "/"))
        }
        "L" => match coordinates.as_slice() {
            [name] if safe(name) => format!("Library/notes/{name}.md"),
            [bucket, name]
                if camel(bucket) && !bucket.eq_ignore_ascii_case("notes") && safe(name) =>
            {
                format!("Library/{bucket}/{name}.md")
            }
            _ => return None,
        },
        "P" if paper(tail) => {
            if tag.is_some() {
                format!("Papers/frozen/{tail}/manifest.sha256")
            } else {
                format!("Papers/recipes/{tail}.yaml")
            }
        }
        _ => return None,
    };
    Some(Address {
        plane,
        path,
        coordinates,
        selector,
        tag,
    })
}

fn issued_address(value: &str) -> Option<Address<'_>> {
    use unicode_general_category::{GeneralCategory as C, get_general_category};

    // ParseIssuedTarget checks Char.IsLetter on UTF-16 units before the native parser.
    if !value.chars().all(|ch| {
        ch.is_ascii()
            || (ch.len_utf16() == 1
                && matches!(
                    get_general_category(ch),
                    C::UppercaseLetter
                        | C::LowercaseLetter
                        | C::TitlecaseLetter
                        | C::ModifierLetter
                        | C::OtherLetter
                ))
    }) {
        return None;
    }
    let address = parse(value)?;
    (address.print() == value).then_some(address)
}

pub(crate) fn target_path(value: &str) -> Option<String> {
    issued_address(value).map(|address| address.path)
}

// The evidence collision key preserves both the coordinates and selector.
// Only a canonical round trip to the original repository path is eligible.
pub(crate) fn evidence_key(path: &str) -> Option<String> {
    let value = resolved_gid(path)?;
    if !value.contains("/E/") {
        return None;
    }
    let (key, _) = value.rsplit_once("--")?;
    let (coordinates, _) = key.rsplit_once('.')?;
    (!coordinates.is_empty()).then(|| key.to_owned())
}

pub(crate) fn utility_declaration_path(value: &str) -> Option<String> {
    let address = issued_address(value)?;
    (address.plane == "F" && address.selector.is_some()).then_some(address.path)
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "PascalCase")]
struct Description<'a> {
    label: &'a str,
    gid: Option<String>,
    reason: Option<&'static str>,
}

fn filename(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

fn describe(path: &str) -> Option<Description<'_>> {
    let (family, relative) = path.split_once('/')?;
    let label = if family == "D5" { "formal" } else { family };
    let closed = relative.strip_suffix('\n').unwrap_or(relative);
    let mut reason = "path is not a canonical semantic artifact";
    let gid = match family {
        "D5" => path.strip_suffix(".lean").map(str::to_owned),
        "Blueprint" => relative
            .strip_prefix("D5/")
            .and_then(|s| s.strip_suffix(".md"))
            .map(|s| format!("D5/B/{s}")),
        "Evidence" => relative.strip_prefix("D5/").and_then(|s| {
            reason = "Evidence filename needs module.selector.kind";
            let leaf = s.rsplit('/').next()?;
            if leaf.split('.').count() != 3 {
                return None;
            }
            let (prefix, kind) = s.rsplit_once('.')?;
            Some(format!("D5/E/{prefix}--{kind}"))
        }),
        "Chronicle" => closed.strip_suffix(".md").and_then(|stem| {
            let (prefix, name) = stem.split_once('-')?;
            let date_text = prefix.replace('/', "-");
            (date(&date_text) && filename(name)).then(|| format!("D5/C/{date_text}/{name}"))
        }),
        "Library" => closed.strip_suffix(".md").and_then(|s| {
            let (bucket, name) = s.split_once('/')?;
            if !filename(name) {
                return None;
            }
            if bucket == "notes" {
                return Some(format!("D5/L/{name}"));
            }
            camel(bucket).then(|| format!("D5/L/{bucket}/{name}"))
        }),
        "Papers" => relative
            .strip_prefix("recipes/")
            .and_then(|s| s.strip_suffix(".yaml"))
            .map(|s| format!("D5/P/{s}"))
            .or_else(|| {
                closed
                    .strip_prefix("frozen/")?
                    .strip_suffix("/manifest.sha256")
                    .filter(|s| paper(s))
                    .map(|s| format!("D5/P/{s}--frozen"))
            }),
        _ => return None,
    };
    Some(Description {
        label,
        reason: gid.is_none().then_some(reason),
        gid,
    })
}

pub(crate) fn resolved_gid(path: &str) -> Option<String> {
    let value = describe(path)?.gid?;
    (target_path(&value)? == path).then_some(value)
}

pub(crate) fn exempt(path: &str) -> bool {
    semantic_path::decision(path, 0) == 1
}

impl Address<'_> {
    fn print(&self) -> String {
        let coordinates = self.coordinates.join("/");
        match self.plane {
            "F" => match self.selector {
                Some(name) => format!("D5/{coordinates}.{name}"),
                None => format!("D5/{coordinates}"),
            },
            "E" => format!(
                "D5/E/{coordinates}.{}--{}",
                self.selector.unwrap_or_default(),
                self.tag.unwrap_or_default()
            ),
            "P" if self.tag == Some("frozen") => format!("D5/P/{coordinates}--frozen"),
            plane => format!("D5/{plane}/{coordinates}"),
        }
    }

    fn allowed(&self, rule: &PathRule) -> Result<bool, ()> {
        match self.plane {
            "F" | "B" => {
                let (stratum, controlled) = rule.domain(&self.coordinates)?;
                Ok(policy::target::formal(true, stratum, controlled))
            }
            "L" => rule.library(&self.coordinates),
            "E" => rule.evidence(
                &self.coordinates,
                self.tag.ok_or(())?,
                self.selector.ok_or(())?,
            ),
            "C" | "P" => Ok(true),
            _ => Err(()),
        }
    }
}

impl PathRule<'_> {
    pub(crate) fn declaration(&self, path: &str) -> Result<bool, ()> {
        let kind = reg_path::classify(path);
        let (mut owner, mut domain) = (0, 0);
        loop {
            match policy::reg::step(kind, owner, domain) {
                0 => return Ok(false),
                1 => return Ok(true),
                // The owner is a fresh FILEMAP lookup, not a snapshot membership test.
                2 => owner = 1 + u32::from(self.owner(path.strip_prefix("Reg/").ok_or(())?)?),
                3 => {
                    let suffix = path.strip_prefix("Reg/D5/").ok_or(())?;
                    let parts: Vec<_> = suffix.split('/').collect();
                    domain = 1 + u32::from(self.domain(&parts)?.1);
                }
                _ => return Err(()),
            }
        }
    }

    pub(crate) fn coordinate(&self, path: &str) -> Result<Option<Issue>, ()> {
        use policy::AddressCheck;
        let description = describe(path);
        let reason = description.as_ref().and_then(|d| d.reason);
        let gid = description.as_ref().and_then(|d| d.gid.as_deref());
        let address = match gid {
            Some(text) if self.letters(text)? => parse(text),
            _ => None,
        };
        let check = policy::address_check(
            description.is_some(),
            reason.is_some(),
            address.is_some(),
            address
                .as_ref()
                .is_some_and(|a| Some(a.print().as_str()) == gid),
            address.as_ref().is_some_and(|a| a.path == path),
        );
        let message = match check {
            AddressCheck::Target => {
                return Ok((!address.ok_or(())?.allowed(self)?).then_some(Issue::Outside));
            }
            AddressCheck::Unknown => match semantic_path::decision(path, 2) {
                4 => "unknown GitHub control artifact",
                5 => "unknown Meta artifact",
                6 => "unknown tools artifact",
                7 => "unknown top-level artifact",
                _ => return Err(()),
            }
            .to_owned(),
            AddressCheck::Explicit | AddressCheck::Inferred => {
                let label = description.ok_or(())?.label;
                let detail = match check {
                    AddressCheck::Explicit => reason.ok_or(())?,
                    _ => match semantic_path::decision(path, 1) {
                        1 => "formal module must be CamelCase",
                        2 => {
                            "formal address must be Sn/Domain[/SubDomain...]/Module or X_Zone/Module"
                        }
                        3 => "path is not a canonical semantic artifact",
                        _ => return Err(()),
                    },
                };
                format!("noncanonical {label} artifact: {detail}")
            }
        };
        Ok(Some(Issue::Shape(message)))
    }
}

fn blueprint_round_trip(stem: &str) -> bool {
    let markdown = format!("{stem}.md");
    let Some(gid) = describe(&markdown).and_then(|candidate| candidate.gid) else {
        return false;
    };
    parse(&gid).is_some_and(|address| {
        address.plane == "B"
            && format!("D5/B/{}", address.coordinates.join("/")) == gid
            && address.path == markdown
    })
}

pub(crate) fn blueprint_file(path: &str) -> u32 {
    let leaf = path.strip_prefix("Blueprint/").unwrap_or_default();
    let definition = path
        .strip_suffix(".scribe.cs")
        .filter(|_| leaf.starts_with("D5/"));
    policy::blueprint::classify(
        !leaf.is_empty() && !leaf.contains('/'),
        matches!(leaf, "Program.cs" | "packages.lock.json"),
        leaf.ends_with(".csproj"),
        leaf.len() > ".csproj".len(),
        definition.is_some(),
        definition.is_some_and(blueprint_round_trip),
    )
}

/// # Safety
/// The caller pins exactly len readable UTF-16 code units during this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_blueprint_file_v1(data: *const u16, len: i32) -> u32 {
    if data.is_null() || !data.is_aligned() || len < 0 {
        return u32::MAX;
    }
    let units = unsafe { std::slice::from_raw_parts(data, len as usize) };
    // Unpaired units can occur in project stems. They never match an ASCII GID.
    std::panic::catch_unwind(|| blueprint_file(&String::from_utf16_lossy(units)))
        .unwrap_or(u32::MAX)
}

#[unsafe(no_mangle)]
pub extern "C" fn trureturing_blueprint_composition_v1(
    count: i32,
    inspected: i32,
    hit: u32,
) -> u32 {
    if inspected < 0 || inspected > count || hit > 1 || (hit == 1 && inspected == 0) {
        return u32::MAX;
    }
    policy::blueprint::composition(count as usize, inspected as usize, hit == 1)
}

fn response(operation: u32, value: &str) -> Option<Vec<u8>> {
    match operation {
        0 => serde_json::to_vec(&parse(value)?).ok(),
        1 => serde_json::to_vec(&describe(value)?).ok(),
        _ => None,
    }
}

/// Zero denotes an unrecognized address. A positive length exceeding capacity
/// requests a larger buffer. Negative results are infrastructure failures.
///
/// # Safety
/// The caller supplies a pinned UTF-16 string and a disjoint writable byte buffer
/// for the given lengths. Neither pointer is retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_gid_v1(
    operation: u32,
    data: *const u16,
    len: i32,
    output: *mut u8,
    capacity: i32,
) -> i32 {
    if data.is_null()
        || !data.is_aligned()
        || len < 0
        || output.is_null()
        || capacity < 0
        || operation > 1
    {
        return -1;
    }
    let units = unsafe { std::slice::from_raw_parts(data, len as usize) };
    std::panic::catch_unwind(|| {
        let Ok(value) = String::from_utf16(units) else {
            return 0;
        };
        let Some(bytes) = response(operation, &value) else {
            return 0;
        };
        let Ok(size) = i32::try_from(bytes.len()) else {
            return -1;
        };
        if size <= capacity {
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len());
            }
        }
        size
    })
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_gid_round_trip(text: &str, path: &str) {
        let target = issued_address(text).unwrap_or_else(|| panic!("{text:?}"));
        assert_eq!(target.path, path, "{text}");
        let printed = target.print();
        assert_eq!(printed.as_bytes(), text.as_bytes());
        let reparsed = issued_address(&printed).unwrap();
        assert_eq!(reparsed.plane, target.plane);
        assert_eq!(reparsed.coordinates, target.coordinates);
        assert_eq!(reparsed.selector, target.selector);
        assert_eq!(reparsed.tag, target.tag);
        assert_eq!(reparsed.path, target.path);

        // A Lean path identifies the module even when the target names a declaration.
        let inverse = path.strip_suffix(".lean").unwrap_or(text);
        assert_eq!(resolved_gid(path).as_deref(), Some(inverse), "{text}");
    }

    #[test]
    fn issued_gids_preserve_target_fields_and_exact_bytes() {
        for (text, path) in [
            ("D5/S0/Carrier/Ring", "D5/S0/Carrier/Ring.lean"),
            (
                "D5/S0/Carrier/Algebra/Ring",
                "D5/S0/Carrier/Algebra/Ring.lean",
            ),
            (
                "D5/S0/Carrier/Algebra/Graded/Ring",
                "D5/S0/Carrier/Algebra/Graded/Ring.lean",
            ),
            (
                "D5/S0/Carrier/Algebra/Graded/Filtered/Ring",
                "D5/S0/Carrier/Algebra/Graded/Filtered/Ring.lean",
            ),
            (
                "D5/S0/Carrier/Algebra/Carrier/Ring",
                "D5/S0/Carrier/Algebra/Carrier/Ring.lean",
            ),
            (
                "D5/S0/Carrier/Algebra/Algebra",
                "D5/S0/Carrier/Algebra/Algebra.lean",
            ),
            (
                "D5/S0/Carrier/Algebra/Graded/Ring.norm_mul",
                "D5/S0/Carrier/Algebra/Graded/Ring.lean",
            ),
            (
                "D5/B/S0/Carrier/Algebra/Graded/Ring",
                "Blueprint/D5/S0/Carrier/Algebra/Graded/Ring.md",
            ),
            (
                "D5/E/S0/Carrier/Algebra/Graded/Ring.result--json",
                "Evidence/D5/S0/Carrier/Algebra/Graded/Ring.result.json",
            ),
            ("D5/S0/Carrier/Ring.norm_mul", "D5/S0/Carrier/Ring.lean"),
            (
                "D5/S1/Dynamics/TridiagonalSweeps/TokenDampedSweepContraction.Bα",
                "D5/S1/Dynamics/TridiagonalSweeps/TokenDampedSweepContraction.lean",
            ),
            (
                "D5/S1/Dynamics/TridiagonalSweeps/TokenDampedSweepContraction.Mα",
                "D5/S1/Dynamics/TridiagonalSweeps/TokenDampedSweepContraction.lean",
            ),
            ("D5/S0/Carrier/Ring.αmap_2", "D5/S0/Carrier/Ring.lean"),
            ("D5/B/S0/Carrier/Ring", "Blueprint/D5/S0/Carrier/Ring.md"),
            (
                "D5/E/S0/Carrier/Ring.result--json",
                "Evidence/D5/S0/Carrier/Ring.result.json",
            ),
            (
                "D5/E/experiments/D5-X0001.spec--yaml",
                "Evidence/D5/experiments/D5-X0001.spec.yaml",
            ),
            ("D5/C/2026-07-11/r168", "Chronicle/2026/07/11-r168.md"),
            (
                "D5/L/bellissard1992gap",
                "Library/notes/bellissard1992gap.md",
            ),
            (
                "D5/L/Weil/sample2026paper",
                "Library/Weil/sample2026paper.md",
            ),
            ("D5/P/D5-P001", "Papers/recipes/D5-P001.yaml"),
            (
                "D5/P/D5-P001--frozen",
                "Papers/frozen/D5-P001/manifest.sha256",
            ),
            ("D5/S0/Carrier/Probe", "D5/S0/Carrier/Probe.lean"),
        ] {
            assert_gid_round_trip(text, path);
        }
    }

    #[test]
    fn deep_declarations_preserve_the_selector_and_reverse_to_the_module() {
        let module = format!("D5/S0/Carrier/{}Ring", "Outer/Inner/".repeat(80));
        let text = format!("{module}.α_2");
        assert_gid_round_trip(&text, &format!("{module}.lean"));
        assert_eq!(issued_address(&text).unwrap().selector, Some("α_2"));
        for suffix in ["\u{0301}", "\u{10400}"] {
            assert!(issued_address(&format!("{module}.{suffix}")).is_none());
        }
    }

    #[test]
    fn issued_gids_reject_unsafe_and_noncanonical_neighbors() {
        for text in [
            "D5/S0/Carrier/Ring@bad",
            "D5/E/../Ring.result--json",
            "D5/E/./Ring.result--json",
            "D5/E/foo//Ring.result--json",
            "D5/E/S0/Carrier/Ring--json",
            "D5/B/S0/Carrier/Ring.declaration",
            "D5/L/NOTES/sample2026paper",
            "D5/L/Notes/sample2026paper",
            "D5/L/zeros/sample2026paper",
            "D5/L/Weil/sample2026paper/extra",
            "D8/S0/Carrier/Ring",
            "D5/S0/Carrier/Carrier/Ring",
            "D5/S0/Carrier/Algebra/Algebra/Ring",
            "D5/S0/Carrier/Algebra/Graded/Graded/Ring",
            "D5/S0/Carrier/algebra/Graded/Ring",
            "Dα/S0/Carrier/Ring.Bα",
            "D5/Sα/Carrier/Ring.Bα",
            "D5/S0/Cαrrier/Ring.Bα",
            "D5/S0/Carrier/Algebrα/Ring.Bα",
            "D5/S0/Carrier/Ringα.Bα",
            "D5/B/S0/Carrier/Ring.Bα",
            "D5/B/S0/Carrier/Ringα",
            "D5/E/S0/Carrier/Ring.Bα--json",
            "D5/E/S0/Carrier/Ring.result--α",
            "D5/E/values--json",
            "D5/E/values.result--json",
            "D5/E/kernels/Ring.Bα--json",
            "D5/E/experiments/D5-X0001.Bα--json",
            "D5/C/2026-07-11/rα",
            "D5/L/bibα",
            "D5/L/Weil/bibα",
            "D5/P/D5-P001--α",
            "D5/S0/Carrier/Ring.Bα--json",
            "D5/S0/Carrier/Ring.Bα.extra",
            "D5/S0/Carrier/Ring.Bα/extra",
            "D5/S0/Carrier/Ring..Bα",
            "D5/S0/Carrier/Ring.",
            "D5/S0/Carrier/Ring.2α",
            "D5/S0/Carrier/Ring.Bα-2",
            "D5/S0/Carrier/Ring.Bα'",
            "D5/S0/Carrier/Ring.Bα@",
            "D5/S0/Carrier/Ring.Bα#",
            "D5/S0/Carrier/Ring.Bα:",
            "D5/S0/Carrier/Ring.Bα ",
            "D5/S0/Carrier/Ring.Bα\n",
            "D5/S0/Carrier/Ring.Bα\u{200b}",
            "D5/S0/Carrier/Ring.Bα\u{202e}",
            "D5/S0/Carrier/Ring.Bα\u{0301}",
            "D5/S0/Carrier/Ring.Bα١",
            "D5/S0/Carrier/Ring.B😀",
            "D5/S0/Carrier/../Ring.Bα",
            "D5/S0/Carrier//Ring.Bα",
            "D5/S0/Carrier/Carrier/Ring.Bα",
        ] {
            assert!(issued_address(text).is_none(), "{text:?}");
        }
    }

    #[test]
    fn registered_blueprint_files_and_neighbors_have_no_independent_gid() {
        use crate::admission_plane::Pattern;
        use crate::coordinates::Event;

        let registration = Pattern::parse("Blueprint/**", true).unwrap();
        for (path, kind) in [
            ("Blueprint/Trureturing.Content.csproj", 2),
            ("Blueprint/Another.Content.csproj", 2),
            ("Blueprint/trureturing.content.csproj", 2),
            ("Blueprint/Program.cs", 1),
            ("Blueprint/packages.lock.json", 1),
            ("Blueprint/D5/Foo.csproj", 0),
            ("Blueprint/random.txt", 0),
            ("Blueprint/sub/x.csproj", 0),
            ("Blueprint/Trureturing.Content.sln", 0),
            ("Blueprint/Trureturing.Content.slnx", 0),
            ("Blueprint/D5/Trureturing.Content.csproj", 0),
            ("Blueprint/FOO.CSPROJ", 0),
            ("Blueprint/Foo.csproj.bak", 0),
            ("Blueprint/.csproj", 0),
            ("Blueprint/Directory.Build.props", 0),
            ("Blueprint/Directory.Build.targets", 0),
            ("Blueprint/NuGet.Config", 0),
            ("Blueprint/.editorconfig", 0),
            ("Blueprint/Main.cs", 0),
            ("Blueprint/D5/Future.Content.csproj", 0),
            ("Blueprint/D5/S0/Carrier/Algebra/Ring.scribe.cs", 3),
            ("Blueprint/D5/S1/Digit/Raw.scribe.cs", 3),
            ("Blueprint/D5/S1/Digit/raw.scribe.cs", 0),
        ] {
            let name: Vec<_> = path.encode_utf16().collect();
            assert!(policy::repository_path(&name), "{path}");
            assert_eq!(blueprint_file(path), kind, "{path}");
            assert_eq!(resolved_gid(path), None, "{path}");

            let rule = PathRule {
                index: 0,
                exchange: &|event, _, owner, _, _, _| {
                    assert_eq!(event, Event::Match, "{path}");
                    assert!(owner.is_empty() && registration.matches(path), "{path}");
                    Ok((32, 1, 0)) // One committed-source wildcard registration.
                },
                severity: 1,
                effect: 0,
            };
            let issue = rule.validate(&name).unwrap();
            if kind == 0 {
                let issue = issue.unwrap_or_else(|| panic!("accepted {path}"));
                assert_eq!(
                    policy::path_metadata(&issue, rule.severity, rule.effect),
                    (0, 2, 1),
                    "{path}"
                );
                let Issue::Shape(message) = issue else {
                    panic!("expected SL-000 for {path}");
                };
                assert_eq!(
                    message,
                    "noncanonical Blueprint artifact: path is not a canonical semantic artifact",
                    "{path}"
                );
            } else {
                assert!(issue.is_none(), "{path}");
            }
        }

        let directory = "Blueprint/Trureturing.Content.csproj/";
        assert!(!policy::repository_path(
            &directory.encode_utf16().collect::<Vec<_>>()
        ));
        assert_eq!(blueprint_file(directory), 0);
    }

    #[test]
    fn blueprint_composition_only_accepts_direct_registered_artifacts() {
        for (path, expected) in [
            ("Blueprint/Program.cs", 1),
            ("Blueprint/packages.lock.json", 1),
            ("Blueprint/A.B.csproj", 2),
            ("Blueprint/..csproj", 2),
            ("Blueprint/.csproj", 0),
            ("Blueprint/A.CSPROJ", 0),
            ("Blueprint/D5/A.csproj", 0),
            ("Blueprint/program.cs", 0),
            ("Blueprint/A/Program.cs", 0),
            ("Blueprint/Program.cs/", 0),
            ("Program.cs", 0),
            ("Blueprint/D5/X_Frontier/Probe.scribe.cs", 3),
            ("Blueprint/D5/S3/Graph/Ring.scribe.cs", 3),
            ("Blueprint/D5/S3/Graph/Graph/Ring.scribe.cs", 0),
            ("Blueprint/D5/S3/Graph/ring.scribe.cs", 0),
            ("Blueprint/D5/S3/Graph/Ring.extra.scribe.cs", 0),
            ("Blueprint/D5/S3/Graph/Ring.md", 0),
            ("Blueprint/D6/S3/Graph/Ring.scribe.cs", 0),
        ] {
            let units: Vec<_> = path.encode_utf16().collect();
            assert_eq!(
                unsafe { trureturing_blueprint_file_v1(units.as_ptr(), units.len() as i32) },
                expected,
                "{path}"
            );
        }
        assert_eq!(
            unsafe { trureturing_blueprint_file_v1(std::ptr::null(), 0) },
            u32::MAX
        );
    }

    #[test]
    fn composition_stops_at_first_hit_and_skips_singletons() {
        let step = trureturing_blueprint_composition_v1;
        for count in [0, 1] {
            assert_eq!(step(count, 0, 0), 0);
        }
        for inspected in 0..3 {
            assert_eq!(step(3, inspected, 0), 1);
            assert_eq!(step(3, inspected + 1, 1), 2);
        }
        assert_eq!(step(3, 3, 0), 0);
        for (count, inspected, hit) in [(2, 0, 1), (1, 2, 0), (3, -1, 0), (2, 1, 2)] {
            assert_eq!(step(count, inspected, hit), u32::MAX);
        }
    }

    #[test]
    fn repository_addresses_are_inverses_in_all_planes() {
        for (gid, path) in [
            ("D5/S2/Foo/Bar/Module", "D5/S2/Foo/Bar/Module.lean"),
            (
                "D5/B/X_Assumptions/Probe",
                "Blueprint/D5/X_Assumptions/Probe.md",
            ),
            (
                "D5/E/kernels/Probe.run--json",
                "Evidence/D5/kernels/Probe.run.json",
            ),
            (
                "D5/E/experiments/D5-X0123.h--log",
                "Evidence/D5/experiments/D5-X0123.h.log",
            ),
            (
                "D5/E/S1/Zone/Item.x--json",
                "Evidence/D5/S1/Zone/Item.x.json",
            ),
            ("D5/C/2026-12-01/note-a", "Chronicle/2026/12/01-note-a.md"),
            ("D5/L/item.1", "Library/notes/item.1.md"),
            ("D5/L/Carrier/item.1", "Library/Carrier/item.1.md"),
            ("D5/P/D5-P012", "Papers/recipes/D5-P012.yaml"),
            (
                "D5/P/D5-P012--frozen",
                "Papers/frozen/D5-P012/manifest.sha256",
            ),
        ] {
            assert_eq!(parse(gid).unwrap().path, path);
            assert_eq!(describe(path).unwrap().gid.as_deref(), Some(gid));
        }
        let declaration = parse("D5/S0/Carrier/Probe.\u{03b1}_2").unwrap();
        assert_eq!(declaration.selector, Some("\u{03b1}_2"));
        assert_eq!(declaration.path, "D5/S0/Carrier/Probe.lean");
    }

    #[test]
    fn tag_and_path_errors_do_not_cross_planes() {
        for value in [
            "D5",
            "D5/S0",
            "D5/S0/A/A/B",
            "D5/S0/A/B.2",
            "D5/S0/A/B--foo",
            "D5/B/S0/A/B.x",
            "D5/E/kernels/X.run",
            "D5/E/S0/B/M.x--json--text",
            "D5/C/2026-1-01/a",
            "D5/L/Notes/a",
            "D5/L/..",
            "D5/P/D5-P012--draft",
        ] {
            assert!(parse(value).is_none(), "{value}");
        }
        assert!(describe("Meta/domains.yaml").is_none());
        assert_eq!(
            describe("Evidence/D5/x.x").unwrap().reason,
            Some("Evidence filename needs module.selector.kind")
        );
        assert_eq!(
            describe("Blueprint/D4/View.md").unwrap().reason,
            Some("path is not a canonical semantic artifact")
        );
    }
}
