//! Scoped platform metadata for the executable inventory. This projection
//! cannot establish the absence of internal types, namespaces or forwarders.
use crate::policy::{self, ReferenceStep};
use architecture_policy::dependencies::assembly_metadata;
use cildec::{
    Guid, Metadata, TableId,
    tables::{NestedClassRow, TypeDefRow},
};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet, btree_map::Entry},
    path::{Component, Path},
};

/// One selected file with expectations from the caller's authenticated inventory.
/// Use an absolute path without parent components, named for the assembly
/// (for example, `System.Runtime.dll`).
/// The full display identity includes version, culture and public key token.
/// Supply a hyphenated MVID and a SHA-256 digest, both in lowercase hexadecimal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Assembly<'a> {
    pub path: &'a Path,
    pub identity: &'a str,
    pub mvid: &'a str,
    pub sha256: &'a str,
}

/// Return sorted, case-sensitive public top-level TypeDef names with CLR arity.
/// The caller authenticates both complete selections and their resolved paths.
/// Only a repeated path with identical expectations in one scope shares a read.
/// Multiple owners of one type cannot be represented by this binding interface.
pub fn references(
    framework: &[Assembly<'_>],
    application: &[Assembly<'_>],
) -> Result<Vec<String>, String> {
    if framework.is_empty() || application.is_empty() {
        return Err("Expected framework and application references.".into());
    }
    let mut paths = HashMap::new();
    let mut assemblies = HashSet::new();
    let mut modules = HashSet::new();
    let mut types = BTreeMap::new();
    for (scope, files) in [("framework", framework), ("application", application)] {
        for &item in files {
            // Check the raw suffix before the checkout reader normalizes
            // a trailing '/.' or cancels '..' across a symlink.
            if !item.path.is_absolute()
                || !item.path.as_os_str().as_encoded_bytes().ends_with(b".dll")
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
                .and_then(|s| s.strip_suffix(".dll"))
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
                ReferenceStep::Reuse => continue,
                ReferenceStep::Conflict => {
                    return Err(format!(
                        "Conflicting reference at '{}'.",
                        item.path.display()
                    ));
                }
                ReferenceStep::Read => {}
            }
            let bytes = architecture_checkout::read_input(item.path).map_err(|e| e.to_string())?;
            authenticated(item, owner, &bytes)
                .and_then(|metadata| add_public_types(&metadata, owner, &mut types))
                .map_err(|e| format!("{}: {e}", item.path.display()))?;
        }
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
) -> Result<Metadata<'a>, String> {
    if !policy::same_bytes(digest(bytes).as_bytes(), item.sha256.as_bytes()) {
        return Err("Assembly SHA-256 mismatch.".into());
    }
    let metadata = assembly_metadata(bytes, owner)?;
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

fn add_public_types<'a>(
    metadata: &Metadata<'_>,
    owner: &'a str,
    types: &mut BTreeMap<String, &'a str>,
) -> Result<(), String> {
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
    }
    if count == 0 {
        return Err("Missing module TypeDef.".into());
    }
    for (id, row) in tables.iter::<TypeDefRow>() {
        let row = row.map_err(invalid)?;
        let name = strings.str(row.type_name).map_err(invalid)?;
        let public = policy::public_definition(row.flags, nested.contains(&id), name.as_bytes())
            .ok_or_else(|| format!("Invalid TypeDef row {id}."))?;
        if id == 1 && (name != "<Module>" || public) {
            return Err("Invalid module TypeDef.".into());
        }
        if public {
            let ns = strings.str(row.type_namespace).map_err(invalid)?;
            let full = if ns.is_empty() {
                name.to_owned()
            } else {
                format!("{ns}.{name}")
            };
            match types.entry(full) {
                Entry::Vacant(entry) => {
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    // Inert one-section PE32. The CLI metadata contains a TypeRef and
    // a forwarder as well as internal, nested and public TypeDefs.
    fn image(owner: &str, public: &str, tag: u8) -> Vec<u8> {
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
        word(tables + 12, 1 | 1 << 3 | 1 << 7 | 1 << 9); // Assembly, AssemblyRef, ExportedType, NestedClass
        for (i, count) in [1, 1, 4, 1, 1, 1, 1].into_iter().enumerate() {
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
        let mut cursor = tables + 52;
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
        row(&[0, 0, add("Internal"), 0, 0, 1, 1]);
        row(&[2, 0, add("Nested"), 0, 0, 1, 1]);
        row(&[0, 0, 1, 0, 0, 0, 0, 0, 0, add(owner), 0]); // Assembly
        row(&[1, 0, 0, 0, 0, 0, 0, add("Dependency"), 0, 0]); // AssemblyRef
        row(&[0, 0x20, 0, 0, add("Forwarded"), 0, 5]); // ExportedType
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
}
