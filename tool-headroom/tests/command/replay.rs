//! CI #529, run 50872354802, all three platforms. The 855 sorted (path, LF)
//! pairs and the limits were identical for 19f97caf and the verified #226
//! archive. Only the export source ID differed. Reconstruct the inputs the
//! survey observes without shipping or executing historical programs.
use super::*;
use std::collections::BTreeSet;

const TRACKED: &str = "19f97caf9a2d6ae91fa3915202a93b417bca2352";
const RELEASE: &str = "0a658f91eff9817229c49edb17493205a8c4a109";
const ROWS: &str = "Meta/headroom-input.rows.json";

fn replay(repo: &Repo) {
    let cases: Vec<(Vec<&str>, i32, &str)> =
        serde_json::from_str(include_str!("outputs.json")).unwrap();
    assert_eq!(cases.len(), 17);
    let unique: BTreeSet<_> = cases.iter().map(|case| case.0.as_slice()).collect();
    assert_eq!(unique.len(), 17);
    for margin in [
        "-1", "0", "18", "19", "48", "49", "50", "95", "96", "97", "1000", "1001",
    ] {
        assert!(unique.contains(&["HEAD", margin][..]));
    }
    for args in [
        &["HEAD"][..],
        &[],
        &["--selftest"],
        &["HEAD", "abc"],
        &["refs/heads/unknown-test-revision"],
    ] {
        assert!(unique.contains(args));
    }
    for (args, code, stdout) in cases {
        let result = repo.run(&args);
        assert_eq!(result.status.code(), Some(code), "{args:?} {result:?}");
        assert_eq!(digest(&result.stdout), stdout, "{args:?}");
        if code == 0 {
            assert!(result.stderr.is_empty(), "{args:?} {result:?}");
        } else {
            let cause = if args.len() == 2 {
                "invalid literal for int()"
            } else {
                "cannot resolve Git revision"
            };
            let stderr = String::from_utf8(result.stderr).unwrap();
            assert!(
                stderr.starts_with("HEADROOM_LIMITS_UNREADABLE ") && stderr.contains(cause),
                "{stderr}"
            );
        }
    }
    // A failed selection must not affect the next successful request.
    assert_eq!(
        digest(received(repo.run(&["HEAD"])).as_bytes()),
        "7eae83ae1b70144cb6165efc840c6eaa322282581c85186f5e8d2d3ec6887ae4"
    );
}

fn exported(
    repo: &Repo,
    args: &[&str],
    source: &str,
    expected: &Value,
    archive_digest: Option<&str>,
) {
    let retired = Repo::new();
    let dir = retired.path().join("Meta");
    let mut command = vec!["export"];
    command.extend_from_slice(args);
    command.extend(["--output-dir", dir.to_str().unwrap()]);
    assert_eq!(received(repo.run(&command)), "");
    let payload = fs::read(retired.path().join(ROWS)).unwrap();
    let rows: Value = serde_json::from_slice(&payload).unwrap();
    assert_eq!(rows["schema"], 1);
    assert_eq!(rows["source"], source);
    assert_eq!(rows["limits"], expected["limits"]);
    assert_eq!(rows["lines"], expected["lines"]);
    // Digest of the two declarations and 473 padding LFs in the generated rule.
    assert_eq!(
        rows["limit_source_sha256"],
        "c7543f19713137b27c3c23cd05e529deebc59771032d5de4a9b0993e0b41ad68"
    );
    let descriptor: Value =
        serde_json::from_slice(&fs::read(retired.path().join(DESCRIPTOR)).unwrap()).unwrap();
    assert_eq!(descriptor["schema"], 1);
    assert_eq!(descriptor["source"], source);
    assert_eq!(descriptor["sha256"], digest(&payload));
    assert_eq!(descriptor["path"], ROWS);
    match archive_digest {
        Some(sha) => assert_eq!(descriptor["archive_sha256"], sha),
        None => assert!(descriptor.get("archive_sha256").is_none()),
    }
    let rev = retired.commit(&["Meta"]);
    retired.put("snapshots/origin/dev", rev);
    replay(&retired);
    assert!(!retired.path().join("tools").exists() && !retired.path().join("build").exists());
}

#[test]
fn release_and_tracked_survey_match_the_68_published_outputs() {
    let data = include_bytes!("survey.json");
    assert_eq!(
        digest(data),
        "5c1c693b800b722c0aae16e777df7e28822abb1a599bc27a4267766ba8ee159e"
    );
    let census: Value = serde_json::from_slice(data).unwrap();
    assert_eq!(census["source"], TRACKED);
    assert_eq!(
        census["limit_source_sha256"],
        "4c74003357ae6f60eacfbf40fa8904373a4dfa5ea3629d045d9b9ac06d787ce2"
    );
    // The measured #226 projection differs from the tracked bytes only in source.
    let released = std::str::from_utf8(data)
        .unwrap()
        .replacen(TRACKED, RELEASE, 1);
    assert_eq!(
        digest(released.as_bytes()),
        "1ac7bdecd478b05d37c7f255a75894407cf6a83172ffea3b968c546b5eb03bfb"
    );
    assert_eq!(census["limits"], json!([1000, 96]));
    let entries = census["lines"].as_array().unwrap();
    assert_eq!(entries.len(), 855);
    let tracked = Repo::new();
    let mut archive = tar::Builder::new(Vec::new());
    tracked.put("LICENSE", b"fixture");
    for pair in entries {
        let file = format!("tools/{}", pair[0].as_str().unwrap());
        let count = pair[1].as_u64().unwrap() as usize;
        let mut data = Vec::new();
        if file == RULE {
            data.extend_from_slice(b"internal const int ArtifactHardLineLimit = 1000;\ninternal const int DirectoryFileLimit = 96;\n");
        }
        let remaining = count - data.iter().filter(|b| **b == b'\n').count();
        data.resize(data.len() + remaining, b'\n');
        tracked.put(&file, &data);
        append(&mut archive, &file, 0o644, &data);
    }
    let rev = tracked.commit(&["LICENSE", "tools"]);
    tracked.put("snapshots/origin/dev", &rev);
    replay(&tracked);
    exported(&tracked, &["--source", &rev], &rev, &census, None);

    let pinned = Repo::new();
    let bytes = gzip(&archive.into_inner().unwrap());
    let sha = digest(&bytes);
    pinned.cache(&sha, &bytes);
    let pin =
        json!({"version":"v0.1.1-pr.226.346.g0a658f91eff9","source_sha":RELEASE,"sha256":sha});
    pinned.put("Meta/tools-release.json", pin.to_string());
    let rev = pinned.commit(&["Meta"]);
    pinned.put("snapshots/origin/dev", rev);
    replay(&pinned);

    // Explicit inputs live outside the worktree. Neither the default pin nor the
    // cached bytes for the requested digest may supply this export.
    let external = tempfile::tempdir().unwrap();
    let dir = external.path().canonicalize().unwrap();
    let archive_path = dir.join("external release.tar.gz");
    let pin_path = dir.join("external pin.json");
    fs::write(&archive_path, &bytes).unwrap();
    fs::write(&pin_path, pin.to_string()).unwrap();
    pinned.cache(&sha, b"wrong cache bytes");
    let other = super::archive(4);
    let other_sha = digest(&other);
    pinned.cache(&other_sha, &other);
    pinned.put(
        "Meta/tools-release.json",
        json!({"source_sha": TRACKED, "sha256": other_sha}).to_string(),
    );
    pinned.commit(&["Meta"]);
    exported(
        &pinned,
        &[
            "--archive",
            archive_path.to_str().unwrap(),
            "--pin",
            pin_path.to_str().unwrap(),
        ],
        RELEASE,
        &census,
        Some(&sha),
    );
}
