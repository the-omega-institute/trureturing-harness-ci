use std::{
    ffi::{OsStr, OsString},
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Component, Path, PathBuf},
    process::{Command, ExitCode},
};
use trureturing_ci_detect::policy::formalization_fits;

fn validate_bucket(path: &Path) -> io::Result<()> {
    let mut prefix = PathBuf::new();
    for part in path.components() {
        if let Component::Normal(name) = part {
            prefix.push(name);
        } else {
            return Err(io::Error::other(
                "expected a repository-relative D5 directory",
            ));
        }
        match fs::symlink_metadata(&prefix) {
            Ok(entry) if entry.is_dir() => (),
            Ok(_) => {
                return Err(io::Error::other(format!(
                    "expected a directory at {}",
                    prefix.display()
                )));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Count the two direct directories in the current Git working tree before adding a module.
fn run(arguments: &[OsString]) -> trureturing_ci_detect::Result<u8> {
    let [directory] = arguments else {
        return Err("usage: trureturing-admission formalization-capacity D5/DIRECTORY".into());
    };
    let bucket = Path::new(directory);
    if !bucket.starts_with("D5") || !Path::new(".git").exists() || !Path::new("D5").is_dir() {
        return Err("use a D5 directory from the repository root".into());
    }
    let mirror = Path::new("Blueprint").join(bucket);
    validate_bucket(bucket)?;
    validate_bucket(&mirror)?;
    let policy = std::env::current_exe()?.with_file_name("directory-admission-limit");
    let limit_text = fs::read_to_string(policy)?;
    let limit: usize = limit_text.trim_end().parse()?;
    if limit == 0 {
        return Err("empty directory admission limit".into());
    }

    let listed = Command::new("git")
        .args([
            "--literal-pathspecs",
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "--deduplicate",
            "-z",
            "--",
        ])
        .arg(bucket)
        .arg(&mirror)
        .output()?;
    if !listed.status.success() {
        return Err(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&listed.stderr).trim_end()
        )
        .into());
    }
    let mut lean_count = 0;
    let mut blueprint_count = 0;
    for entry in listed
        .stdout
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
    {
        let path = Path::new(OsStr::from_bytes(entry));
        let count = match path.parent() {
            Some(parent) if parent == bucket => &mut lean_count,
            Some(parent) if parent == mirror && !entry.ends_with(b".md") => &mut blueprint_count,
            _ => continue,
        };
        match fs::symlink_metadata(path) {
            Ok(metadata) if metadata.is_file() => *count += 1,
            Ok(_) => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
    }
    println!(
        "limit {limit}\n{} {lean_count}\n{} {blueprint_count}",
        bucket.display(),
        mirror.display()
    );
    Ok(if formalization_fits(lean_count, blueprint_count, limit) {
        0
    } else {
        1
    })
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let directory = match args.split_first() {
        Some((cmd, rest)) if cmd == "formalization-capacity" => rest,
        _ => &[],
    };
    match run(directory) {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("CAPACITY_INVALID {error}");
            ExitCode::from(2)
        }
    }
}
