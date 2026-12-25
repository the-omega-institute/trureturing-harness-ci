//! Rebuild the locked contributor inputs from one authenticated solution snapshot.
mod archive;
mod policy;

use policy::Selection;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Seek, Write},
    path::Path,
    process::{Command, Output},
};

const PACK_SHA256: &str = "cfb1ffdf614cdae4876e6ba2e081cc218f03054ad514e149853b9ec102373cef";
const COMMIT: &str = "9f4354443e8c3688fbbcc0266b1744ca8f4c9030";
const ASSET: &str = "stratalint-restore-inputs.tar.gz";
const SOLUTION: &str = "tools/StrataLint.sln";
const LICENSE: &str = "tools/LICENSE";
const SOLUTION_FOLDER: &str = "2150E333-8FDC-42A3-9474-1A3956D46DE8";
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy, Debug)]
struct Blob<'a> {
    mode: u32,
    oid: &'a str,
}

type Tree<'a> = BTreeMap<&'a str, Blob<'a>>;
type Members<'a> = BTreeMap<String, Blob<'a>>;

fn parse_tree(listing: &str) -> Result<Tree<'_>> {
    let mut tree = Tree::new();
    for entry in listing
        .strip_suffix('\0')
        .ok_or("incomplete Git tree")?
        .split('\0')
    {
        let (meta, path) = entry.split_once('\t').ok_or("invalid tree entry")?;
        let (mode, rest) = meta.split_once(' ').ok_or("missing Git mode")?;
        let (kind, oid) = rest.split_once(' ').ok_or("missing object ID")?;
        if oid.len() != 40 || !oid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("invalid tree metadata for {path}").into());
        }
        let mode = policy::mode(kind, mode, path)
            .ok_or_else(|| format!("unsupported or reserved tree entry: {path}"))?;
        let name = if path == "LICENSE" { LICENSE } else { path };
        if tree.insert(name, Blob { mode, oid }).is_some() {
            return Err(format!("duplicate Git path: {path}").into());
        }
    }
    Ok(tree)
}

fn select<'a>(tree: &Tree<'a>, solution: &str) -> Result<(usize, Members<'a>)> {
    let mut selected = Members::new();
    for path in [LICENSE, SOLUTION] {
        selected.insert(
            path.into(),
            *tree.get(path).ok_or_else(|| format!("missing {path}"))?,
        );
    }
    let row = Regex::new(
        r#"^Project\("\{([0-9A-Fa-f-]+)\}"\) = "[^"]+", "([^"]+)", "\{[0-9A-Fa-f-]+\}"$"#,
    )?;
    let mut projects = 0;
    for line in solution
        .trim_start_matches('\u{feff}')
        .split(['\r', '\n'])
        .filter(|l| l.starts_with("Project("))
    {
        let fields = row
            .captures(line)
            .ok_or_else(|| format!("invalid solution project: {line}"))?;
        let relative = fields[2].replace('\\', "/");
        let supported = relative.split('/').all(|c| policy::component(c.as_bytes()))
            && Path::new(&relative)
                .extension()
                .is_some_and(|ext| ext == "csproj");
        let path = format!("tools/{relative}");
        let (parent, _) = path.rsplit_once('/').ok_or("missing project parent")?;
        let lock = format!("{parent}/packages.lock.json");
        let (project, packages) = match policy::project(
            fields[1].eq_ignore_ascii_case(SOLUTION_FOLDER),
            supported,
            selected.contains_key(&path),
            tree.get(path.as_str()),
            tree.get(lock.as_str()),
        ) {
            Selection::Folder => continue,
            Selection::Unsupported => {
                return Err(format!("unsupported restore project: {relative}").into());
            }
            Selection::Duplicate => {
                return Err(format!("duplicate restore project: {relative}").into());
            }
            Selection::Missing => {
                return Err(format!("missing project or lock: {path}, {lock}").into());
            }
            Selection::Pair(p, l) => (p, l),
        };
        projects += 1;
        selected.insert(lock, *packages);
        for dir in Path::new(parent)
            .ancestors()
            .take_while(|p| !p.as_os_str().is_empty())
        {
            for name in [
                "Directory.Build.props",
                "Directory.Build.targets",
                "Directory.Packages.props",
            ] {
                let item = format!("{}/{name}", dir.display());
                if let Some(blob) = tree.get(item.as_str()) {
                    selected.insert(item, *blob);
                }
            }
        }
        selected.insert(path, *project);
    }
    if projects == 0 {
        return Err("empty restore solution".into());
    }
    Ok((projects, selected))
}

fn blob<'a>(batch: &mut &'a [u8], expected: &str) -> Result<&'a [u8]> {
    let end = batch
        .iter()
        .position(|&b| b == b'\n')
        .ok_or("missing Git blob header")?;
    let (header, data) = batch.split_at(end);
    let (oid, size) = std::str::from_utf8(header)?
        .split_once(" blob ")
        .ok_or("expected a Git blob")?;
    if !policy::equal(oid.as_bytes(), expected.as_bytes()) {
        return Err(format!("wrong Git object for {expected}").into());
    }
    let (bytes, rest) = data[1..]
        .split_at_checked(size.parse()?)
        .ok_or("incomplete Git blob")?;
    *batch = rest
        .strip_prefix(b"\n")
        .ok_or("missing Git blob terminator")?;
    Ok(bytes)
}

fn digest(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(hex, "{byte:02x}").expect("String writes are infallible");
    }
    hex
}

fn execute(command: &mut Command, bytes: &[u8]) -> io::Result<Output> {
    if bytes.is_empty() {
        return command.output();
    }
    let mut input = tempfile::tempfile()?;
    input.write_all(bytes)?;
    input.rewind()?;
    command.stdin(input).output()
}

fn package(
    pack: &Path,
    output: &Path,
    pin: &str,
    mut run: impl FnMut(&mut Command, &[u8]) -> io::Result<Output>,
) -> Result<String> {
    if !fs::symlink_metadata(pack)?.is_file() {
        return Err("expected a regular solution pack".into());
    }
    let bytes = fs::read(pack)?;
    if !policy::equal(digest(&bytes).as_bytes(), pin.as_bytes()) {
        return Err("solution pack SHA-256 mismatch".into());
    }
    let root = tempfile::tempdir()?;
    let mut git = |args: &[&str], stdin: &[u8]| -> Result<Vec<u8>> {
        let mut command = Command::new("git");
        command
            .current_dir(root.path())
            .env_clear()
            .env("PATH", env::var_os("PATH").ok_or("missing PATH")?)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_NO_LAZY_FETCH", "1")
            .args(["--no-replace-objects", "--git-dir=."])
            .args(args);
        let result = run(&mut command, stdin)?;
        if !result.status.success() || !result.stderr.is_empty() {
            return Err(format!(
                "git {} ({}): {}",
                args[0],
                result.status,
                String::from_utf8_lossy(&result.stderr)
            )
            .into());
        }
        Ok(result.stdout)
    };
    git(
        &[
            "init",
            "--quiet",
            "--bare",
            "--template=",
            "--object-format=sha1",
        ],
        &[],
    )?;
    git(&["index-pack", "--stdin"], &bytes)?;
    drop(bytes);
    let listing = git(&["ls-tree", "-rz", COMMIT, "--", "LICENSE", "tools"], &[])?;
    let tree = parse_tree(std::str::from_utf8(&listing)?)?;
    let sln = tree.get(SOLUTION).ok_or("missing solution")?;
    let solution = git(&["cat-file", "blob", sln.oid], &[])?;
    let (count, members) = select(&tree, std::str::from_utf8(&solution)?)?;
    if !policy::complete(count, members.len()) {
        return Err(format!(
            "unexpected restore set: {count} projects, {} members",
            members.len()
        )
        .into());
    }
    let mut ids = Vec::new();
    for member in members.values() {
        writeln!(ids, "{}", member.oid)?;
    }
    let data = git(&["cat-file", "--batch"], &ids)?;
    let archive = archive::encode(&members, &data)?;
    fs::create_dir_all(output)?;
    let mut file = tempfile::NamedTempFile::new_in(output)?;
    file.write_all(&archive)?;
    file.flush()?;
    file.persist(output.join(ASSET))?;
    Ok(digest(&archive))
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [pack, output] = args.as_slice() else {
        return Err("usage: package-restore-inputs tools-226.pack OUTPUT_DIR".into());
    };
    let sha = package(Path::new(pack), Path::new(output), PACK_SHA256, execute)?;
    println!("{sha}  {ASSET}");
    Ok(())
}

#[cfg(test)]
#[path = "../tests/package.rs"]
mod tests;
