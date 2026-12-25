use super::{CATALOGS, Material, READERS, Result, sha256_hex};
use flate2::{Compression, GzBuilder, read::GzDecoder};
use indexmap::IndexMap;
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use trureturing_ci_detect::policy::package as decision;

const SCRIBE_ARCHIVE: &str = "e1c98ab19cf63e35da0a99e434752b675e95641245418bb788a2560538de9da1";
const COMMAND: &str = "trureturing-admission";
const EXECUTABLES: [&[u8]; 4] = [
    COMMAND.as_bytes(),
    b"managed/tools-release-members",
    b"managed/trureturing-lean-deposit",
    b"managed/trureturing-ci-check",
];
const LEGACY: [&[u8]; 3] = [
    b"managed/StrataLint.dll",
    b"managed/StrataLint.deps.json",
    b"managed/StrataLint.runtimeconfig.json",
];

fn required(runtime: &str) -> Result<[&'static str; 13]> {
    let locator = match runtime {
        "osx-arm64" => "libnethost.dylib",
        "linux-arm64" | "linux-x64" => "libnethost.so",
        _ => return Err(format!("unsupported publish runtime: {runtime}").into()),
    };
    Ok([
        locator,
        "nethost-notices/LICENSE.txt",
        "nethost-notices/ThirdPartyNotices.txt",
        "tools-release-members",
        "trureturing-lean-deposit",
        "trureturing-engineering",
        "trureturing-ci-check",
        "StrataLint.Scribe.deps.json",
        "StrataLint.Scribe.runtimeconfig.json",
        "Microsoft.CodeAnalysis.dll",
        "StrataLint.Engine.dll",
        "StrataLint.Scribe.dll",
        "Microsoft.CodeAnalysis.CSharp.dll",
    ])
}

fn publish(
    output: &Path,
    mode: u32,
    write: impl FnOnce(&mut fs::File) -> Result<()>,
) -> Result<()> {
    match output.symlink_metadata() {
        Ok(meta) if !meta.is_file() => return Err("expected a regular output file".into()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let mut temp =
        tempfile::NamedTempFile::new_in(output.parent().ok_or("missing output directory")?)?;
    write(temp.as_file_mut())?;
    temp.as_file()
        .set_permissions(fs::Permissions::from_mode(mode))?;
    temp.persist(output)?;
    Ok(())
}

pub(super) fn scribe_member(platform: &str, archive: &Path, output: &Path) -> Result<()> {
    if !matches!(platform, "linux-x86_64" | "linux-aarch64" | "macos-aarch64") {
        return Err(format!("unsupported Scribe platform: {platform}").into());
    }
    let path = format!("trureturing-scribe/libexec/tools-release-members-{platform}");
    let data = fs::read(archive)?;
    let program = select_program(&data, SCRIBE_ARCHIVE, path.as_bytes())?;
    publish(output, 0o755, |file| Ok(file.write_all(&program)?))
}

fn select_program(data: &[u8], expected: &str, name: &[u8]) -> Result<Vec<u8>> {
    if !decision::digest_matches(sha256_hex(data).as_bytes(), expected.as_bytes()) {
        return Err("Scribe archive SHA-256 mismatch".into());
    }
    let mut selected = None;
    for entry in tar::Archive::new(GzDecoder::new(data)).entries()? {
        let mut entry = entry?;
        if entry.path_bytes().as_ref() != name {
            continue;
        }
        let header = entry.header();
        if !decision::selected_program(
            header.entry_type().is_file(),
            header.mode()?,
            selected.is_some(),
        ) {
            return Err("invalid or duplicate Scribe member inventory".into());
        }
        let mut body = Vec::new();
        entry.read_to_end(&mut body)?;
        selected = Some(body);
    }
    selected.ok_or_else(|| "missing Scribe member inventory".into())
}

pub(super) fn history(rows: usize, expected: &[u8], path: &Path, split: bool) -> Result<()> {
    let data = fs::read(path)?;
    let count = decision::row_count(&data, split);
    let actual = sha256_hex(&data);
    if !decision::history_matches(count, rows, actual.as_bytes(), expected) {
        return Err(format!(
            "unexpected membership for {}: {count} rows, SHA-256 {actual}",
            path.display()
        )
        .into());
    }
    Ok(())
}

enum Input {
    File(PathBuf),
    Verified(Vec<u8>),
}

type Files = IndexMap<String, Input>;

fn collect(root: &Path, relative: &Path, paths: &mut Vec<PathBuf>) -> Result<()> {
    for child in root.join(relative).read_dir()? {
        let child = child?;
        let path = relative.join(child.file_name());
        if child.file_type()?.is_dir() {
            collect(root, &path, paths)?;
        } else if child.path().is_file() {
            paths.push(path);
        }
    }
    Ok(())
}

fn inventory(command: &Path, managed: &Path, runtime: &str) -> Result<Files> {
    let required = required(runtime)?;
    let mut files = Files::new();
    files.insert(COMMAND.into(), Input::File(command.into()));
    let mut paths = Vec::new();
    collect(managed, Path::new(""), &mut paths)?;
    paths.sort();
    for path in paths {
        let name = path.to_str().ok_or("invalid published file name")?;
        let mut parts = name.split('/');
        let first = parts.next().ok_or("empty publish path")?;
        match decision::select_member(
            first.as_bytes(),
            parts.next().map(str::as_bytes),
            runtime.as_bytes(),
        ) {
            decision::Selection::Reject => {
                return Err("expected a directory at managed/runtimes".into());
            }
            decision::Selection::Skip => continue,
            decision::Selection::Include => {
                files.insert(format!("managed/{name}"), Input::File(managed.join(path)));
            }
        }
    }
    let names: Vec<_> = files.keys().map(|key| key.as_bytes()).collect();
    let absent = LEGACY.map(|name| !decision::contains(&names, name));
    // The pinned Scribe deps file declares these two native libraries for each RID.
    let suffix = if runtime == "osx-arm64" {
        "dylib"
    } else {
        "so"
    };
    let native = ["libQuestPdfSkia", "libqpdf"]
        .map(|lib| format!("runtimes/{runtime}/native/{lib}.{suffix}"));
    let required: Vec<_> = required
        .into_iter()
        .chain(native.iter().map(String::as_str))
        .collect();
    let present: Vec<_> = required
        .iter()
        .map(|name| decision::contains(&names, format!("managed/{name}").as_bytes()))
        .collect();
    match decision::inventory(&absent, &present) {
        decision::Inventory::Legacy => Err("unexpected legacy admission CLI".into()),
        decision::Inventory::Missing(i) => {
            Err(format!("missing published admission dependency: {}", required[i]).into())
        }
        decision::Inventory::Ready => Ok(files),
    }
}

fn verified(path: &Path, expected: &str) -> Result<Vec<u8>> {
    let data = fs::read(path)?;
    if !decision::digest_matches(sha256_hex(&data).as_bytes(), expected.as_bytes()) {
        return Err(format!("wrong registered rule build material: {}", path.display()).into());
    }
    Ok(data)
}

fn add_material(files: &mut Files, original: &Path, material: Material) -> Result<()> {
    let Material { member, sha256 } = material;
    let bytes = verified(original, &sha256)?;
    let published = if member.starts_with("managed/Scripting/") {
        let Some(Input::File(path)) = files.get(&member) else {
            return Err(format!("missing published admission dependency: {member}").into());
        };
        verified(path, &sha256)?
    } else {
        bytes
    };
    // Keep the catalog bytes that passed authentication, including both
    // independent observations when the managed output already has this key.
    files.insert(member, Input::Verified(published));
    Ok(())
}

fn write_archive(output: &mut fs::File, files: Files) -> Result<()> {
    let gzip = GzBuilder::new().mtime(0).write(output, Compression::best());
    let mut archive = tar::Builder::new(gzip);
    for (name, input) in files {
        let mut header = tar::Header::new_ustar();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        header.set_mode(decision::member_mode(&EXECUTABLES, name.as_bytes()));
        if name.len() > 100 || !name.is_ascii() {
            archive.append_pax_extensions([("path", name.as_bytes())])?;
            header.set_path("PaxMember")?;
        } else {
            header.set_path(&name)?;
        }
        match input {
            Input::File(path) => {
                let file = fs::File::open(path)?;
                let size = file.metadata()?.len();
                header.set_size(size);
                header.set_cksum();
                let mut reader = file.take(size);
                archive.append(&header, &mut reader)?;
                if reader.limit() != 0 || reader.into_inner().read(&mut [0u8])? != 0 {
                    return Err(format!("size changed while packaging {name}").into());
                }
            }
            Input::Verified(data) => {
                header.set_size(data.len() as u64);
                header.set_cksum();
                archive.append(&header, data.as_slice())?;
            }
        }
    }
    archive.into_inner()?.finish()?;
    Ok(())
}

pub(super) fn build(
    command: &Path,
    managed: &Path,
    source: &Path,
    readers: &Path,
    runtime: &str,
    output: &Path,
) -> Result<()> {
    let mut files = inventory(command, managed, runtime)?;
    for (logical, _) in READERS {
        files.insert(
            format!("sources/{logical}"),
            Input::File(readers.join(logical)),
        );
    }
    for data in CATALOGS {
        for (logical, material) in serde_json::from_str::<IndexMap<String, Material>>(data)? {
            add_material(&mut files, &source.join(logical), material)?;
        }
    }
    publish(output, 0o644, |file| write_archive(file, files))
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
