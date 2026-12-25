//! Local Reg validation uses JsonDocument semantics, including last property
//! wins and delayed string conversion. The installed Inspector has its own
//! parser and removes the consumer's Omega pin. Reg compares all git pins.
use super::{ROOT, Result, policy};
use crate::source_entry::materials;
use std::collections::BTreeMap;

const OWN: [(&str, &str); 2] = [
    ("trureturing", ".."),
    (
        "leanInspectorInterface",
        "../tools/lean-inspector-interface",
    ),
];

struct Fields<'a>(Vec<(&'a [u8], &'a [u8])>);

impl<'a> Fields<'a> {
    fn parse(text: &'a str) -> Result<Self> {
        materials::document_members(text.as_bytes()).map(Self)
    }

    fn get(&self, key: &str) -> Option<&'a [u8]> {
        self.0.iter().rev().find_map(|&(raw, value)| {
            // An unpaired escape in a property name cannot match an ASCII key.
            (serde_json::from_slice::<String>(raw).ok().as_deref() == Some(key)).then_some(value)
        })
    }

    fn text(&self, key: &str) -> Result<String> {
        if let Some(value @ [b'"', ..]) = self.get(key)
            && let Some(text) = materials::document_string(value)?
            && !text.is_empty()
        {
            return Ok(text);
        }
        Err(format!("{key} must be a nonempty string"))
    }

    fn nullable(&self, key: &str) -> Result<Option<String>> {
        match self.get(key) {
            None => Err(format!("missing {key}")),
            Some(b"null") => Ok(None),
            Some(_) => self.text(key).map(Some),
        }
    }

    fn packages(&self) -> Result<Packages<'a>> {
        let Some(items @ [b'[', ..]) = self.get("packages") else {
            return Err("packages must be an array".into());
        };
        let mut packages = Packages::default();
        for item in materials::document_array(items)? {
            let fields = Fields(materials::document_members(item)?);
            match fields.text("type")?.as_str() {
                "git" => packages.git.push(fields),
                "path" => packages.paths.push(fields),
                _ => return Err("unknown package type".into()),
            }
        }
        Ok(packages)
    }
}

#[derive(Default)]
struct Packages<'a> {
    git: Vec<Fields<'a>>,
    paths: Vec<Fields<'a>>,
}

impl Packages<'_> {
    fn pins(&self) -> Result<BTreeMap<[Option<String>; 7], usize>> {
        let mut counts = BTreeMap::new();
        for p in &self.git {
            let key = [
                Some(p.text("name")?),
                Some(p.text("url")?),
                Some(p.text("rev")?),
                p.nullable("inputRev")?,
                p.nullable("subDir")?,
                Some(p.text("configFile")?),
                p.nullable("manifestFile")?,
            ];
            *counts.entry(key).or_default() += 1;
        }
        Ok(counts)
    }

    fn count(&self, name: &str, dir: &str, config: &str, inherited: bool) -> Result<usize> {
        let mut count = 0;
        for item in &self.paths {
            if item.text("name")? == name
                && item.text("dir")? == dir
                && item.text("configFile")? == config
                && item.text("manifestFile")? == ROOT
                && item.get("inherited") == Some(if inherited { b"true" } else { b"false" })
            {
                count += 1;
            }
        }
        Ok(count)
    }

    fn paths_agree(&self, root: &Packages<'_>) -> Result<bool> {
        let mut counts = Vec::new();
        for path in &root.paths {
            let name = path.text("name")?;
            if OWN.iter().any(|&(own, _)| own == name) {
                continue;
            }
            let dir = format!("../{}", path.text("dir")?);
            let n = self.count(&name, &dir, &path.text("configFile")?, true)?;
            if n == 1 {
                counts.push(n);
            }
        }
        // Do not read owned fields on a cardinality mismatch. Count scans
        // the entire path array, but Any stops at the first failed owner.
        if self.paths.len() != OWN.len() + counts.len() {
            return Ok(false);
        }
        for (name, dir) in OWN {
            let n = self.count(name, dir, "lakefile.toml", false)?;
            counts.push(n);
            if n != 1 {
                break;
            }
        }
        Ok(policy::inspector_paths(self.paths.len(), &counts))
    }
}

fn agreement(root: &str, reg: &str, lakefile: bool) -> Result<Option<&'static str>> {
    let root = Fields::parse(root)?.packages()?;
    if !lakefile {
        return Err("Reg requires its lakefile".into());
    }
    let reg = Fields::parse(reg)?;
    if reg.text("packagesDir")? != "../.lake/packages" {
        return Ok(Some(
            "REG-MANIFEST-PACKAGES-DIR: expected ../.lake/packages",
        ));
    }
    let reg = reg.packages()?;
    let expected = root.pins()?;
    let actual = reg.pins()?;
    let counts: Vec<_> = expected
        .iter()
        .map(|(k, v)| actual.get(k) == Some(v))
        .collect();
    if !policy::inspector_git_agrees(expected.len(), actual.len(), &counts) {
        return Ok(Some(
            "REG-MANIFEST-GIT-AGREEMENT: git package multisets differ from lake-manifest.json",
        ));
    }
    if !reg
        .git
        .iter()
        .all(|p| policy::inspector_inheritance(true, p.get("inherited") == Some(b"true")))
    {
        return Ok(Some(
            "REG-MANIFEST-INHERITED: every Reg git package must be inherited",
        ));
    }
    if !reg.paths_agree(&root)? {
        return Ok(Some(
            "REG-MANIFEST-PATH-AGREEMENT: path requires differ from package ownership",
        ));
    }
    Ok(None)
}

pub(super) fn validate(root: Option<&str>, reg: Option<&str>, lakefile: bool) -> Result<()> {
    let reg =
        reg.ok_or("REG-MANIFEST-MISSING: Reg requires its lakefile and lake-manifest.json")?;
    let root = root.ok_or("REG-MANIFEST-INVALID: missing root lake-manifest.json")?;
    match agreement(root, reg, lakefile) {
        Ok(None) => Ok(()),
        Ok(Some(finding)) => Err(finding.into()),
        Err(e) => Err(format!("REG-MANIFEST-INVALID: {e}")),
    }
}
