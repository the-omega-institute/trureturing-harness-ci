use crate::policy::prefer_attempt_result;
use dec_from_char::DecimalExtended;
use std::ffi::{CString, OsStr};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

pub enum Caller {
    Pipeline,
    PostB,
}

impl Caller {
    fn attempt_digits(&self, name: &OsStr) -> Option<Vec<u8>> {
        let suffix = name.to_str()?.strip_prefix("attempt-")?;
        if suffix.is_empty() {
            return None;
        }
        let digits: Vec<u8> = match self {
            Self::Pipeline => suffix
                .chars()
                .map(|c| c.to_decimal_utf8())
                .collect::<Option<_>>()?,
            Self::PostB => {
                if !suffix.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                suffix.bytes().map(|b| b - b'0').collect()
            }
        };
        Some(digits.into_iter().skip_while(|&b| b == 0).collect())
    }
}

pub fn latest_result(directory: &Path, caller: Caller) -> io::Result<Option<PathBuf>> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        // pathlib.glob used by the pipeline suppresses directory-read errors.
        Err(_) if matches!(caller, Caller::Pipeline) => return Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut latest: Option<(Vec<u8>, PathBuf)> = None;
    for item in entries {
        let entry = match item {
            Err(_) if matches!(caller, Caller::Pipeline) => continue,
            other => other?,
        };
        let Some(digits) = caller.attempt_digits(&entry.file_name()) else {
            continue;
        };
        let path = entry.path().join("result.json");
        if path.is_file()
            && latest.as_ref().is_none_or(|(previous, prior_path)| {
                prefer_attempt_result(&digits, previous, path > *prior_path)
            })
        {
            latest = Some((digits, path));
        }
    }
    Ok(latest.map(|(_, path)| path))
}

// The lane operator historically consumed the last Bash glob match with a result.
// Both nonnumeric suffixes and the active collation order matter here.
pub fn lane_result(directory: &Path) -> Option<PathBuf> {
    let attempts = fs::read_dir(directory).ok()?;
    attempts
        .flatten()
        .filter(|entry| entry.file_name().as_bytes().starts_with(b"attempt-"))
        .filter(|entry| entry.path().join("result.json").is_file())
        .map(|entry| {
            let name = CString::new(entry.file_name().as_bytes()).expect("Unix filename");
            (name, entry.path())
        })
        .max_by(|(left, _), (right, _)| {
            // Both names are NUL-terminated for the duration of the call.
            let order = unsafe { libc::strcoll(left.as_ptr(), right.as_ptr()) };
            order.cmp(&0).then_with(|| left.cmp(right))
        })
        .map(|(_, path)| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_caller_accepts_its_recorded_attempt_names() {
        let directory = tempfile::tempdir().unwrap();
        for attempt in ["0008", "8", "９", "²"] {
            let dir = directory.path().join(format!("attempt-{attempt}"));
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("result.json"), b"{}").unwrap();
        }
        for (caller, expected) in [(Caller::Pipeline, "９"), (Caller::PostB, "8")] {
            let path = latest_result(directory.path(), caller).unwrap().unwrap();
            assert_eq!(
                path,
                directory
                    .path()
                    .join(format!("attempt-{expected}/result.json"))
            );
        }
    }
}
