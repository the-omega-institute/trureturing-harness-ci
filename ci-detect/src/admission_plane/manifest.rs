//! Immutable full FILEMAP index. Returned ordinals refer to the original row objects.
use super::{Row, Rule, compile};
use crate::policy;
use std::collections::HashMap;

pub(crate) struct Manifest {
    rules: Vec<Rule>,
    rooted: HashMap<String, Vec<usize>>,
    global: Vec<usize>,
}

fn root(path: &str) -> &str {
    path.split_once('/').map_or(path, |(part, _)| part)
}

impl Manifest {
    pub(crate) fn new(rows: Vec<Row>) -> Result<Self, String> {
        let rules = compile(rows, true)?;
        let mut rooted: HashMap<String, Vec<usize>> = HashMap::new();
        let mut global = Vec::new();
        for (ordinal, rule) in rules.iter().enumerate() {
            let prefix = root(&rule.pattern.text);
            if prefix.contains('*') {
                global.push(ordinal);
            } else {
                rooted.entry(prefix.to_owned()).or_default().push(ordinal);
            }
        }
        for bucket in rooted.values_mut() {
            bucket.extend_from_slice(&global);
            bucket.sort_unstable();
        }
        Ok(Self {
            rules,
            rooted,
            global,
        })
    }

    pub(crate) fn matches(&self, path: &str) -> Vec<usize> {
        let candidates = self.rooted.get(root(path)).unwrap_or(&self.global);
        candidates
            .iter()
            .copied()
            .filter(|&index| self.rules[index].matches(path))
            .collect()
    }
}

/// # Safety
/// Input is an immutable UTF-8 payload of len bytes. The returned opaque index
/// must be released exactly once after its last query.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_filemap_open_v1(
    data: *const u8,
    len: i32,
) -> *mut std::ffi::c_void {
    if data.is_null() || len <= 0 {
        return std::ptr::null_mut();
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
    std::panic::catch_unwind(|| {
        let rows = serde_json::from_slice(bytes).ok()?;
        let manifest = Manifest::new(rows).ok()?;
        Some(Box::into_raw(Box::new(manifest)).cast())
    })
    .ok()
    .flatten()
    .unwrap_or(std::ptr::null_mut())
}

/// # Safety
/// The handle is an unreleased open result and no query may still borrow it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_filemap_close_v1(handle: *mut std::ffi::c_void) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle.cast::<Manifest>()) });
    }
}

/// # Safety
/// The handle must be live for the entire query. Path contains len UTF-16
/// units and output is a disjoint writable array of capacity i32 values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_filemap_match_v1(
    handle: *const std::ffi::c_void,
    path: *const u16,
    len: i32,
    output: *mut i32,
    capacity: i32,
) -> i32 {
    if handle.is_null()
        || path.is_null()
        || !path.is_aligned()
        || len < 0
        || output.is_null()
        || !output.is_aligned()
        || capacity < 0
    {
        return -1;
    }
    let manifest = unsafe { &*handle.cast::<Manifest>() };
    let units = unsafe { std::slice::from_raw_parts(path, len as usize) };
    std::panic::catch_unwind(|| {
        let Ok(value) = String::from_utf16(units) else {
            return -1;
        };
        let matches = manifest.matches(&value);
        if !policy::manifest_order(&matches, manifest.rules.len()) {
            return -1;
        }
        let Ok(count) = i32::try_from(matches.len()) else {
            return -1;
        };
        if count <= capacity {
            for (i, ordinal) in matches.iter().copied().enumerate() {
                let Ok(index) = i32::try_from(ordinal) else {
                    return -1;
                };
                unsafe {
                    output.add(i).write(index);
                }
            }
        }
        count
    })
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(pattern: &str, exclude: &[&str]) -> Row {
        Row {
            pattern: pattern.into(),
            judge: false,
            exclude: exclude.iter().map(|s| s.to_string()).collect(),
        }
    }
    #[test]
    fn buckets_match_the_entry_scan_with_ordered_duplicates() {
        let index = Manifest::new(vec![
            row("**/*.json", &[]),
            row("Meta/**/*.json", &["Meta/private/**"]),
            row("M*ta/*.json", &[]),
            row("Meta/**/*.json", &[]),
            row("Meta/data.json", &[]),
            row("Meta/data.json", &[]),
            row("other/**", &[]),
        ])
        .unwrap();
        for path in [
            "Meta/data.json",
            "Meta/private/data.json",
            "other/data.json",
            "unknown/data.json",
            "a.json",
            "Meta/none",
            "mEta/data.json",
        ] {
            let expected: Vec<_> = index
                .rules
                .iter()
                .enumerate()
                .filter_map(|(i, r)| r.matches(path).then_some(i))
                .collect();
            assert_eq!(index.matches(path), expected);
        }
        assert_eq!(index.matches("Meta/data.json"), [0, 1, 2, 3, 4, 5]);
        assert_eq!(index.matches("Meta/private/data.json"), [0, 3]);
        assert!(Manifest::new(vec![row("../escape", &[])]).is_err());
        assert!(!policy::manifest_order(&[0, 0], 2));
        assert!(!policy::manifest_order(&[0, 2], 2));
    }
    #[test]
    fn a_short_buffer_returns_the_full_size_without_a_partial_result() {
        let request=br#"[{"pattern":"**","judge":false,"exclude":[]},{"pattern":"a","judge":true,"exclude":[]}]"#;
        let handle = unsafe { trureturing_filemap_open_v1(request.as_ptr(), request.len() as i32) };
        assert!(!handle.is_null());
        let path = [97u16];
        let mut result = [-1, -1];
        assert_eq!(
            unsafe {
                trureturing_filemap_match_v1(handle, path.as_ptr(), 1, result.as_mut_ptr(), 1)
            },
            2
        );
        assert_eq!(result, [-1, -1]);
        assert_eq!(
            unsafe {
                trureturing_filemap_match_v1(handle, path.as_ptr(), 1, result.as_mut_ptr(), 2)
            },
            2
        );
        assert_eq!(result, [0, 1]);
        unsafe { trureturing_filemap_close_v1(handle) };
    }
}
