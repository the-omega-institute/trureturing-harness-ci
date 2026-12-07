use super::{CONSUMER, Event, Result, api, consumer_blob, consumer_commit, oid};
use crate::policy;
use serde::Deserialize;
use serde_json::Value;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, str};

const CHECKER: &str = "trureturing-ci-check";
const TOOL: &str = "http:trureturing-ci-check";
const PROFILE: &str = "Meta/tools-retirement/mise.toml";

fn protected_sha<'a>(name: &str, payload: &'a Value) -> Result<&'a str> {
    let selector = match Event::parse(name).ok_or("expected a pull_request or push event")? {
        Event::PullRequest => "/pull_request/base/sha",
        Event::Push => "/before",
    };
    let sha = payload
        .pointer(selector)
        .and_then(Value::as_str)
        .ok_or("missing protected commit")?;
    if sha == "0000000000000000000000000000000000000000" {
        return Err("missing protected commit".into());
    }
    oid(sha)
}

fn candidate_profile(workspace: &Path) -> Result<()> {
    for dir in ["Meta", "Meta/tools-retirement"] {
        if !workspace.join(dir).symlink_metadata()?.file_type().is_dir() {
            return Err(format!("expected a checked-out directory at {dir}").into());
        }
    }
    if !workspace
        .join(PROFILE)
        .symlink_metadata()?
        .file_type()
        .is_file()
    {
        return Err(format!("expected a regular file at {PROFILE}").into());
    }
    Ok(())
}

#[derive(Deserialize)]
struct Tree {
    sha: String,
    tree: Vec<Entry>,
    truncated: bool,
}

#[derive(Deserialize)]
struct Entry {
    path: String,
    mode: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
}

fn profile_child(tree: Tree, parent: &str, name: &str, directory: bool) -> Result<String> {
    if tree.truncated || tree.sha != parent {
        return Err("incomplete or mismatched protected Git tree".into());
    }
    let mut entries = tree.tree.into_iter().filter(|e| e.path == name);
    let entry = entries
        .next()
        .ok_or_else(|| format!("missing protected {name}"))?;
    let valid = if directory {
        entry.kind == "tree" && entry.mode == "040000"
    } else {
        entry.kind == "blob" && matches!(entry.mode.as_str(), "100644" | "100755")
    };
    if !valid || entries.next().is_some() {
        return Err(format!("invalid protected entry {name}").into());
    }
    oid(&entry.sha)?;
    Ok(entry.sha)
}

fn protected_profile(base: &str) -> Result<Vec<u8>> {
    let mut object = consumer_commit(base)?.tree.sha;
    for (name, directory) in [
        ("Meta", true),
        ("tools-retirement", true),
        ("mise.toml", false),
    ] {
        let tree: Tree = api(CONSUMER, &format!("git/trees/{object}"))?;
        object = profile_child(tree, &object, name, directory)?;
    }
    consumer_blob(&object)
}

fn install(profile: &Path) -> Result<PathBuf> {
    let ceiling = profile
        .parent()
        .ok_or("missing isolated runner directory")?;
    let data = profile.join("data");
    let mise = || {
        let mut command = Command::new("mise");
        command
            .current_dir(profile)
            .env("MISE_CEILING_PATHS", ceiling)
            .env("MISE_TRUSTED_CONFIG_PATHS", profile)
            .env("MISE_DATA_DIR", &data)
            .env("MISE_ACTIVATE_AGGRESSIVE", "1");
        for key in ["GITHUB_OUTPUT", "GITHUB_ENV", "GITHUB_PATH", "GITHUB_STATE"] {
            command.env_remove(key);
        }
        command
    };
    if !mise().args(["install", TOOL]).status()?.success() {
        return Err("could not install the checker from the protected profile".into());
    }
    let resolved = mise()
        .args(["which", CHECKER, "--tool", TOOL])
        .stderr(Stdio::inherit())
        .output()?;
    if !resolved.status.success() {
        return Err("could not locate the protected checker".into());
    }
    let bytes = resolved
        .stdout
        .strip_suffix(b"\n")
        .ok_or("invalid checker path")?;
    let checked = Path::new(str::from_utf8(bytes)?).canonicalize()?;
    if !checked.starts_with(&data)
        || !checked.is_file()
        || checked
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .any(|b| matches!(b, b'\n' | b'\r'))
    {
        return Err("unexpected installed checker path".into());
    }
    Ok(checked)
}

fn classify_workspace(workspace: &Path, destination: &OsStr, base: &str) -> Result<u8> {
    candidate_profile(workspace)?;
    let runner =
        PathBuf::from(env::var_os("RUNNER_TEMP").ok_or("missing RUNNER_TEMP")?).canonicalize()?;
    if runner.starts_with(workspace) {
        return Err("runner temp must be outside the consumer workspace".into());
    }
    let private = tempfile::Builder::new()
        .prefix("tools-retirement-")
        .tempdir_in(runner)?;
    fs::write(private.path().join("mise.toml"), protected_profile(base)?)?;
    let checker = install(private.path())?;
    let result = Command::new(&checker)
        .current_dir(workspace)
        .args(["current", "classify-tools-pin"])
        .env_remove("GITHUB_OUTPUT")
        .env_remove("GITHUB_ENV")
        .env_remove("GITHUB_PATH")
        .env_remove("GITHUB_STATE")
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .stderr(Stdio::inherit())
        .output()?;
    if !result.status.success() {
        return Ok(result
            .status
            .code()
            .and_then(|code| code.try_into().ok())
            .unwrap_or(1));
    }
    let Some(retired) =
        policy::classification_output(&result.stdout, b"retired=false\n", b"retired=true\n")
    else {
        eprintln!("CI_CHECK_ERROR invalid tools pin classification output");
        return Ok(2);
    };
    let records = format!("retired={retired}\nchecker={}\n", checker.display());
    OpenOptions::new()
        .append(true)
        .open(destination)?
        .write_all(records.as_bytes())?;
    // The host uses this executable in its next step. The runner owns job-temp cleanup.
    let _ = private.keep();
    Ok(0)
}

pub fn classify_action() -> Result<u8> {
    if env::var("GITHUB_REPOSITORY").as_deref() != Ok(CONSUMER) {
        return Err(format!("tools pin classification requires {CONSUMER}").into());
    }
    let payload = serde_json::from_slice(&fs::read(
        env::var_os("GITHUB_EVENT_PATH").ok_or("missing event payload")?,
    )?)?;
    let name = env::var("GITHUB_EVENT_NAME")?;
    let workspace = PathBuf::from(env::var_os("GITHUB_WORKSPACE").ok_or("missing workspace")?);
    let output = env::var_os("GITHUB_OUTPUT").ok_or("missing action output")?;
    match protected_sha(&name, &payload)
        .and_then(|base| classify_workspace(&workspace, &output, base))
    {
        Ok(code) => Ok(code),
        Err(error) => {
            eprintln!("CI_CHECK_ERROR {error}");
            Ok(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::symlink;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    #[test]
    fn event_chooses_its_own_protected_commit() {
        let event =
            json!({"before": B, "after": A, "pull_request":{"base":{"sha":A}, "head":{"sha":B}}});
        assert_eq!(protected_sha("pull_request", &event).unwrap(), A);
        assert_eq!(protected_sha("push", &event).unwrap(), B);
        assert!(protected_sha("workflow_dispatch", &event).is_err());
        for sha in [
            Value::Null,
            json!(""),
            json!("0".repeat(40)),
            json!("a".repeat(39)),
            json!("A".repeat(40)),
        ] {
            assert!(protected_sha("push", &json!({"before":sha,"after":A})).is_err());
            assert!(
                protected_sha(
                    "pull_request",
                    &json!({"before":A,"pull_request":{"base":{"sha":sha}}})
                )
                .is_err()
            );
        }
    }

    #[test]
    fn only_complete_regular_git_paths_supply_profile_bytes() {
        let tree = |kind, mode| {
            serde_json::from_value::<Tree>(json!({"sha": A, "truncated":false, "tree":[{"path":"entry","sha":B,"type":kind,"mode":mode}]})).unwrap()
        };
        assert_eq!(
            profile_child(tree("tree", "040000"), A, "entry", true).unwrap(),
            B
        );
        for mode in ["100644", "100755"] {
            assert_eq!(
                profile_child(tree("blob", mode), A, "entry", false).unwrap(),
                B
            );
        }
        for (kind, mode, directory) in [
            ("blob", "120000", false),
            ("blob", "120000", true),
            ("blob", "100644", true),
            ("tree", "040000", false),
            ("commit", "160000", false),
        ] {
            assert!(profile_child(tree(kind, mode), A, "entry", directory).is_err());
        }
        let mut truncated = tree("tree", "040000");
        truncated.truncated = true;
        assert!(profile_child(truncated, A, "entry", true).is_err());
        assert!(profile_child(tree("tree", "040000"), B, "entry", true).is_err());
        assert!(profile_child(tree("tree", "040000"), A, "absent", true).is_err());
    }

    #[test]
    fn checked_out_profile_requires_real_directories_and_a_regular_file() {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path();
        let parent = root.join("Meta/tools-retirement");
        fs::create_dir_all(&parent).unwrap();
        assert!(candidate_profile(root).is_err());
        let file = root.join(PROFILE);
        fs::write(&file, b"").unwrap();
        candidate_profile(root).unwrap();
        for path in [file, parent, root.join("Meta")] {
            let held = path.with_extension("saved");
            fs::rename(&path, &held).unwrap();
            symlink(&held, &path).unwrap();
            assert!(candidate_profile(root).is_err());
            fs::remove_file(&path).unwrap();
            fs::rename(&held, &path).unwrap();
        }
    }

    #[test]
    fn classifier_stdout_requires_one_exact_record() {
        let present = b"retired=false\n";
        let retired = b"retired=true\n";
        assert_eq!(
            policy::classification_output(present, present, retired),
            Some(false)
        );
        assert_eq!(
            policy::classification_output(retired, present, retired),
            Some(true)
        );
        for output in [
            b"".as_slice(),
            b"retired=maybe\n",
            b"retired=FALSE\n",
            b"retired=true\nretired=false\n",
            b"retired=true",
            b"retired=true\r\n",
            b"retired=false\n\n",
            b"retired=true\0\n",
        ] {
            assert_eq!(
                policy::classification_output(output, present, retired),
                None
            );
        }
    }
}
