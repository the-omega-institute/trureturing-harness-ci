use std::{cell::RefCell, fs};
use tempfile::TempDir;

use super::*;

const FORMAL: &[u8] = include_bytes!("../../tests/route/formal.json");
const BLUEPRINT: &[u8] = include_bytes!("../../tests/route/blueprint.yaml");
const FORMAL_OUT: &[u8] = include_bytes!("../../tests/route/formal.stdout");
const BLUEPRINT_OUT: &[u8] = include_bytes!("../../tests/route/blueprint.stdout");
const LEAN: &str = "D5/S0/Carrier";
const BLUE: &str = "Blueprint/D5/S0/Carrier";

fn write(root: &Path, path: &str, data: impl AsRef<[u8]>) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

fn consumer() -> TempDir {
    let host = tempfile::tempdir().unwrap();
    write(
        host.path(),
        "Meta/FILEMAP.toml",
        include_bytes!("../../tests/route/filemap.toml"),
    );
    write(
        host.path(),
        "Meta/domains.yaml",
        include_bytes!("../../tests/route/domains.yaml"),
    );
    host
}

fn inventory(
    stage: impl AsRef<[u8]>,
    others: impl AsRef<[u8]>,
) -> impl Fn(&Path, &[&str]) -> RouteResult<Vec<u8>> {
    let calls = RefCell::new(0);
    move |root, args| {
        assert!(root.join("Meta/FILEMAP.toml").is_file());
        let mut calls = calls.borrow_mut();
        let result = match *calls {
            0 => {
                assert_eq!(args, &["ls-files", "--stage", "-z"]);
                stage.as_ref().to_vec()
            }
            1 => {
                assert_eq!(args, &["ls-files", "--others", "--exclude-standard", "-z"]);
                others.as_ref().to_vec()
            }
            _ => panic!("extra Git invocation {args:?}"),
        };
        *calls += 1;
        Ok(result)
    }
}

fn no_git(_: &Path, _: &[&str]) -> RouteResult<Vec<u8>> {
    panic!("a rejected manifest or a nonstructural route queried Git")
}

#[test]
fn file_and_stdin_match_the_original_json_and_yaml_receipts() {
    let host = consumer();
    write(host.path(), "blueprint.yaml", BLUEPRINT);
    assert_eq!(
        route(host.path(), Some("-"), FORMAL, &inventory([], [])).unwrap(),
        FORMAL_OUT
    );
    assert_eq!(
        route(
            host.path(),
            Some("blueprint.yaml"),
            &[][..],
            &inventory([], [])
        )
        .unwrap(),
        BLUEPRINT_OUT
    );
    let nonspecific = std::str::from_utf8(BLUEPRINT)
        .unwrap()
        .replace("plane: \"B\"", "plane: ! B");
    assert_eq!(
        route(
            host.path(),
            Some("-"),
            nonspecific.as_bytes(),
            &inventory([], [])
        )
        .unwrap(),
        BLUEPRINT_OUT
    );
}

#[test]
fn manifest_refusals_precede_git_and_archive() {
    let host = consumer();
    write(host.path(), repository::PIN, b"invalid");
    let base: serde_json::Value = serde_json::from_slice(FORMAL).unwrap();
    for (field, value, error) in [
        (
            "selector",
            "decl",
            "SL-015 route: routed path does not have a canonical GID inverse",
        ),
        (
            "selector",
            "bad.selector",
            "SL-015 route: F selector is not a canonical declaration",
        ),
        (
            "theory",
            "D6",
            "SL-021 route: D6 is uninstantiated under D5-T0009",
        ),
        (
            "domain",
            "Unknown",
            "SL-015 route: formal route requires a controlled domain",
        ),
        (
            "subdomain",
            "Carrier/Observer",
            "SL-015 route: subdomain must differ from domain",
        ),
        (
            "subdomain",
            "Observer/Observer",
            "SL-015 route: subdomain segments must not repeat",
        ),
    ] {
        let mut manifest = base.clone();
        manifest[field] = value.into();
        let input = serde_json::to_vec(&manifest).unwrap();
        assert_eq!(
            route(host.path(), Some("-"), input.as_slice(), &no_git).unwrap_err(),
            error
        );
    }
    for (input, error) in [
        (&b"theory: D5\ntheory: D6\n"[..], "Duplicate key theory"),
        (
            &b"\xff"[..],
            "Unable to translate bytes [FF] at index 0 from specified code page to Unicode.",
        ),
        (
            &b"{\"theory\":"[..],
            "Expected depth to be zero at the end of the JSON payload. There is an open JSON object or array that should be closed. LineNumber: 0 | BytePositionInLine: 10.",
        ),
        (
            &b"{\"theory\":\"D5\",\"theory\":\"D5\"}"[..],
            "manifest has a duplicate key or non-string value: theory",
        ),
        (
            &b"theory: &anchor D5\n"[..],
            "manifest anchors and custom tags are forbidden",
        ),
        (&b"theory: *alias\n"[..], "manifest aliases are forbidden"),
        (
            &b"theory: !custom D5\n"[..],
            "manifest anchors and custom tags are forbidden",
        ),
        (
            &b"theory: [D5]\n"[..],
            "manifest has duplicate/non-scalar keys or a merge key",
        ),
    ] {
        let actual = route(host.path(), Some("-"), input, &no_git).unwrap_err();
        assert_eq!(actual, format!("INFRASTRUCTURE_FAILURE {error}"));
    }
    assert_eq!(
        route(host.path(), Some("../external.json"), &[][..], &no_git).unwrap_err(),
        "INFRASTRUCTURE_FAILURE manifest path must be repository-relative"
    );
}

#[test]
fn policy_comes_from_the_worktree_and_evidence_never_reads_the_snapshot() {
    let host = consumer();
    let input = br#"{"theory":"D5","plane":"E","domain":"Carrier","module":"AlgebraicModel","generality":"G","selector":"result","artifact":"json","tag":""}"#;
    let filemap = host.path().join("Meta/FILEMAP.toml");
    let base = fs::read_to_string(&filemap).unwrap();
    let files = base.lines().skip(1).take(3).collect::<Vec<_>>().join("\n");
    write(
        host.path(),
        "Meta/FILEMAP.route.toml",
        format!("schema_version = 6\n{files}\n"),
    );
    let including = base.replace(&files, "include = [\"FILEMAP.route.toml\"]");
    write(host.path(), "Meta/FILEMAP.toml", &including);
    write(host.path(), repository::PIN, b"corrupt");
    write(
        host.path(),
        "Meta/domains.yaml",
        b"domains:\n  Carrier:\n    stratum: S2\n    definition: Follows host policy.\n",
    );
    let output = route(host.path(), Some("-"), &input[..], &no_git).unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(report["gid"], "D5/E/S2/Carrier/AlgebraicModel.result--json");
    assert_eq!(report["stratum"], "S2");
    write(
        host.path(),
        "Meta/FILEMAP.toml",
        including.replace("[\"result\"]", "[\"other\"]"),
    );
    let error = route(host.path(), Some("-"), &input[..], &no_git).unwrap_err();
    assert_eq!(
        error,
        "SL-015 route: artifact kind json does not allow selector result in scope formal"
    );
    write(host.path(), "Meta/domains.yaml", b"broken: [");
    assert_eq!(
        route(host.path(), Some("-"), &input[..], &no_git).unwrap_err(),
        "INFRASTRUCTURE_FAILURE While parsing a node, did not find expected node content."
    );
}

#[test]
fn counts_only_present_index_or_unignored_files_and_projects_each_structural_side() {
    let host = consumer();
    let mut others = String::new();
    for bucket in [LEAN, BLUE] {
        let extension = if bucket == LEAN { "lean" } else { "scribe.cs" };
        for index in 0..95 {
            let path = format!("{bucket}/Unit{index}.{extension}");
            write(host.path(), &path, []);
            others.push_str(&format!("{path}\0"));
        }
    }
    let generated = format!("{BLUE}/Generated.md");
    write(host.path(), &generated, []);
    others.push_str(&format!("{generated}\0"));
    let nested = format!("{BLUE}/Nested/Nested.scribe.cs");
    write(host.path(), &nested, []);
    others.push_str(&format!("{nested}\0"));
    write(host.path(), &format!("{BLUE}/Ignored.scribe.cs"), []);

    let gone = format!("100644 oid 0\t{BLUE}/Deleted.scribe.cs\0");
    let ok = || route(host.path(), Some("-"), FORMAL, &inventory(&gone, &others)).unwrap();
    assert_eq!(ok(), FORMAL_OUT);

    let extra_blue = format!("{BLUE}/Extra.scribe.cs");
    write(host.path(), &extra_blue, []);
    let staged = format!("{gone}100644 oid 0\t{extra_blue}\0");
    let error = route(host.path(), Some("-"), FORMAL, &inventory(&staged, &others)).unwrap_err();
    assert_eq!(
        error,
        format!(
            "SL-003 route: bucket at capacity — 只裂不迁: {BLUE} projected occupancy 97 exceeds maximum 96; split only, choose a sibling bucket or a new bucket, or create a subdomain in this bucket. Same-stratum buckets: ArithmeticFunctions=0, Carrier=96"
        )
    );
    fs::remove_file(host.path().join(extra_blue)).unwrap();
    for path in [
        format!("{BLUE}/RouteManifestProbe.scribe.cs"),
        format!("{LEAN}/RouteManifestProbe.lean"),
    ] {
        write(host.path(), &path, []);
        others.push_str(&format!("{path}\0"));
    }
    assert_eq!(
        route(host.path(), Some("-"), FORMAL, &inventory(gone, &others)).unwrap(),
        FORMAL_OUT
    );
}

#[test]
fn pin_requires_a_present_authenticated_installation_and_restores_after_removal() {
    use flate2::{Compression, write::GzEncoder};

    let host = consumer();
    let root = host.path();
    let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let member = b"installed tool";
    let mut header = tar::Header::new_gnu();
    header.set_mode(0o644);
    header.set_size(member.len() as u64);
    archive
        .append_data(&mut header, "tools/input", &member[..])
        .unwrap();
    let bytes = archive.into_inner().unwrap().finish().unwrap();
    let digest = crate::topology_projects::hash(&bytes);
    let cache = format!("build/tools-releases/{digest}.tar.gz");
    write(
        root,
        repository::PIN,
        format!("{{\"sha256\":\"{digest}\"}}"),
    );

    let formal = || route(root, Some("-"), FORMAL, &inventory([], []));
    let expected = format!(
        "INFRASTRUCTURE_FAILURE Could not find a part of the path '{}'.",
        root.join(&cache).display()
    );
    assert_eq!(formal().unwrap_err(), expected);
    assert_eq!(
        route(root, Some("-"), BLUEPRINT, &inventory([], [])).unwrap_err(),
        expected
    );
    write(root, &cache, b"bad archive");
    assert_eq!(
        formal().unwrap_err(),
        format!(
            "INFRASTRUCTURE_FAILURE tools release digest mismatch: {}",
            root.join(&cache).display()
        )
    );
    write(root, &cache, bytes);
    assert_eq!(
        formal().unwrap_err(),
        "INFRASTRUCTURE_FAILURE installed file differs from pinned tools release: tools/input"
    );
    write(root, "tools/input", member);
    assert_eq!(formal().unwrap(), FORMAL_OUT);
    fs::remove_file(root.join(repository::PIN)).unwrap();
    fs::remove_file(root.join(&cache)).unwrap();
    fs::remove_file(root.join("tools/input")).unwrap();
    assert_eq!(formal().unwrap(), FORMAL_OUT);
}

#[test]
fn propagates_git_error_and_refuses_an_unmerged_index() {
    let host = consumer();
    let error = route(host.path(), Some("-"), FORMAL, &|_, argv| {
        assert_eq!(argv, &["ls-files", "--stage", "-z"]);
        Err("fatal: index file corrupt".into())
    })
    .unwrap_err();
    assert_eq!(error, "INFRASTRUCTURE_FAILURE fatal: index file corrupt");
    let unmerged = format!("100644 oid 1\t{LEAN}/Conflict.lean\0");
    assert_eq!(
        route(host.path(), Some("-"), FORMAL, &inventory(unmerged, [])).unwrap_err(),
        format!(
            "INFRASTRUCTURE_FAILURE unmerged or duplicate repository entry: {LEAN}/Conflict.lean"
        )
    );
}

#[test]
fn sl003_counts_a_new_output_once_and_never_wraps() {
    for (count, existing, expected) in [
        (95, false, true),
        (96, true, true),
        (96, false, false),
        (97, true, false),
        (usize::MAX, false, false),
        (usize::MAX, true, false),
    ] {
        assert_eq!(decision::has_room(count, existing), expected);
    }
}
