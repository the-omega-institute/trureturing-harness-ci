//! CI #529, run 50872354802, all three platforms. The 855 sorted (path, LF)
//! pairs and the limits were identical for 19f97caf and the verified #226
//! archive. Only the export source ID differed. Reconstruct the inputs the
//! survey observes without shipping or executing historical programs.
use super::*;

const TRACKED: &str = "19f97caf9a2d6ae91fa3915202a93b417bca2352";
const RELEASE: &str = "0a658f91eff9817229c49edb17493205a8c4a109";
const ROWS: &str = "Meta/headroom-input.rows.json";

fn replay(repo: &Repo) {
    let cases: Vec<(Vec<&str>, i32, &str)> =
        serde_json::from_str(include_str!("outputs.json")).unwrap();
    assert_eq!(cases.len(), 17);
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

fn exported(repo: &Repo, args: &[&str], source: &str, expected: &Value) {
    let retired = Repo::new();
    let dir = retired.path().join("Meta");
    let mut command = vec!["export"];
    command.extend_from_slice(args);
    command.extend(["--output-dir", dir.to_str().unwrap()]);
    assert_eq!(received(repo.run(&command)), "");
    let payload = fs::read(retired.path().join(ROWS)).unwrap();
    let rows: Value = serde_json::from_slice(&payload).unwrap();
    assert_eq!(rows["source"], source);
    assert_eq!(rows["limits"], expected["limits"]);
    assert_eq!(rows["lines"], expected["lines"]);
    let descriptor: Value =
        serde_json::from_slice(&fs::read(retired.path().join(DESCRIPTOR)).unwrap()).unwrap();
    assert_eq!(descriptor["source"], source);
    assert_eq!(descriptor["sha256"], digest(&payload));
    assert_eq!(descriptor["path"], ROWS);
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
    exported(&tracked, &["--source", &rev], &rev, &census);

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
    exported(
        &pinned,
        &[
            "--archive",
            &format!("build/tools-releases/{sha}.tar.gz"),
            "--pin",
            "Meta/tools-release.json",
        ],
        RELEASE,
        &census,
    );
}
