use crate::{input, policy};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const PROFILE: &str = "Meta/worktree-allocator/restore";
const TOOL: &str = "http:trureturing-restore-archive";
const ARCHIVE: &str = "stratalint-restore-inputs.tar.gz";
fn output(program: &str, cwd: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let result = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .stderr(Stdio::inherit())
        .output()?;
    if !result.status.success() {
        return Err(format!("{program} exited with {}", result.status).into());
    }
    Ok(result.stdout)
}
fn git_file(source: &Path, base: &str, name: &str) -> Result<Vec<u8>> {
    output("git", source, &["show", &format!("{base}:{name}")])
}
fn digest(buf: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(buf))
}
fn check(source: &Path, base: &str, reference: &str) -> Result<Option<Value>> {
    let declared = Command::new("git")
        .args(["cat-file", "-e", &format!("{base}:{PROFILE}/mise.toml")])
        .current_dir(source)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?
        .success();
    if !declared {
        return Ok(None);
    }
    let ignore = String::from_utf8(git_file(source, base, ".gitignore")?)?;
    let ignores = [".caller-review-prompt.md", ".echo-review.md", ".sshx-*"]
        .iter()
        .all(|needle| ignore.lines().any(|line| line == *needle));
    let manifest: Value = serde_json::from_slice(&git_file(source, base, "lake-manifest.json")?)?;
    let packages = manifest["packages"]
        .as_array()
        .ok_or("invalid Lake manifest packages")?;
    let pins: Vec<_> = packages.iter().filter(|p| p["name"] == "mathlib").collect();
    let revision = pins.first().and_then(|p| p["rev"].as_str()).unwrap_or("");
    if policy::admission(
        declared,
        ignores,
        pins.len() == 1,
        policy::oid(revision.as_bytes()),
    ) != 0
    {
        return Ok(None);
    }
    let count = Command::new("git")
        .args([
            "rev-list",
            "--count",
            "--end-of-options",
            &format!("HEAD..{reference}"),
        ])
        .current_dir(source)
        .output()?;
    let behind = if count.status.success() {
        Some(std::str::from_utf8(&count.stdout)?.trim().parse::<u64>()?)
    } else {
        None
    };
    let lake = source.join(".lake");
    let cache = if lake.is_dir() {
        let stamp = fs::read(lake.join(".stratalint-lean-cache-stamp.json"))
            .ok()
            .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
            .unwrap_or(Value::Null);
        let os = if cfg!(target_os = "macos") {
            "darwin"
        } else {
            std::env::consts::OS
        };
        let arch = match std::env::consts::ARCH {
            "aarch64" => "arm64",
            "x86_64" => "x64",
            other => other,
        };
        if stamp["schema"] == "stratalint-lean-cache-v2"
            && stamp["mathlib_revision"] == revision
            && stamp["os"] == os
            && stamp["arch"] == arch
        {
            "match"
        } else {
            "mismatch"
        }
    } else {
        "absent"
    };
    let mut warnings = Vec::new();
    if let Some(n) = behind.filter(|n| *n > 0) {
        warnings.push(format!(
            "is {n} commit{} behind {reference}",
            if n == 1 { "" } else { "s" }
        ))
    }
    match cache {
        "absent" => warnings.push("has no Lean build cache".into()),
        "mismatch" => warnings.push("has a Lean build cache built for different pins".into()),
        _ => (),
    }
    let warning = if warnings.is_empty() {
        String::new()
    } else {
        let source = source.display();
        format!("WARNING donor {source} {}.\n        Only the cache is affected; this worktree still branches from {reference}.\n        It will provision its own cache, which works and just costs more.\n        To warm the donor:  cd {source} && git pull --ff-only && make lean\n",warnings.join(" and "))
    };
    Ok(Some(
        json!({"pin_sha256":digest(revision.as_bytes()),"donor_behind_base":behind,"donor_cache_pin":cache,"warning":warning}),
    ))
}
fn archive_data(source: &Path, target: &Path, base: &str) -> Result<Vec<u8>> {
    let profile = target.join(PROFILE);
    let pin = profile.join("mise.toml");
    if pin.canonicalize()? != pin {
        return Err("restore profile has a symbolic link".into());
    }
    let pinned = git_file(source, base, &format!("{PROFILE}/mise.toml"))?;
    if fs::read(&pin)? != pinned {
        return Err("restore profile differs from selected commit".into());
    }
    let doc = std::str::from_utf8(&pinned)?.parse::<toml::Table>()?;
    let sha = doc
        .get("tools")
        .and_then(|v| v.get(TOOL))
        .and_then(|v| v.get("checksum"))
        .and_then(|v| v.as_str())
        .ok_or("missing restore archive digest")?;
    let folder = profile.to_str().ok_or("non UTF-8 archive profile path")?;
    output("mise", source, &["-C", folder, "install", TOOL])?;
    let location = PathBuf::from(
        String::from_utf8(output("mise", source, &["-C", folder, "where", TOOL])?)?.trim_end(),
    );
    let file = location.join(ARCHIVE);
    if !location.is_absolute()
        || fs::symlink_metadata(&location)?.is_symlink()
        || !fs::symlink_metadata(&file)?.is_file()
    {
        return Err("invalid installed restore archive".into());
    }
    let data = fs::read(file)?;
    if digest(&data) != sha {
        return Err("installed archive differs from committed pin".into());
    }
    Ok(data)
}
fn prepare(source: &Path, target: &Path, base: &str) -> Result<Value> {
    let solution = input::Solution::project(target, &archive_data(source, target, base)?)?;
    for asset in &solution.assets {
        input::check_outputs(asset.parent().unwrap())?
    }
    let status = Command::new("dotnet")
        .args([
            "restore",
            "tools/StrataLint.sln",
            "--locked-mode",
            "--disable-build-servers",
        ])
        .current_dir(target)
        .stdout(Stdio::from(std::fs::File::from(
            std::os::fd::AsFd::as_fd(&io::stderr()).try_clone_to_owned()?,
        )))
        .status()?;
    if !status.success() {
        solution.recover(target)?;
        return Err(format!("locked restore failed ({status})").into());
    }
    if !solution.assets.iter().all(|a| a.is_file()) {
        return Err("locked restore did not produce all project assets".into());
    }
    Ok(json!({"dotnet_restore":"restored"}))
}
fn present() -> Result<()> {
    for line in io::stdin().lock().lines() {
        let mut row: Value = serde_json::from_str(&line?)?;
        if row["event"] == "worktree_init" {
            let donor =
                policy::present_donor(row["status"].as_str().unwrap_or_default().as_bytes());
            let fields = row.as_object_mut().ok_or("invalid allocation receipt")?;
            let validation = fields.remove("validation");
            let preparation = fields.remove("preparation").ok_or("missing preparation")?;
            if donor {
                let mut facts = validation.ok_or("missing validation")?;
                let info = facts.as_object_mut().ok_or("invalid validation")?;
                let warning = info.remove("warning").ok_or("missing warning")?;
                eprint!("{}", warning.as_str().ok_or("invalid warning")?);
                fields.append(info);
                fields.extend(
                    preparation
                        .as_object()
                        .ok_or("invalid preparation")?
                        .clone(),
                );
                fields.insert("halfbuilt_recovered".into(), json!(false));
            } else {
                let restored = preparation
                    .get("dotnet_restore")
                    .and_then(Value::as_str)
                    .ok_or("missing claimed restore result")?;
                fields.insert("dotnet_restore".into(), json!(restored));
            }
        }
        println!("{}", serde_json::to_string(&row)?);
    }
    Ok(())
}
pub fn run() -> Result<u8> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.as_slice(){
        [mode] if mode=="present"=>{present()?;Ok(0)},
        [phase,s,t,base,reference] if phase=="check"||phase=="prepare"=>{
            let (source,target)=(Path::new(s),Path::new(t));
            let result=if phase=="check"{check(source,base,reference)?}else{Some(prepare(source,target,base)?)};
            if let Some(result)=result{println!("{result}");Ok(0)}else{Ok(78)}
        }
        _=>Err("usage: trureturing-contributor-restore {check|prepare} SOURCE TARGET BASE REF, or present".into())
    }
}
