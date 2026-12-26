//! Scoped platform metadata. Only [reference_facts] inspects occupied roots.
mod extensions;
pub use extensions::ExtensionFacts;

use crate::policy::ReferenceForm;
use crate::policy::{self, MetadataRoot, ReferenceStep};
use architecture_policy::dependencies::{assembly_metadata, metadata_only};
use cildec::{
    Guid, Metadata, TableId,
    tables::{ExportedTypeRow, FileRow, NestedClassRow, TypeDefRow},
};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, btree_map::Entry},
    path::{Component, Path},
};

/// One selected file with expectations from the caller's authenticated inventory.
/// Use an absolute path without parent components, named for the assembly
/// (for example, `System.Runtime.dll` for a PE reference or
/// `System.Runtime.ecma335` for the metadata-only entry).
/// The full display identity includes version, culture and public key token.
/// Supply a hyphenated MVID and a SHA-256 digest, both in lowercase hexadecimal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Assembly<'a> {
    pub path: &'a Path,
    pub identity: &'a str,
    pub mvid: &'a str,
    pub sha256: &'a str,
}

/// One ordered selection. Supply the trusted root and digest independently of
/// the rows. Each file is an immediate child of that stable directory.
#[derive(Clone, Copy, Debug)]
pub struct ReferenceManifest<'a> {
    pub root: &'a Path,
    pub sha256: [u8; 32],
    pub files: &'a [Assembly<'a>],
}

/// Both manifests must belong to the selected runtime and application build.
/// The caller holds the installation stable while the selection is in use.
#[derive(Clone, Copy, Debug)]
pub struct PinnedReferences<'a> {
    pub framework: ReferenceManifest<'a>,
    pub application: ReferenceManifest<'a>,
}

impl ReferenceForm {
    fn suffix(self) -> &'static str {
        match self {
            Self::Image => ".dll",
            Self::Tables => ".ecma335",
        }
    }
}

impl ReferenceManifest<'_> {
    fn check(
        self,
        scope: &str,
        form: ReferenceForm,
        owners: &mut HashSet<String>,
        modules: &mut HashSet<String>,
    ) -> Result<(), String> {
        if !self.root.is_absolute() || self.root.components().any(|c| c == Component::ParentDir) {
            return Err(format!("Invalid {scope} reference root."));
        }
        let mut rows = Vec::with_capacity(self.files.len());
        let start = owners.len();
        for file in self.files {
            let name = file
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| name.len() > form.suffix().len() && name.ends_with(form.suffix()))
                .ok_or_else(|| format!("Invalid {scope} reference name."))?;
            let expected = self.root.join(name);
            if !policy::same_bytes(
                file.path.as_os_str().as_encoded_bytes(),
                expected.as_os_str().as_encoded_bytes(),
            ) {
                return Err(format!("Unexpected {scope} path for '{name}'."));
            }
            rows.push(policy::ManifestRow {
                name: name.as_bytes(),
                identity: file.identity.as_bytes(),
                mvid: file.mvid.as_bytes(),
                digest: file.sha256.as_bytes(),
            });
            owners.insert(name.to_ascii_lowercase());
            if !modules.insert(file.mvid.to_owned()) {
                return Err(format!("Duplicate module in {scope} references."));
            }
        }
        let wire = policy::manifest_bytes(scope.as_bytes(), &rows)
            .ok_or_else(|| format!("Invalid field in {scope} references."))?;
        if !policy::manifest_matches(
            self.files.len(),
            owners.len() - start,
            &Sha256::digest(wire),
            &self.sha256,
        ) {
            return Err(format!(
                "Ordered {scope} references do not match the pinned selection."
            ));
        }
        Ok(())
    }
}

impl PinnedReferences<'_> {
    fn check_lists(self, form: ReferenceForm) -> Result<(), String> {
        // Finish checking both lists, including files with no visible types,
        // before consulting the filesystem for either one.
        let mut owners = HashSet::new();
        let mut modules = HashSet::new();
        self.framework
            .check("framework", form, &mut owners, &mut modules)?;
        self.application
            .check("application", form, &mut owners, &mut modules)?;
        Ok(())
    }

    fn validate(self, form: ReferenceForm) -> Result<(), String> {
        self.check_lists(form)?;
        for file in self.framework.files.iter().chain(self.application.files) {
            let metadata = file
                .path
                .symlink_metadata()
                .map_err(|e| format!("{}: {e}", file.path.display()))?;
            if !metadata.is_file() {
                return Err(format!(
                    "Expected a regular reference file '{}'.",
                    file.path.display()
                ));
            }
        }
        Ok(())
    }

    /// Check both complete lists, then derive all views from the same images.
    pub fn facts(self) -> Result<ReferenceFacts, String> {
        self.facts_as(ReferenceForm::Image)
    }

    pub(crate) fn facts_as(self, form: ReferenceForm) -> Result<ReferenceFacts, String> {
        self.validate(form)?;
        collect_facts(self.framework.files, self.application.files, form)
    }

    pub(crate) fn for_project(self, assemblies: &Path) -> Result<Self, String> {
        if !policy::same_bytes(
            assemblies.as_os_str().as_encoded_bytes(),
            self.application.root.as_os_str().as_encoded_bytes(),
        ) {
            return Err("Application references do not belong to this project.".into());
        }
        Ok(self)
    }

    pub(crate) fn public_types(
        self,
        assemblies: &Path,
        form: ReferenceForm,
    ) -> Result<Vec<String>, String> {
        self.for_project(assemblies)?.validate(form)?;
        read_selected(self.framework.files, self.application.files, form, None)
    }

    // An assembly dependency check reads just the designated application
    // member. Check both manifests before opening it, even for a single row.
    pub(crate) fn application_tables(self, root: &Path, owner: &str) -> Result<Vec<u8>, String> {
        self.for_project(root)?.check_lists(ReferenceForm::Tables)?;
        let name = format!("{owner}.ecma335");
        let item = self
            .application
            .files
            .iter()
            .find(|item| item.path.file_name() == Some(name.as_ref()))
            .ok_or_else(|| format!("Missing application reference {owner}."))?;
        let entry = item
            .path
            .symlink_metadata()
            .map_err(|e| format!("{}: {e}", item.path.display()))?;
        if !entry.is_file() {
            return Err(format!(
                "Expected a regular reference file '{}'.",
                item.path.display()
            ));
        }
        let bytes = architecture_checkout::read_input(item.path).map_err(|e| e.to_string())?;
        authenticated(*item, owner, &bytes, ReferenceForm::Tables)?;
        Ok(bytes)
    }
}

/// Return sorted, case-sensitive public top-level TypeDef names with CLR arity.
/// The caller authenticates both complete selections and their resolved paths.
/// Only a repeated path with identical expectations in one scope shares a read.
/// Multiple owners of one type cannot be represented by this binding interface.
pub fn references(
    framework: &[Assembly<'_>],
    application: &[Assembly<'_>],
) -> Result<Vec<String>, String> {
    read_selected(framework, application, ReferenceForm::Image, None)
}

/// Views of one complete selection. Keep them together for each compilation.
#[derive(Debug)]
pub struct ReferenceFacts {
    public_types: Vec<String>,
    census: CensusFacts,
}

#[derive(Debug, Default)]
struct CensusFacts {
    occupied_roots: BTreeSet<String>,
    public_interfaces: BTreeSet<String>,
    extensions: extensions::Evidence,
}

impl ReferenceFacts {
    /// The same positive binding input as [references].
    pub fn public_types(&self) -> &[String] {
        &self.public_types
    }

    /// Public top-level interface definitions, using the exact names and CLR
    /// arities in [Self::public_types]. This does not establish implementations.
    pub fn public_interfaces(&self) -> &BTreeSet<String> {
        &self.census.public_interfaces
    }

    /// The supported framework conversions and member signatures from this
    /// selection. Missing evidence affects only queries requiring these facts.
    pub fn extension_facts(&self) -> Result<ExtensionFacts, String> {
        self.census.extensions.facts()
    }

    /// Top-level namespace and global type names, independent of accessibility
    /// and arity. Occupancy alone does not imply a successful binding.
    pub fn occupied_roots(&self) -> &BTreeSet<String> {
        &self.census.occupied_roots
    }
}

/// Inspect both complete, caller-authenticated inventories in a single pass.
/// Missing roots still require source, alias and scope checks in the graph.
pub fn reference_facts(
    framework: &[Assembly<'_>],
    application: &[Assembly<'_>],
) -> Result<ReferenceFacts, String> {
    collect_facts(framework, application, ReferenceForm::Image)
}

fn collect_facts(
    framework: &[Assembly<'_>],
    application: &[Assembly<'_>],
    form: ReferenceForm,
) -> Result<ReferenceFacts, String> {
    let mut census = CensusFacts::default();
    let public_types = read_selected(framework, application, form, Some(&mut census))?;
    Ok(ReferenceFacts {
        public_types,
        census,
    })
}

fn read_selected(
    framework: &[Assembly<'_>],
    application: &[Assembly<'_>],
    form: ReferenceForm,
    mut census: Option<&mut CensusFacts>,
) -> Result<Vec<String>, String> {
    if framework.is_empty() || application.is_empty() {
        return Err("Expected framework and application references.".into());
    }
    let mut paths = HashMap::new();
    let mut assemblies = HashSet::new();
    let mut modules = HashSet::new();
    let mut types = BTreeMap::new();
    let mut inspected = 0;
    let mut repeated = 0;
    for (scope, files) in [("framework", framework), ("application", application)] {
        for &item in files {
            // Check the raw suffix before the checkout reader normalizes
            // a trailing '/.' or cancels '..' across a symlink.
            if !item.path.is_absolute()
                || !item
                    .path
                    .as_os_str()
                    .as_encoded_bytes()
                    .ends_with(form.suffix().as_bytes())
                || item.path.components().any(|c| c == Component::ParentDir)
            {
                return Err(format!(
                    "Expected a resolved assembly path: '{}'.",
                    item.path.display()
                ));
            }
            let owner = item
                .path
                .file_name()
                .and_then(|s| s.to_str())
                .and_then(|s| s.strip_suffix(form.suffix()))
                .filter(|name| !name.is_empty())
                .ok_or_else(|| format!("Invalid assembly path '{}'.", item.path.display()))?;
            let repeat = paths
                .insert(item.path.as_os_str(), (scope, item))
                .map(|previous| previous == (scope, item));
            match policy::reference_step(
                repeat,
                assemblies.insert(owner.to_ascii_lowercase()),
                modules.insert(item.mvid),
            ) {
                ReferenceStep::Reuse => {
                    repeated += 1;
                    continue;
                }
                ReferenceStep::Conflict => {
                    return Err(format!(
                        "Conflicting reference at '{}'.",
                        item.path.display()
                    ));
                }
                ReferenceStep::Read => {}
            }
            let bytes = architecture_checkout::read_input(item.path).map_err(|e| e.to_string())?;
            authenticated(item, owner, &bytes, form)
                .and_then(|metadata| {
                    let runtime = if scope == "framework" { framework } else { &[] };
                    add_types(&metadata, owner, &mut types, census.as_deref_mut(), runtime)
                })
                .map_err(|e| format!("{}: {e}", item.path.display()))?;
            inspected += 1;
        }
    }
    if let Some(census) = census
        && !policy::complete_roots(
            framework.len() + application.len(),
            inspected,
            repeated,
            census.occupied_roots.len(),
        )
    {
        return Err("Incomplete platform root evidence.".into());
    }
    Ok(types.into_keys().collect())
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

// Keep the authenticated metadata available independently of the projection.
// Verify and decode the same bytes, including for repeated invocations.
fn authenticated<'a>(
    item: Assembly<'_>,
    owner: &str,
    bytes: &'a [u8],
    form: ReferenceForm,
) -> Result<Metadata<'a>, String> {
    if !policy::reference_allowed(
        form,
        bytes.get(..4).unwrap_or_default(),
        digest(bytes).as_bytes(),
        item.sha256.as_bytes(),
    ) {
        return Err("Assembly SHA-256 or representation mismatch.".into());
    }
    let metadata = match form {
        ReferenceForm::Image => assembly_metadata(bytes, owner)?,
        ReferenceForm::Tables => metadata_only(bytes, owner)?,
    };
    let tables = metadata.tables();
    if tables.row_count(TableId::Module) != 1 {
        return Err("Expected one module definition.".into());
    }
    let module = tables.module(1).map_err(invalid)?;
    if metadata.strings().str(module.name).map_err(invalid)? != format!("{owner}.dll") {
        return Err("Module name does not match the selected file.".into());
    }
    let mvid = metadata.guids().get(module.mvid).map_err(invalid)?;
    let definition = tables.assembly(1).map_err(invalid)?;
    let culture = metadata
        .strings()
        .str(definition.culture)
        .map_err(invalid)?;
    let culture = if culture.is_empty() {
        "neutral"
    } else {
        culture
    };
    let key = metadata
        .blobs()
        .get(definition.public_key)
        .map_err(invalid)?;
    if (definition.flags & 1 != 0) == key.is_empty() {
        return Err("Inconsistent assembly public key.".into());
    }
    // The supported display identity has no Retargetable or WindowsRuntime suffix.
    if definition.flags & 0x0f00 != 0 {
        return Err("Unsupported assembly identity flags.".into());
    }
    let token = if key.is_empty() {
        "null".to_owned()
    } else {
        // CLR display identity uses the last eight SHA-1 bytes in reverse order.
        Sha1::digest(key)
            .iter()
            .rev()
            .take(8)
            .map(|b| format!("{b:02x}"))
            .collect()
    };
    let identity = format!(
        "{owner}, Version={}.{}.{}.{}, Culture={culture}, PublicKeyToken={token}",
        definition.major_version,
        definition.minor_version,
        definition.build_number,
        definition.revision_number,
    );
    if mvid == Guid::ZERO
        || !policy::reference_identity(
            identity.as_bytes(),
            item.identity.as_bytes(),
            mvid.to_string().as_bytes(),
            item.mvid.as_bytes(),
        )
    {
        return Err("Assembly identity or MVID mismatch.".into());
    }
    Ok(metadata)
}

fn invalid(error: cildec::Error) -> String {
    error.to_string()
}

fn add_types<'a>(
    metadata: &Metadata<'_>,
    owner: &'a str,
    types: &mut BTreeMap<String, &'a str>,
    mut census: Option<&mut CensusFacts>,
    framework: &[Assembly<'_>],
) -> Result<(), String> {
    let mut image = census
        .as_ref()
        .and_then(|_| extensions::Image::new(metadata, owner, framework));
    let tables = metadata.tables();
    let strings = metadata.strings();
    let count = tables.row_count(TableId::TypeDef);
    let mut nested = HashSet::new();
    for (_, row) in tables.iter::<NestedClassRow>() {
        let row = row.map_err(invalid)?;
        let child = row.nested_class.get();
        let parent = row.enclosing_class.get();
        if child == 0 || child > count || parent == 0 || parent >= child || !nested.insert(child) {
            return Err("Invalid nested type relationship.".into());
        }
        if census.is_some() && parent == 1 {
            return Err("A nested type cannot be owned by the module TypeDef.".into());
        }
    }
    if count == 0 {
        return Err("Missing module TypeDef.".into());
    }
    for (id, row) in tables.iter::<TypeDefRow>() {
        let row = row.map_err(invalid)?;
        let name = strings.str(row.type_name).map_err(invalid)?;
        let child = nested.contains(&id);
        let (public, interface) = policy::definition_kind(row.flags, child, name.as_bytes())
            .ok_or_else(|| format!("Invalid TypeDef row {id}."))?;
        if id == 1 && (name != "<Module>" || public) {
            return Err("Invalid module TypeDef.".into());
        }
        if !public && census.is_none() {
            continue;
        }
        let ns = strings.str(row.type_namespace).map_err(invalid)?;
        if let Some(facts) = census.as_deref_mut() {
            add_root(&mut facts.occupied_roots, ns, name, id == 1, child)?;
        }
        if public {
            let full = if ns.is_empty() {
                name.to_owned()
            } else {
                format!("{ns}.{name}")
            };
            match types.entry(full) {
                Entry::Vacant(entry) => {
                    if interface && let Some(facts) = census.as_deref_mut() {
                        facts.public_interfaces.insert(entry.key().clone());
                    }
                    if let Some(image) = &mut image {
                        image.definition(entry.key(), id);
                    }
                    entry.insert(owner);
                }
                Entry::Occupied(entry) => {
                    return Err(format!(
                        "Conflicting definition of {} in {} and {owner}.",
                        entry.key(),
                        entry.get()
                    ));
                }
            }
        }
    }
    if let Some(census) = census {
        add_exports(metadata, &mut census.occupied_roots, image.as_mut())?;
        if let Some(image) = image {
            census.extensions.observe(image);
        }
    }
    Ok(())
}

fn add_root(
    roots: &mut BTreeSet<String>,
    namespace: &str,
    name: &str,
    module: bool,
    nested: bool,
) -> Result<(), String> {
    if name.is_empty() || name.contains('.') {
        return Err("Invalid metadata type name.".into());
    }
    let root = match policy::metadata_root(module, nested, !namespace.is_empty()) {
        MetadataRoot::Skip if namespace.is_empty() => return Ok(()),
        MetadataRoot::Skip => return Err("Invalid module or nested metadata namespace.".into()),
        MetadataRoot::Namespace => {
            if namespace.contains('`') || namespace.split('.').any(str::is_empty) {
                return Err("Invalid metadata namespace.".into());
            }
            &namespace[..policy::root_end(namespace.as_bytes(), true)]
        }
        MetadataRoot::GlobalType => {
            let (base, suffix) = name.split_at(policy::root_end(name.as_bytes(), false));
            if let Some(arity) = suffix.strip_prefix('`')
                && (base.is_empty()
                    || arity.starts_with('0')
                    || !arity.bytes().all(|c| c.is_ascii_digit())
                    || arity.parse::<u16>().is_err())
            {
                return Err("Invalid global type arity.".into());
            }
            base
        }
    };
    if !roots.contains(root) {
        roots.insert(root.to_owned());
    }
    Ok(())
}

fn add_exports(
    metadata: &Metadata<'_>,
    roots: &mut BTreeSet<String>,
    mut image: Option<&mut extensions::Image<'_, '_>>,
) -> Result<(), String> {
    let tables = metadata.tables();
    let strings = metadata.strings();
    let module = tables.module(1).map_err(invalid)?;
    if module.generation != 0
        || !module.enc_id.is_empty()
        || !module.enc_base_id.is_empty()
        || metadata.stream("#JTD").is_some()
        || tables.row_count(TableId::EncLog) != 0
        || tables.row_count(TableId::EncMap) != 0
    {
        return Err("Incomplete edit-and-continue metadata.".into());
    }
    // Extra metadata-bearing files could also declare inaccessible types.
    for (_, file) in tables.iter::<FileRow>() {
        if file.map_err(invalid)?.flags != 1 {
            return Err("Incomplete metadata for a multi-module assembly.".into());
        }
    }
    // One-based parents, with zero denoting a top-level forwarder.
    let mut parents = vec![0];
    for (id, row) in tables.iter::<ExportedTypeRow>() {
        let row = row.map_err(invalid)?;
        // Implementation has a two-bit tag. The typed token masks its RID
        // to 24 bits, so validate the original column before following it.
        let target = tables
            .raw_column(TableId::ExportedType, id, 4)
            .map_err(invalid)?
            >> 2;
        if target != row.implementation.rid() {
            return Err(format!("Oversized ExportedType target at row {id}."));
        }
        let table = match row.implementation.table() {
            Some(table @ (TableId::AssemblyRef | TableId::ExportedType)) => table,
            _ => return Err(format!("Unsupported ExportedType target at row {id}.")),
        };
        let parent = policy::export_parent(
            table == TableId::AssemblyRef,
            row.flags,
            row.type_def_id,
            target,
            tables.row_count(table),
        )
        .ok_or_else(|| format!("Invalid ExportedType row {id}."))?;
        if parent == 0 {
            let destination = tables.assembly_ref(target).map_err(invalid)?;
            if strings.str(destination.name).map_err(invalid)?.is_empty() {
                return Err("Missing forwarded assembly name.".into());
            }
        }
        let ns = strings.str(row.type_namespace).map_err(invalid)?;
        let name = strings.str(row.type_name).map_err(invalid)?;
        add_root(roots, ns, name, false, parent != 0)?;
        if parent == 0
            && let Some(image) = &mut image
        {
            image.forwarder(ns, name, row.implementation);
        }
        parents.push(parent);
    }
    // A child may precede its parent. Mark each path with its starting row
    // so that shared suffixes only need to be visited once.
    let mut seen = vec![0; parents.len()];
    for start in 1..parents.len() {
        let mut at = start;
        while at != 0 && seen[at] == 0 {
            seen[at] = start;
            at = parents[at] as usize;
        }
        if seen[at] == start {
            return Err("Cyclic ExportedType chain.".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    // Inert one-section PE32. The CLI metadata contains a TypeRef and
    // a forwarder as well as internal, nested and public TypeDefs.
    fn image(owner: &str, public: &str, tag: u8) -> Vec<u8> {
        fixture(owner, public, tag, "", &[("Forwarded", "", 5)], None)
    }

    fn fixture(
        owner: &str,
        public: &str,
        tag: u8,
        internal_ns: &str,
        exports: &[(&str, &str, u16)],
        file_flags: Option<u16>,
    ) -> Vec<u8> {
        let mut bytes = vec![0; 0x600];
        let mut word = |at: usize, value: u32| {
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        };
        for (at, value) in [
            (0, 0x5a4d),
            (0x3c, 0x80),
            (0x80, 0x4550),
            (0x84, 0x1014c),
            (0x94, 0xe0),
            (0x98, 0x10b),
            (0xf4, 16),
            (0x168, 0x2000),
            (0x16c, 72),
            (0x180, 0x400),
            (0x184, 0x2000),
            (0x188, 0x400),
            (0x18c, 0x200),
            (0x200, 72),
            (0x208, 0x2048),
            (0x20c, 0x3b8),
        ] {
            word(at, value);
        }
        let root = 0x248;
        word(root, 0x424a5342);
        word(root + 12, 4);
        word(root + 20, 4 << 16);
        let mut cursor = root + 24;
        for (name, offset, size) in [
            ("#~", 0x60, 0x160),
            ("#Strings", 0x1c0, 0x100),
            ("#GUID", 0x2c0, 16),
            ("#Blob", 0x2d0, 4),
        ] {
            word(cursor, offset);
            word(cursor + 4, size);
            for part in format!("{name}\0").as_bytes().chunks(4) {
                let mut field = [0; 4];
                field[..part.len()].copy_from_slice(part);
                word(cursor + 8, u32::from_le_bytes(field));
                cursor += 4;
            }
            cursor += 8;
        }
        let tables = root + 0x60;
        word(tables + 4, 0x0100_0002);
        word(tables + 8, 7); // Module, TypeRef, TypeDef
        let file = u32::from(file_flags.is_some());
        word(tables + 12, 1 | 1 << 3 | file << 6 | 1 << 7 | 1 << 9);
        let mut counts = vec![1, 1, 4, 1, 1];
        counts.extend(file_flags.map(|_| 1));
        counts.extend([exports.len() as u32, 1]);
        let mut cursor = tables + 24 + 4 * counts.len();
        for (i, count) in counts.into_iter().enumerate() {
            word(tables + 24 + 4 * i, count);
        }
        let mut strings = vec![0];
        let mut add = |s: &str| {
            let index = strings.len() as u16;
            strings.extend(s.as_bytes());
            strings.push(0);
            index
        };
        let scope = if tag == 1 { add("Example") } else { 0 };
        let mut row = |words: &[u16]| {
            for value in words {
                bytes[cursor..cursor + 2].copy_from_slice(&value.to_le_bytes());
                cursor += 2;
            }
        };
        row(&[0, add(&format!("{owner}.dll")), 1, 0, 0]); // Module
        row(&[6, add("OnlyReferenced"), 0]); // TypeRef
        row(&[0, 0, add("<Module>"), 0, 0, 1, 1]);
        row(&[1, 0x10, add(public), scope, 0, 1, 1]);
        let internal = if internal_ns.is_empty() {
            0
        } else {
            add(internal_ns)
        };
        row(&[0, 0, add("Internal"), internal, 0, 1, 1]);
        row(&[2, 0, add("Nested"), 0, 0, 1, 1]);
        row(&[0, 0, 1, 0, 0, 0, 0, 0, 0, add(owner), 0]); // Assembly
        row(&[1, 0, 0, 0, 0, 0, 0, add("Dependency"), 0, 0]); // AssemblyRef
        if let Some(flags) = file_flags {
            row(&[flags, 0, add("Extra.netmodule"), 0]);
        }
        for &(name, ns, target) in exports {
            let flags = if target & 3 == 1 { 0x20 } else { 0 };
            let ns = if ns.is_empty() { 0 } else { add(ns) };
            row(&[0, flags, 0, 0, add(name), ns, target]);
        }
        row(&[4, 2]); // NestedClass
        bytes[root + 0x1c0..root + 0x1c0 + strings.len()].copy_from_slice(&strings);
        bytes[root + 0x2c0] = tag;
        bytes
    }

    const FX: &str = "Fx, Version=1.0.0.0, Culture=neutral, PublicKeyToken=null";
    const APP: &str = "App, Version=1.0.0.0, Culture=neutral, PublicKeyToken=null";
    const FX_ID: &str = "00000001-0000-0000-0000-000000000000";
    const APP_ID: &str = "00000002-0000-0000-0000-000000000000";

    fn with_files(test: impl FnOnce(Assembly<'_>, Assembly<'_>)) {
        let dir = tempfile::tempdir().unwrap();
        let fx = dir.path().join("Fx.dll");
        let app = dir.path().join("App.dll");
        let f = image("Fx", "Generic`1", 1);
        let a = image("App", "Entry", 2);
        fs::write(&fx, &f).unwrap();
        fs::write(&app, &a).unwrap();
        fs::write(dir.path().join("Adapter.dll"), b"unselected").unwrap();
        test(
            Assembly {
                path: &fx,
                identity: FX,
                mvid: FX_ID,
                sha256: &digest(&f),
            },
            Assembly {
                path: &app,
                identity: APP,
                mvid: APP_ID,
                sha256: &digest(&a),
            },
        );
    }

    fn pin<'a>(scope: &str, files: &'a [Assembly<'a>]) -> ReferenceManifest<'a> {
        let mut wire = String::new();
        for file in files {
            let name = file.path.file_name().unwrap().to_str().unwrap();
            wire.push_str(&format!(
                "{scope}\t{name}\t{}\t{}\t{}\n",
                file.identity, file.mvid, file.sha256
            ));
        }
        ReferenceManifest {
            root: files[0].path.parent().unwrap(),
            sha256: Sha256::digest(wire).into(),
            files,
        }
    }

    // Use the same synthetic declarations as the image reader. The data
    // fixture has no executable header, resources or unreferenced sections.
    fn tables_for(owner: &str, name: &str, tag: u8) -> Vec<u8> {
        let pe = image(owner, name, tag);
        let md = assembly_metadata(&pe, owner).unwrap();
        let tables = md.tables();
        let end = TableId::ALL
            .iter()
            .map(|id| {
                let layout = tables.layout(*id);
                layout.data_offset + layout.byte_size()
            })
            .max()
            .unwrap()
            .next_multiple_of(4);
        let strings = md.strings().data();
        let last = strings.iter().rposition(|byte| *byte != 0).unwrap();
        let mut data = b"BSJB\x01\0\x01\0\0\0\0\0\x0c\0\0\0v4.0.30319\0\0\0\0\x04\0".to_vec();
        let streams = [
            ("#~", &tables.data()[..end]),
            ("#Strings", &strings[..(last + 2).next_multiple_of(4)]),
            ("#GUID", md.guids().data()),
            ("#Blob", md.blobs().data()),
        ];
        let mut offset = data.len()
            + streams
                .iter()
                .map(|(s, _)| 8 + (s.len() + 1).next_multiple_of(4))
                .sum::<usize>();
        for (stream, payload) in streams {
            data.extend_from_slice(&(offset as u32).to_le_bytes());
            data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            data.extend_from_slice(stream.as_bytes());
            data.resize((data.len() + 1).next_multiple_of(4), 0);
            offset += payload.len();
        }
        for (_, payload) in streams {
            data.extend_from_slice(payload);
        }
        data
    }

    #[test]
    fn data_manifests_preserve_identity_and_never_fall_back_to_images() {
        let dir = tempfile::tempdir().unwrap();
        let f = tables_for("Fx", "Generic`1", 1);
        let a = tables_for("App", "Entry", 2);
        let fx = Assembly {
            path: &dir.path().join("Fx.ecma335"),
            identity: FX,
            mvid: FX_ID,
            sha256: &digest(&f),
        };
        let app = Assembly {
            path: &dir.path().join("App.ecma335"),
            identity: APP,
            mvid: APP_ID,
            sha256: &digest(&a),
        };
        fs::write(fx.path, &f).unwrap();
        fs::write(app.path, &a).unwrap();
        let framework = pin("framework", std::slice::from_ref(&fx));
        let application = pin("application", std::slice::from_ref(&app));
        let pins = PinnedReferences {
            framework,
            application,
        };
        let read = || pins.facts_as(ReferenceForm::Tables);
        let check = || {
            let got = read().unwrap();
            with_files(|ff, aa| {
                let expected = reference_facts(&[ff], &[aa]).unwrap();
                assert_eq!(got.public_types(), expected.public_types());
                assert_eq!(got.occupied_roots(), expected.occupied_roots());
                assert_eq!(got.public_interfaces(), expected.public_interfaces());
            });
            assert_eq!(pins.application_tables(dir.path(), "App").unwrap(), a);
        };
        check();
        assert!(pins.facts().is_err());
        assert!(pins.application_tables(dir.path(), "Fx").is_err());
        assert!(
            pins.application_tables(&dir.path().join("other"), "App")
                .is_err()
        );
        let bad = PinnedReferences {
            framework: ReferenceManifest {
                sha256: [0; 32],
                ..framework
            },
            application,
        };
        assert!(bad.application_tables(dir.path(), "App").is_err());
        fs::write(app.path, &f).unwrap();
        assert!(read().is_err());
        assert!(pins.application_tables(dir.path(), "App").is_err());
        let binary = image("App", "Entry", 2);
        fs::write(app.path, &binary).unwrap();
        let reissued = Assembly {
            sha256: &digest(&binary),
            ..app
        };
        let updated = PinnedReferences {
            framework,
            application: pin("application", std::slice::from_ref(&reissued)),
        };
        assert!(updated.facts_as(ReferenceForm::Tables).is_err());
        assert!(updated.application_tables(dir.path(), "App").is_err());
        fs::remove_file(app.path).unwrap();
        assert!(read().is_err());
        fs::write(app.path, &a).unwrap();
        check();
    }

    #[test]
    fn complete_pins_precede_file_reads_and_bind_the_order_of_each_group() {
        with_files(|fx, app| {
            let extra = Assembly {
                path: &fx.path.with_file_name("Extra.dll"),
                identity: "Extra",
                mvid: "third",
                ..fx
            };
            let rows = [fx, extra];
            let framework = pin("framework", &rows);
            let application = pin("application", std::slice::from_ref(&app));
            let check = |files: &[Assembly<'_>]| {
                PinnedReferences {
                    framework: ReferenceManifest { files, ..framework },
                    application,
                }
                .facts()
                .unwrap_err()
            };
            for bad in [
                &[][..],
                &[fx],
                &[extra, fx],
                &[fx, fx],
                &[extra],
                &[fx, extra, app],
            ] {
                let message = check(bad);
                assert!(message.contains("framework references"), "{message}");
            }
            // Even a matching digest cannot authorize duplicate names or modules.
            let dup = Assembly {
                mvid: "other",
                ..fx
            };
            assert!(
                PinnedReferences {
                    framework: pin("framework", &[fx, dup]),
                    application
                }
                .facts()
                .unwrap_err()
                .contains("framework references")
            );
            assert!(
                PinnedReferences {
                    framework,
                    application: pin("application", &[fx])
                }
                .facts()
                .unwrap_err()
                .contains("Duplicate module")
            );
            fs::remove_file(fx.path).unwrap();
            let selection = PinnedReferences {
                framework,
                application,
            };
            assert!(selection.facts().unwrap_err().contains("Fx.dll"));
            for bad in [
                Assembly {
                    identity: FX,
                    ..app
                },
                Assembly {
                    mvid: "another",
                    ..app
                },
                Assembly {
                    sha256: fx.sha256,
                    ..app
                },
                Assembly {
                    path: &app.path.with_file_name("Wrong.dll"),
                    ..app
                },
            ] {
                let error = PinnedReferences {
                    application: ReferenceManifest {
                        files: &[bad],
                        ..application
                    },
                    ..selection
                }
                .facts()
                .unwrap_err();
                assert!(error.contains("application references"), "{error}");
            }
            assert!(
                PinnedReferences {
                    application: pin("framework", &[app]),
                    ..selection
                }
                .facts()
                .unwrap_err()
                .contains("application references")
            );
            for invalid in ["", "x\ty", "x\ny", "x\ry", "x\0y"] {
                let row = Assembly {
                    identity: invalid,
                    ..app
                };
                let error = PinnedReferences {
                    application: pin("application", &[row]),
                    ..selection
                }
                .facts()
                .unwrap_err();
                assert!(error.contains("Invalid field"), "{error}");
            }
        });
    }

    #[test]
    fn the_same_pins_recheck_paths_bytes_and_both_views_on_every_call() {
        with_files(|fx, app| {
            let framework = pin("framework", std::slice::from_ref(&fx));
            let application = pin("application", std::slice::from_ref(&app));
            let selection = PinnedReferences {
                framework,
                application,
            };
            let root = application.root;
            let baseline = reference_facts(&[fx], &[app]).unwrap();
            let compare = || {
                assert_eq!(
                    selection.public_types(root, ReferenceForm::Image).unwrap(),
                    baseline.public_types()
                );
                let current = selection.facts().unwrap();
                assert_eq!(current.public_types(), baseline.public_types());
                assert_eq!(current.occupied_roots(), baseline.occupied_roots());
                assert_eq!(current.public_interfaces(), baseline.public_interfaces());
            };
            compare();
            let alias = root.join("alias");
            fs::create_dir(&alias).unwrap();
            assert!(
                selection
                    .public_types(&alias, ReferenceForm::Image)
                    .is_err()
            );
            let copy = alias.join("App.dll");
            fs::copy(app.path, &copy).unwrap();
            for path in [
                copy.clone(),
                root.join("./App.dll"),
                alias.join("../App.dll"),
                app.path.join("."),
            ] {
                let changed = Assembly { path: &path, ..app };
                let list = ReferenceManifest {
                    files: &[changed],
                    ..application
                };
                assert!(
                    PinnedReferences {
                        application: list,
                        ..selection
                    }
                    .facts()
                    .is_err()
                );
            }
            for bad in [Path::new("."), &alias.join("..")] {
                let path = bad.join("App.dll");
                let changed = Assembly { path: &path, ..app };
                let list = ReferenceManifest {
                    root: bad,
                    files: &[changed],
                    ..application
                };
                assert!(
                    PinnedReferences {
                        application: list,
                        ..selection
                    }
                    .facts()
                    .unwrap_err()
                    .contains("reference root")
                );
            }
            fs::remove_file(app.path).unwrap();
            assert!(selection.facts().is_err());
            std::os::unix::fs::symlink(&copy, app.path).unwrap();
            assert!(selection.facts().unwrap_err().contains("regular"));
            fs::remove_file(app.path).unwrap();
            fs::copy(fx.path, app.path).unwrap();
            assert!(selection.facts().is_err());
            fs::copy(copy, app.path).unwrap();
            compare();
        });
    }

    #[test]
    fn selected_definitions_preserve_clr_arity_and_global_names() {
        with_files(|fx, app| {
            let expected = ["Entry", "Example.Generic`1"];
            assert_eq!(references(&[fx, fx], &[app]).unwrap(), expected);
            assert_eq!(references(&[fx], &[app, app]).unwrap(), expected);
            assert!(references(&[], &[app]).is_err());
            assert!(references(&[fx], &[]).is_err());
            assert!(references(&[fx], &[app, fx]).is_err());
            let alias = app.path.parent().unwrap().join("./App.dll");
            assert!(
                references(
                    &[fx],
                    &[
                        app,
                        Assembly {
                            path: &alias,
                            ..app
                        }
                    ]
                )
                .is_err()
            );
            let repeated_module = Assembly {
                mvid: fx.mvid,
                ..app
            };
            assert!(
                references(&[fx], &[repeated_module])
                    .unwrap_err()
                    .contains("Conflicting reference")
            );
        });
    }

    #[test]
    fn paths_and_assembly_names_are_checked_before_use() {
        with_files(|fx, app| {
            let base = app.path.parent().unwrap();
            let renamed = base.join("Different.dll");
            fs::copy(app.path, &renamed).unwrap();
            let read = |path: &Path| references(&[fx], &[Assembly { path, ..app }]);
            assert!(
                read(&renamed)
                    .unwrap_err()
                    .contains("Expected assembly Different")
            );
            assert!(read(Path::new("App.dll")).is_err());
            assert!(read(&base.join("unused/../App.dll")).is_err());
            assert!(read(&app.path.join(".")).is_err());
            let alias = base.join("aPP.dll");
            let other = Assembly {
                path: &alias,
                mvid: "distinct",
                ..app
            };
            assert!(
                references(&[fx], &[app, other])
                    .unwrap_err()
                    .contains("Conflicting reference")
            );
        });
    }

    #[test]
    fn conflicting_declarations_and_substitutions_do_not_reuse_a_read() {
        with_files(|fx, app| {
            for wrong in [
                Assembly {
                    identity: FX,
                    ..app
                },
                Assembly {
                    identity: &APP.replace("1.0.", "2.0."),
                    ..app
                },
                Assembly {
                    mvid: "00000003-0000-0000-0000-000000000000",
                    ..app
                },
                Assembly {
                    sha256: fx.sha256,
                    ..app
                },
            ] {
                assert!(references(&[fx], &[wrong]).is_err());
                assert!(references(&[fx], &[app, wrong]).is_err());
            }
            let run = || references(&[fx], &[app]);
            fs::remove_file(app.path).unwrap();
            assert!(run().is_err());
            fs::copy(fx.path, app.path).unwrap();
            assert!(run().unwrap_err().contains("SHA-256"));
            assert!(
                references(
                    &[fx],
                    &[Assembly {
                        sha256: fx.sha256,
                        ..app
                    }]
                )
                .unwrap_err()
                .contains("Expected assembly App")
            );
            fs::write(app.path, image("App", "Entry", 2)).unwrap();
            assert_eq!(run().unwrap(), ["Entry", "Example.Generic`1"]);
        });
    }

    #[test]
    fn ambiguous_definitions_and_inconsistent_metadata_fail_closed() {
        with_files(|fx, app| {
            let check = |bytes: &[u8]| {
                fs::write(app.path, bytes).unwrap();
                references(
                    &[fx],
                    &[Assembly {
                        sha256: &digest(bytes),
                        ..app
                    }],
                )
            };
            let mut clash = image("App", "Generic`1", 1);
            clash[0x248 + 0x2c0] = 2;
            assert!(
                check(&clash)
                    .unwrap_err()
                    .contains("Conflicting definition of Example.Generic`1")
            );
            assert!(check(&image("App", "", 2)).is_err());
            let source = image("App", "Entry", 2);
            let first_type = 0x248 + 0x60 + 52 + 10 + 6;
            for (pos, value) in [
                (first_type + 14, 2),       // public row claims to be nested
                (first_type + 42, 1),       // nested row claims to be top-level
                (first_type + 14 + 5, 255), // string index outside heap
                (0x248 + 0x2c0, 0),         // no MVID
            ] {
                let mut bad = source.clone();
                bad[pos] = value;
                assert!(check(&bad).is_err());
            }
            assert!(check(&source[..0x300]).is_err());
            assert_eq!(check(&source).unwrap(), ["Entry", "Example.Generic`1"]);
        });
    }

    #[test]
    fn paired_views_are_scoped_to_the_authenticated_inputs() {
        with_files(|fx, app| {
            let facts = reference_facts(&[fx, fx], &[app]).unwrap();
            assert_eq!(facts.public_types(), ["Entry", "Example.Generic`1"]);
            assert_eq!(
                facts.occupied_roots(),
                &["Entry", "Example", "Forwarded", "Internal"]
                    .map(String::from)
                    .into_iter()
                    .collect::<BTreeSet<_>>()
            );
            assert!(reference_facts(&[], &[app]).is_err());
            assert!(reference_facts(&[fx], &[]).is_err());
            assert!(reference_facts(&[fx], &[app, fx]).is_err());
            assert!(reference_facts(&[fx], &[app, Assembly { mvid: FX_ID, ..app }]).is_err());

            let source = image("App", "Global`12", 2);
            let check = |bytes: &[u8]| {
                fs::write(app.path, bytes).unwrap();
                reference_facts(
                    &[fx],
                    &[Assembly {
                        sha256: &digest(bytes),
                        ..app
                    }],
                )
            };
            let other = check(&source).unwrap();
            assert!(other.occupied_roots().contains("Global"));
            assert!(!other.occupied_roots().contains("Global`12"));
            assert!(!facts.occupied_roots().contains("Global"));
            assert!(reference_facts(&[fx], &[app]).is_err());
            fs::remove_file(app.path).unwrap();
            assert!(reference_facts(&[fx], &[app]).is_err());
            fs::write(app.path, image("App", "Entry", 2)).unwrap();
            let restored = reference_facts(&[fx], &[app]).unwrap();
            assert_eq!(restored.public_types(), facts.public_types());
            assert_eq!(restored.occupied_roots(), facts.occupied_roots());
        });
    }

    #[test]
    fn interface_kind_comes_from_the_same_pinned_definitions() {
        with_files(|fx, app| {
            // Each fixture has a module, one public type, one internal type
            // and a nested public type. Preserve visibility while changing kind.
            let first_type = 0x248 + 0x60 + 52 + 10 + 6;
            let mut framework = image("Fx", "Generic`1", 1);
            let mut application = image("App", "Entry", 2);
            for row in [1, 2, 3] {
                framework[first_type + 14 * row] |= 0xa0; // Interface | Abstract
            }
            application[first_type + 14] |= 0xa0;
            let select = |fx_bytes: &[u8], app_bytes: &[u8]| {
                fs::write(fx.path, fx_bytes).unwrap();
                fs::write(app.path, app_bytes).unwrap();
                let fx = Assembly {
                    sha256: &digest(fx_bytes),
                    ..fx
                };
                let app = Assembly {
                    sha256: &digest(app_bytes),
                    ..app
                };
                PinnedReferences {
                    framework: pin("framework", &[fx]),
                    application: pin("application", &[app]),
                }
                .facts()
            };
            let plain = PinnedReferences {
                framework: pin("framework", std::slice::from_ref(&fx)),
                application: pin("application", std::slice::from_ref(&app)),
            };
            let original = plain.facts().unwrap();
            assert!(original.public_interfaces().is_empty());
            assert!(original.extension_facts().is_err());
            let check = |facts: &ReferenceFacts| {
                assert_eq!(facts.public_types(), original.public_types());
                assert_eq!(facts.occupied_roots(), original.occupied_roots());
            };
            let both = select(&framework, &application).unwrap();
            check(&both);
            assert_eq!(
                both.public_interfaces(),
                &BTreeSet::from(["Example.Generic`1".into(), "Entry".into()])
            );
            assert!(plain.facts().is_err());
            let one = select(&framework, &image("App", "Entry", 2)).unwrap();
            check(&one);
            assert_eq!(
                one.public_interfaces(),
                &BTreeSet::from(["Example.Generic`1".into()])
            );
            let mut clash = image("App", "Generic`1", 1);
            clash[0x248 + 0x2c0] = 2; // retain the application's MVID
            assert!(
                select(&framework, &clash)
                    .unwrap_err()
                    .contains("Conflicting definition")
            );
            let mut invalid = application.clone();
            invalid[first_type + 14] = 0xa2; // NestedPublic without a NestedClass row
            assert!(
                select(&framework, &invalid)
                    .unwrap_err()
                    .contains("Invalid TypeDef")
            );
            let restored = select(&framework, &application).unwrap();
            check(&restored);
            assert_eq!(restored.public_interfaces(), both.public_interfaces());
        });
    }

    #[test]
    fn internal_namespaces_and_forwarders_occupy_only_their_outer_roots() {
        with_files(|fx, app| {
            // The first nested row points ahead to row 3. Row 2 refers to row 1.
            let exports = [
                ("Child", "", 14),
                ("GrandChild", "", 6),
                ("Api`1", "Only.Exported", 5),
                ("Global`2", "", 5),
                ("Sibling", "", 14),
            ];
            let bytes = fixture("App", "global", 2, "Hidden.Space", &exports, Some(1));
            fs::write(app.path, &bytes).unwrap();
            let item = Assembly {
                sha256: &digest(&bytes),
                ..app
            };
            let facts = reference_facts(&[fx], &[item]).unwrap();
            assert_eq!(facts.public_types(), references(&[fx], &[item]).unwrap());
            assert_eq!(facts.public_types(), ["Example.Generic`1", "global"]);
            assert!(facts.public_interfaces().is_empty());
            assert_eq!(
                facts.occupied_roots(),
                &[
                    "Example",
                    "Forwarded",
                    "Global",
                    "Hidden",
                    "Internal",
                    "Only",
                    "global"
                ]
                .map(String::from)
                .into_iter()
                .collect::<BTreeSet<_>>()
            );
        });
    }

    #[test]
    fn incomplete_evidence_never_becomes_an_absence_or_alters_the_public_api() {
        with_files(|fx, app| {
            let check = |bytes: &[u8]| {
                fs::write(app.path, bytes).unwrap();
                let item = Assembly {
                    sha256: &digest(bytes),
                    ..app
                };
                assert_eq!(
                    references(&[fx], &[item]).unwrap(),
                    ["Entry", "Example.Generic`1"]
                );
                reference_facts(&[fx], &[item]).unwrap_err()
            };
            for exports in [
                &[("Self", "", 6)][..],
                &[("A", "", 10), ("B", "", 6)],
                &[("Child", "", 10)],
                &[("Null", "", 1)],
                &[("Missing", "", 9)],
                &[("File", "", 4)],
                &[("BadTag", "", 7)],
                &[("Parent", "", 5), ("Child", "NotGlobal", 6)],
                &[("", "", 5)],
                &[("Broken`", "", 5)],
                &[("Broken`0", "", 5)],
                &[("Broken`x", "", 5)],
                &[("Broken`1", ".Scope", 5)],
            ] {
                check(&fixture("App", "Entry", 2, "", exports, None));
            }
            check(&fixture("App", "Entry", 2, "Bad..Space", &[], None));
            assert!(check(&fixture("App", "Entry", 2, "", &[], Some(0))).contains("multi-module"));
            let source = image("App", "Entry", 2);
            let first_type = 0x248 + 0x60 + 52 + 10 + 6;
            let export = first_type + 4 * 14 + 22 + 20;
            for (offset, value) in [
                (first_type - 16, 1),           // module generation
                (first_type - 10, 1),           // edit-and-continue ID
                (first_type + 2 * 14 + 7, 255), // invalid internal namespace index
                (export + 2, 0),                // missing forwarder flag
                (export + 4, 1),                // incoherent TypeDef hint
                (export + 9, 255),              // invalid exported name index
                (export + 11, 255),             // invalid exported namespace index
            ] {
                let mut bytes = source.clone();
                bytes[offset] = value;
                check(&bytes);
            }
            fs::write(app.path, source).unwrap();
            assert!(
                reference_facts(&[fx], &[app])
                    .unwrap()
                    .occupied_roots()
                    .contains("Entry")
            );
        });
    }
}
