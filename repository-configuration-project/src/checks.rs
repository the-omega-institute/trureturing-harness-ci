//! The checkout supplies policy data only. No Git inventory or build participates.
use crate::policy;
use rustix::fs::{Mode, OFlags, open, openat};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read};
use trureturing_ci_detect::source_entry::RepositoryConfiguration as Repository;

fn read(meta: &File, path: &str) -> Result<Vec<u8>, String> {
    let name = path
        .strip_prefix("Meta/")
        .ok_or("expected a Meta document")?;
    let mut flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    if name != "domains.yaml" {
        flags |= OFlags::NOFOLLOW;
    }
    let mut file =
        File::from(openat(meta, name, flags, Mode::empty()).map_err(|e| format!("{path}: {e}"))?);
    if !file.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err(format!("{path}: expected a regular file"));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|e| format!("{path}: {e}"))?;
    Ok(bytes)
}

fn fixed_point(
    meta: &File,
    current: &Repository,
    map: Vec<u8>,
    domains: Vec<u8>,
) -> Result<(), String> {
    let snapshot = Repository::parse(map, domains.clone(), |path| read(meta, path))?;
    let first = snapshot.snapshot_with(current)?;
    let (flattened, vocabulary) = current.canonical();
    let again = Repository::parse(flattened.to_vec(), vocabulary.to_vec(), |path| {
        Err(format!("canonical FILEMAP still requires {path}"))
    })?;
    let second = snapshot.snapshot_with(&again)?;
    let (map2, domains2) = again.canonical();
    if !policy::fixed_point(
        (flattened, map2),
        (&domains, domains2),
        (&first, &second),
        (&Sha256::digest(&first), &Sha256::digest(&second)),
    ) {
        return Err("Canonical policy or snapshot changed after reload.".into());
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub struct Route {
    plane: &'static str,
    domain: &'static str,
    module: &'static str,
    artifact: &'static str,
    tag: &'static str,
    expected_gid: &'static str,
    expected_path: &'static str,
}

pub const ROUTES: [Route; 3] = [
    Route {
        plane: "C",
        domain: "2026-07-11",
        module: "round-168",
        artifact: "markdown",
        tag: "",
        expected_gid: "D5/C/2026-07-11/round-168",
        expected_path: "Chronicle/2026/07/11-round-168.md",
    },
    Route {
        plane: "P",
        domain: "Papers",
        module: "D5-P001",
        artifact: "recipe",
        tag: "",
        expected_gid: "D5/P/D5-P001",
        expected_path: "Papers/recipes/D5-P001.yaml",
    },
    Route {
        plane: "P",
        domain: "Papers",
        module: "D5-P001",
        artifact: "frozen",
        tag: "frozen",
        expected_gid: "D5/P/D5-P001--frozen",
        expected_path: "Papers/frozen/D5-P001/manifest.sha256",
    },
];

impl Route {
    pub fn display(&self, method: &str) -> String {
        format!(
            "{method}(plane: {:?}, domain: {:?}, module: {:?}, selector: \"\", artifact: {:?}, tag: {:?}, expectedGid: {:?}, expectedPath: {:?})",
            self.plane,
            self.domain,
            self.module,
            self.artifact,
            self.tag,
            self.expected_gid,
            self.expected_path
        )
    }

    fn route(&self, module: &str, selector: &str) -> Option<(String, String, Vec<String>)> {
        let kind = policy::route_kind(
            self.plane.as_bytes(),
            selector.as_bytes(),
            self.artifact.as_bytes(),
            self.tag.as_bytes(),
        );
        let domain = self.domain;
        let gid = match kind {
            1 => format!("D5/C/{domain}/{module}"),
            2 if domain == "Papers" => format!("D5/P/{module}"),
            3 if domain == "Papers" => format!("D5/P/{module}--frozen"),
            _ => return None,
        };
        let path = Repository::path(&gid)?;
        if Repository::inverse(&path).as_ref() != Some(&gid) {
            return None;
        }
        let text = match kind {
            1 => vec![
                format!("<!-- GID: {gid} -->"),
                format!("# {module}"),
                String::new(),
                "EDIT-ME".into(),
            ],
            2 => vec![
                format!("id: {module}"),
                "decls: []".into(),
                "blueprint: []".into(),
                "evidence: []".into(),
                "venue: EDIT-ME".into(),
            ],
            _ => vec!["EDIT-ME  manifest.sha256".into()],
        };
        Some((gid, path, text))
    }

    fn check(&self, current: &Repository) -> Result<(), String> {
        let (gid, path, actual) = self
            .route(self.module, "")
            .ok_or("Expected a routed manifest")?;
        let heading = format!("<!-- GID: {} -->", self.expected_gid);
        let title = format!("# {}", self.module);
        let expected: &[&str] = match self.artifact {
            "markdown" => &[&heading, &title, "", "EDIT-ME"],
            "recipe" => &[
                "id: D5-P001",
                "decls: []",
                "blueprint: []",
                "evidence: []",
                "venue: EDIT-ME",
            ],
            _ => &["EDIT-ME  manifest.sha256"],
        };
        if !policy::route_contract(
            actual == expected,
            Repository::inverse(&path).as_ref() == Some(&gid),
            current.matches(self.expected_path),
            current.path_rule(&path)?,
            current.resolves(&path)?,
            self.route("../note", "").is_some(),
            self.route(self.module, "unexpected").is_some(),
        ) {
            return Err(format!(
                "Repository route contract failed for {}",
                self.expected_path
            ));
        }
        Ok(())
    }
}

pub fn check(route: Option<Route>) -> Result<(), String> {
    // Resolve named documents relative to one directory without listing it.
    #[cfg(target_os = "linux")]
    let access = OFlags::PATH;
    #[cfg(target_os = "macos")]
    let access = OFlags::from_bits_retain(libc::O_SEARCH as _);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let access = OFlags::RDONLY;
    let meta = File::from(
        open(
            "Meta",
            OFlags::DIRECTORY | access | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|e| format!("Meta: {e}"))?,
    );
    let inputs = || {
        Ok::<_, String>((
            read(&meta, "Meta/FILEMAP.toml")?,
            read(&meta, "Meta/domains.yaml")?,
        ))
    };
    let load = || {
        let (map, domains) = inputs()?;
        Repository::parse(map, domains, |path| read(&meta, path))
    };
    if let Some(row) = route {
        return row.check(&load()?);
    }
    let (map, domains) = inputs()?;
    fixed_point(&meta, &load()?, map, domains)
}
