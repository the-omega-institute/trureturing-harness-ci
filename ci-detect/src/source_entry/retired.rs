use super::{Result, git, process, snapshot::Snapshot};
use crate::{git_release, policy};
use std::{fs, path::Path};

const PIN: &str = git::PIN;
const LIMIT: usize = 4 * 1024 * 1024;

pub(super) fn absent(path: &Path) -> bool {
    let mut probe = Some(path);
    while let Some(current) = probe {
        match fs::symlink_metadata(current) {
            Ok(metadata) => {
                return current != path
                    && (metadata.is_dir()
                        || metadata.is_symlink()
                            && fs::metadata(current).is_ok_and(|target| target.is_dir()));
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                probe = current.parent()
            }
            Err(_) => return false,
        }
    }
    false
}

pub(super) fn digest(bytes: &[u8]) -> Result<String> {
    let raw = super::materials::document_property(bytes, "sha256")?;
    let value = match raw {
        b"null" => String::new(),
        [b'"', ..] => {
            let text = std::str::from_utf8(raw)
                .map_err(|_| "Cannot transcode invalid UTF-8 JSON text to UTF-16 string.")?;
            serde_json::from_str::<String>(text).map_err(|error| {
                if error
                    .to_string()
                    .starts_with("unexpected end of hex escape")
                {
                    "Cannot read incomplete UTF-16 JSON text as string with missing low surrogate."
                        .to_owned()
                } else {
                    error.to_string()
                }
            })?
        }
        _ => return Err(super::materials::element_type("String", raw)),
    };
    if !policy::release_hex(value.as_bytes(), true) {
        return Err(format!("invalid SHA-256 in {PIN}"));
    }
    Ok(value)
}

fn active(current: &Snapshot) -> bool {
    current
        .files
        .keys()
        .any(|path| git_release::tool(path) || path == PIN)
}

fn selector(path: &Path, digest: &str, root: &Path) -> Result<Option<Vec<String>>> {
    let name = path.to_str().ok_or("invalid tools release selector path")?;
    let reply = process::run_detailed(
        root,
        name,
        &[digest, "empty"],
        &[],
        15,
        process::Capture::Bounded(LIMIT),
        |reader| process::bounded(reader, LIMIT),
    )
    .map_err(|failure| failure.detail)?;
    parse_reply(reply)
}

fn parse_reply(reply: process::Output<Vec<u8>>) -> Result<Option<Vec<String>>> {
    match policy::inventory_reply(reply.code, reply.data.is_empty(), reply.error.is_empty()) {
        policy::InventoryReply::Unavailable => return Ok(None),
        policy::InventoryReply::Failed => {
            let error = process::strict(&reply.error)?.trim();
            return Err(format!("tools release inventory failed: {error}"));
        }
        policy::InventoryReply::Parse => {}
    }
    let output = process::strict(&reply.data)?;
    let paths: Vec<String> = output
        .strip_suffix('\n')
        .map(|text| text.split('\n').map(str::to_owned).collect())
        .unwrap_or_default();
    if !git_release::inventory(&paths) {
        return Err("tools release inventory emitted invalid paths".into());
    }
    Ok(Some(paths))
}

pub(super) fn read(
    root: &Path,
    managed: &Path,
    revision: &str,
    current: &Snapshot,
) -> Result<Option<Vec<String>>> {
    let selector_path = managed.join("tools-release-members");
    if !policy::retired_eligible(
        selector_path.is_file(),
        absent(&root.join(PIN)),
        active(current),
        true,
    ) {
        return Ok(None);
    }
    let Some(digest) = archive_digest(root, managed, revision)? else {
        return Ok(None);
    };
    let archive = root
        .join("build/tools-releases")
        .join(format!("{digest}.tar.gz"));
    if !absent(&archive) {
        return Ok(None);
    }
    let Some(paths) = selector(&selector_path, &digest, root)? else {
        return Ok(None);
    };
    if absent(&archive) && absent(&root.join(PIN)) {
        Ok(Some(paths))
    } else {
        Ok(None)
    }
}

pub(super) fn source(previous: &Snapshot) -> u8 {
    policy::release_source(
        previous.files.contains_key(PIN),
        previous.files.keys().any(|path| git_release::tool(path)),
    )
}

pub(super) fn archive_digest(
    root: &Path,
    managed: &Path,
    revision: &str,
) -> Result<Option<String>> {
    let previous = git::release_entries(git::ReleaseRead::Gateway, root, managed, revision)?;
    if source(&previous) != 1 {
        return Ok(None);
    }
    digest(previous.files[PIN].bytes()).map(Some)
}

// ToolsRelease.Changes uses the ordinary revision reader, with plain Git
// errors. Authenticate a local archive, but never substitute empty members
// for an archive requiring actual expansion.
pub(super) fn compare_archive(root: &Path, managed: &Path, revision: &str) -> Result<()> {
    let previous = git::release_entries(git::ReleaseRead::Archive, root, managed, revision)?;
    const UNAVAILABLE: &str = "native tools release comparison unavailable";
    match source(&previous) {
        0 => return Err(UNAVAILABLE.into()),
        1 => (),
        _ => return Err("revision contains both tracked tools and a tools release pin".into()),
    }
    let digest = digest(previous.files[PIN].bytes())?;
    let archive = root
        .join("build/tools-releases")
        .join(format!("{digest}.tar.gz"));
    authenticate(&archive, &digest)?;
    Err(UNAVAILABLE.into())
}

fn authenticate(archive: &Path, digest: &str) -> Result<()> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(archive).map_err(|e| super::read_error(archive, e))?;
    use std::io::{BufRead, BufReader};
    let mut hash = Sha256::new();
    let mut reader = BufReader::new(&mut file);
    loop {
        let buffer = reader
            .fill_buf()
            .map_err(|e| super::read_error(archive, e))?;
        let count = buffer.len();
        if count == 0 {
            break;
        }
        hash.update(buffer);
        reader.consume(count);
    }
    let actual: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if actual != digest {
        return Err(format!(
            "tools release digest mismatch: {}",
            archive.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn absent_walks_missing_leaves_and_rejects_obstructions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(absent(&root.join("build/release.tar.gz")));
        fs::write(root.join("block"), []).unwrap();
        assert!(!absent(&root.join("block/release.tar.gz")));
        symlink(root.join("missing-target"), root.join("link")).unwrap();
        assert!(!absent(&root.join("link/release.tar.gz")));
        assert!(!absent(&root.join("link")));
        fs::create_dir(root.join("missing-target")).unwrap();
        assert!(absent(&root.join("link/release.tar.gz")));
        assert!(!absent(&root.join("link")));
        fs::write(root.join("missing-target/release.tar.gz"), []).unwrap();
        assert!(!absent(&root.join("link/release.tar.gz")));
        symlink("block", root.join("file")).unwrap();
        assert!(!absent(&root.join("file/nested")));
        symlink("loop", root.join("loop")).unwrap();
        assert!(!absent(&root.join("loop/nested")));
    }

    #[test]
    fn archive_directory_is_denied_on_open_or_first_read() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path();
        assert_eq!(
            authenticate(path, &"0".repeat(64)).unwrap_err(),
            format!("Access to the path '{}' is denied.", path.display())
        );
    }

    #[test]
    fn selector_observes_status_stderr_encoding_then_inventory() {
        let reply = |code, data: &[u8], error: &[u8]| {
            parse_reply(process::Output {
                code,
                data: data.to_vec(),
                error: error.to_vec(),
            })
        };
        assert_eq!(reply(1, b"", b""), Ok(None));
        for (code, data, error, message) in [
            (1, b"x".as_slice(), b"".as_slice(), ""),
            (2, b"", b"  reason\n", "reason"),
            (0, b"\xff", b"warn", "warn"),
        ] {
            assert_eq!(
                reply(code, data, error),
                Err(format!("tools release inventory failed: {message}"))
            );
        }
        assert_eq!(
            reply(0, b"", b"\xff").unwrap_err(),
            process::strict(b"\xff").unwrap_err()
        );
        assert_eq!(
            reply(0, b"\xff", b"").unwrap_err(),
            process::strict(b"\xff").unwrap_err()
        );
        for data in [
            "",
            "tools/a",
            "tools/a\n\n",
            "tools/a\ntools/a\n",
            "tools/../x\n",
            "tool/x\n",
        ] {
            assert_eq!(
                reply(0, data.as_bytes(), b"").unwrap_err(),
                "tools release inventory emitted invalid paths"
            );
        }
        assert_eq!(
            reply(0, b"tools/b\ntools/A\ntools/a\n", b"")
                .unwrap()
                .unwrap(),
            ["tools/b", "tools/A", "tools/a"]
        );
    }

    #[test]
    fn pin_rejects_bad_tokens_at_original_byte_positions() {
        for (bytes, expected) in [
            (
                b" \r\n \x90".as_slice(),
                "'0x90' is an invalid start of a value. LineNumber: 1 | BytePositionInLine: 1.",
            ),
            (
                b"{\"a\": \xff}",
                "'0xFF' is an invalid start of a value. LineNumber: 0 | BytePositionInLine: 6.",
            ),
            (
                b"\xef\xbb\xbf{}",
                "'0xEF' is an invalid start of a value. LineNumber: 0 | BytePositionInLine: 0.",
            ),
            (
                b"{\"sha256\":\"\xff\"}",
                "Cannot transcode invalid UTF-8 JSON text to UTF-16 string.",
            ),
            (
                br#"{"sha256":"\ud800"}"#,
                "Cannot read incomplete UTF-16 JSON text as string with missing low surrogate.",
            ),
            (
                b"{\"a\":[1,]}",
                "The JSON array contains a trailing comma at the end which is not supported in this mode. Change the reader options. LineNumber: 0 | BytePositionInLine: 8.",
            ),
        ] {
            assert_eq!(digest(bytes).unwrap_err(), expected);
        }
    }

    #[test]
    fn skipped_properties_have_document_depth_but_no_numeric_or_string_conversion() {
        let hash = "0".repeat(64);
        for depth in [63, 64] {
            let text = format!(
                r#"{{"extra":{}1e+500{},"sha256":"{hash}"}}"#,
                "[".repeat(depth),
                "]".repeat(depth)
            );
            if depth == 63 {
                assert_eq!(digest(text.as_bytes()).unwrap(), hash);
            } else {
                assert_eq!(
                    digest(text.as_bytes()).unwrap_err(),
                    "The maximum configured depth of 64 has been exceeded. Cannot read next JSON array. LineNumber: 0 | BytePositionInLine: 72."
                );
            }
        }
        let mut bytes = b"{\"extra\":\"\xff\",\"sha256\":\"".to_vec();
        bytes.extend_from_slice(hash.as_bytes());
        bytes.extend_from_slice(b"\"}");
        assert_eq!(digest(&bytes).unwrap(), hash);
    }

    #[test]
    fn pin_uses_the_last_exact_key_and_a_lowercase_digest() {
        let hash = "af".repeat(32);
        let pin = format!(r#"{{"sha256":false,"sha256":"{hash}","SHA256":null}}"#);
        assert_eq!(digest(pin.as_bytes()).unwrap(), hash);
        for value in [
            "null".to_owned(),
            format!("\"{}\"", hash.to_uppercase()),
            "\"deadbeef\"".into(),
        ] {
            let pin = format!(r#"{{"sha256":{value}}}"#);
            assert_eq!(
                digest(pin.as_bytes()).unwrap_err(),
                "invalid SHA-256 in Meta/tools-release.json"
            );
        }
        assert_eq!(
            digest(b"{}").unwrap_err(),
            "The given key was not present in the dictionary."
        );
        assert!(
            digest(br#"{"sha256":false}"#)
                .unwrap_err()
                .ends_with("type 'False'.")
        );
        assert!(digest(b"[]").unwrap_err().ends_with("type 'Array'."));
    }
}
