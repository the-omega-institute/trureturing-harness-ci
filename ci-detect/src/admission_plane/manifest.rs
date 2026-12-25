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
    use std::{
        ffi::c_void,
        sync::atomic::{AtomicPtr, Ordering},
    };

    type Open = unsafe extern "C" fn(*const u8, i32) -> *mut c_void;
    type Lookup = unsafe extern "C" fn(*const c_void, *const u16, i32, *mut i32, i32) -> i32;
    type Close = unsafe extern "C" fn(*mut c_void);

    struct Index {
        // Published once, borrowed by scoped readers, closed only after they join.
        handle: AtomicPtr<c_void>,
        lookup: Lookup,
        close: Close,
        rows: i32,
    }

    impl Drop for Index {
        fn drop(&mut self) {
            // SAFETY: this owner has the matching close and no query can still borrow it.
            unsafe { (self.close)(*self.handle.get_mut()) };
        }
    }

    impl Index {
        fn matches(&self, path: &str) -> Vec<i32> {
            let units: Vec<_> = path.encode_utf16().chain([0]).collect();
            let len = (units.len() - 1).try_into().unwrap();
            let query = |out: &mut [i32]| {
                // SAFETY: both buffers live through this synchronous call. Even an empty
                // path has a non-null address. Each reader owns its output exclusively.
                unsafe {
                    (self.lookup)(
                        self.handle.load(Ordering::Relaxed),
                        units.as_ptr(),
                        len,
                        out.as_mut_ptr(),
                        out.len().try_into().unwrap(),
                    )
                }
            };
            let mut result = vec![-1; 4];
            let count = query(&mut result);
            assert!((0..=self.rows).contains(&count), "{path:?}: {count}");
            if count > 4 {
                assert_eq!(result, [-1; 4], "{path:?}");
                result.resize(count as usize, -1);
                assert_eq!(query(&mut result), count, "{path:?}");
            }
            result.truncate(count as usize);
            result
        }
    }

    fn row(pattern: &str, exclude: &[&str]) -> Row {
        Row {
            pattern: pattern.into(),
            judge: false,
            exclude: exclude.iter().map(|s| s.to_string()).collect(),
        }
    }

    // Independent full scan of the ASCII fixtures. A single star cannot cross
    // a slash, a double star cannot cross LF, and **/ may consume no directory.
    fn accepts(pattern: &[u8], path: &[u8]) -> bool {
        match pattern {
            [] => path.is_empty(),
            [b'*', b'*', b'/', tail @ ..] => {
                accepts(tail, path)
                    || path
                        .iter()
                        .enumerate()
                        .take_while(|&(_, &c)| c != b'\n')
                        .any(|(i, &c)| c == b'/' && accepts(tail, &path[i + 1..]))
            }
            [b'*', b'*', tail @ ..] => {
                accepts(tail, path)
                    || (!path.is_empty() && path[0] != b'\n' && accepts(pattern, &path[1..]))
            }
            [b'*', tail @ ..] => {
                accepts(tail, path)
                    || (!path.is_empty() && path[0] != b'/' && accepts(pattern, &path[1..]))
            }
            [literal, tail @ ..] => path.first() == Some(literal) && accepts(tail, &path[1..]),
        }
    }

    fn check_entry_scan(open: &impl Fn(&[Row]) -> Index) {
        let rows = [
            "Meta/**/*.json",
            "**",
            "Root[1]+(x).json",
            "Meta/*/part*.json",
            "*/data.json",
            "**/*.json",
            "Meta",
            "M*ta/**/*.json",
            "*.json",
            "Other/**",
            ".hidden/**/*.json",
            "Meta/**/*.json",
            "meta/**/*.json",
            "Prefix**/data.json",
        ]
        .map(|pattern| {
            if pattern == "Meta/**/*.json" {
                row(pattern, &["Meta/private/**", "Meta/skip.json"])
            } else {
                row(pattern, &[])
            }
        });
        let index = open(&rows);
        let roots = [
            "Meta",
            "meta",
            "Other",
            "Unknown",
            ".hidden",
            "Prefix",
            "PrefixNested",
            "",
        ];
        let suffixes = [
            "",
            "/",
            "/data.json",
            "/deep/data.json",
            "/deep/part1.json",
            "/skip.json",
            "/private/data.json",
            "/private/nested/data.json",
            "/data.json\n",
            "/data.JSON",
            "//data.json",
        ];
        let extra = [
            "Root[1]+(x).json",
            "Root1x.json",
            "else.json",
            "Meta\\data.json",
            "Meta/data.json/extra",
        ];
        let paths = roots
            .into_iter()
            .flat_map(|root| suffixes.map(|suffix| format!("{root}{suffix}")))
            .chain(extra.map(String::from));
        let mut checked = 0;
        for path in paths {
            let matches = |pattern: &str| accepts(pattern.as_bytes(), path.as_bytes());
            let expected: Vec<_> = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| matches(&r.pattern) && !r.exclude.iter().any(|p| matches(p)))
                .map(|(ordinal, _)| ordinal as i32)
                .collect();
            assert_eq!(index.matches(&path), expected, "{path:?}");
            checked += 1;
        }
        assert_eq!(checked, 93);
    }

    /// # Safety
    /// Supply the three V1 exports from one library, supporting concurrent reads
    /// of immutable handles. Keep that library loaded until this call returns.
    unsafe fn check_filemap_index(open: Open, lookup: Lookup, close: Close) {
        let index = |rows: &[Row]| {
            let payload: Vec<_> = rows
                .iter()
                .map(|r| {
                    serde_json::json!({
                        "pattern": r.pattern, "judge": r.judge, "exclude": r.exclude
                    })
                })
                .collect();
            let bytes = serde_json::to_vec(&payload).unwrap();
            let size = rows.len().try_into().unwrap();
            // SAFETY: open borrows exactly these UTF-8 bytes and returns an owned handle.
            let handle = unsafe { open(bytes.as_ptr(), bytes.len().try_into().unwrap()) };
            assert!(!handle.is_null(), "{payload:?}");
            Index {
                handle: AtomicPtr::new(handle),
                lookup,
                close,
                rows: size,
            }
        };

        check_entry_scan(&index);
        for invalid in [
            &b"["[..],
            br#"[{"pattern":"../escape","judge":false,"exclude":[]}]"#,
        ] {
            // SAFETY: these are valid byte slices containing invalid manifests.
            let handle = unsafe { open(invalid.as_ptr(), invalid.len().try_into().unwrap()) };
            if !handle.is_null() {
                // SAFETY: release the unexpected result before reporting the error.
                unsafe { close(handle) };
                panic!("accepted invalid manifest {invalid:?}");
            }
        }
        let ordered = index(&[
            row("**/*.json", &[]),
            row("Meta/**/*.json", &[]),
            row("M*ta/*.json", &[]),
            row("Meta/**/*.json", &[]),
            row("Meta/data.json", &[]),
        ]);
        assert_eq!(ordered.matches("Meta/data.json"), [0, 1, 2, 3, 4]);
        assert_eq!(ordered.matches("Mata/data.json"), [0, 2]);
        assert!(ordered.matches("Else/data.txt").is_empty());
        // An unpaired UTF-16 surrogate is distinct from a managed null path.
        let invalid = [0xd800u16];
        let mut output = [-7];
        // SAFETY: both one-element buffers and the index remain live through the call.
        let result = unsafe {
            lookup(
                ordered.handle.load(Ordering::Relaxed),
                invalid.as_ptr(),
                1,
                output.as_mut_ptr(),
                1,
            )
        };
        assert_eq!((result, output), (-1, [-7]));

        let globals = index(&[row("Meta/**", &[]), row("**/data.json", &[]), row("*", &[])]);
        assert_eq!(globals.matches("Unknown/data.json"), [1]);
        assert_eq!(globals.matches(""), [2]);
        assert_eq!(globals.matches("data.json"), [1, 2]);
        assert!(index(&[]).matches("Meta/data.json").is_empty());

        let original = index(&[row("Meta/**", &["Meta/private/**"])]);
        let replacement = index(&[row("Meta/**", &[]), row("Other/**", &[])]);
        const READERS: usize = 4;
        let start = std::sync::RwLock::new(());
        std::thread::scope(|scope| {
            // Release all readers when spawning ends, even if a spawn fails.
            // A fixed-size barrier could strand the already running threads.
            let _spawning = start.write().unwrap();
            for _ in 0..READERS {
                scope.spawn(|| {
                    let _reading = start.read().unwrap();
                    for _ in 0..64 / READERS {
                        assert!(original.matches("Meta/private/data.json").is_empty());
                        assert_eq!(replacement.matches("Meta/private/data.json"), [0]);
                        assert!(original.matches("Other/data.json").is_empty());
                        assert_eq!(replacement.matches("Other/data.json"), [1]);
                    }
                });
            }
        });
    }

    #[test]
    fn filemap_index_contract() {
        // SAFETY: the linked exports share the V1 implementation and live for this process.
        unsafe {
            check_filemap_index(
                trureturing_filemap_open_v1,
                trureturing_filemap_match_v1,
                trureturing_filemap_close_v1,
            );
        }
    }

    #[test]
    #[ignore = "requires the verified reference and freshly installed platform archives"]
    fn installed_filemap_contract() {
        crate::engineering::installed::check_archives(|library| {
            let open = library.symbol(c"trureturing_filemap_open_v1");
            let lookup = library.symbol(c"trureturing_filemap_match_v1");
            let close = library.symbol(c"trureturing_filemap_close_v1");
            // SAFETY: these V1 signatures match the exports above. Every index is
            // closed and all readers have joined before the library is unloaded.
            unsafe {
                check_filemap_index(
                    std::mem::transmute::<*mut c_void, Open>(open),
                    std::mem::transmute::<*mut c_void, Lookup>(lookup),
                    std::mem::transmute::<*mut c_void, Close>(close),
                );
            }
        });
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
