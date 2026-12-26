//! Invoke the supplied recorder without an implicit shell fallback.
use crate::policy;
use std::collections::BTreeMap;
use std::ffi::{CString, OsStr, OsString};
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::process::CommandExt;
use std::process::{Command, Output, Stdio};

pub fn decode_text(bytes: &[u8]) -> io::Result<String> {
    let text = std::str::from_utf8(bytes).map_err(|error| decode_error(bytes, error))?;
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

fn decode_error(bytes: &[u8], utf8: std::str::Utf8Error) -> io::Error {
    let start = utf8.valid_up_to();
    let first = bytes[start];
    let (len, reason) = match utf8.error_len() {
        None => (bytes.len() - start, "unexpected end of data"),
        Some(n) if (0xc2..=0xf4).contains(&first) => (n, "invalid continuation byte"),
        Some(n) => (n, "invalid start byte"),
    };
    let location = if len == 1 {
        format!("byte 0x{first:02x} in position {start}")
    } else {
        format!("bytes in position {start}-{}", start + len - 1)
    };
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("UnicodeDecodeError: 'utf-8' codec can't decode {location}: {reason}"),
    )
}

// Keep the strings and their null-terminated pointer table alive together.
// Construct both before fork. No allocation or environment lookup is safe in
// the pre_exec hook.
struct ExecList {
    _strings: Vec<CString>,
    pointers: Vec<*const libc::c_char>,
}

impl ExecList {
    fn new(values: impl Iterator<Item = OsString>) -> io::Result<Self> {
        let strings = values
            .map(|s| CString::new(s.into_vec()))
            .collect::<Result<Vec<_>, _>>()?;
        let mut pointers: Vec<_> = strings.iter().map(|s| s.as_ptr()).collect();
        pointers.push(std::ptr::null());
        Ok(Self {
            _strings: strings,
            pointers,
        })
    }

    fn as_ptr(&self) -> *const *const libc::c_char {
        self.pointers.as_ptr()
    }
}

// SAFETY: pointers refer only to immutable, separately allocated CString
// buffers owned by this list. Moving the list never moves those buffers.
unsafe impl Send for ExecList {}
// SAFETY: neither the array nor its pointees can be mutated through shared access.
unsafe impl Sync for ExecList {}

// PATH entries, including relative ones, are resolved in the child's cwd.
// Command's normal execvp fallback can run a malformed executable as /bin/sh.
pub fn capture(command: &mut Command) -> io::Result<Output> {
    let mut env: BTreeMap<_, _> = std::env::vars_os().collect();
    for (key, value) in command.get_envs() {
        if let Some(value) = value {
            env.insert(key.to_owned(), value.to_owned());
        } else {
            env.remove(key);
        }
    }
    let path = env
        .get(OsStr::new("PATH"))
        .map_or(OsStr::new("/bin:/usr/bin"), OsString::as_os_str);
    let program = command.get_program();
    let candidates = std::env::split_paths(path)
        .map(|dir| CString::new(dir.join(program).into_os_string().into_vec()))
        .collect::<Result<Vec<_>, _>>()?;
    let args = ExecList::new(
        std::iter::once(program)
            .chain(command.get_args())
            .map(OsStr::to_owned),
    )?;
    let vars = ExecList::new(env.into_iter().map(|(mut key, value)| {
        key.push("=");
        key.push(value);
        key
    }))?;
    // SAFETY: the closure owns its strings and both pointer tables. Only
    // execve and raw errno handling run in the child between fork and exec.
    unsafe {
        command.pre_exec(move || {
            let mut saved = None;
            let mut last = libc::ENOENT;
            for candidate in &candidates {
                libc::execve(candidate.as_ptr(), args.as_ptr(), vars.as_ptr());
                last = io::Error::last_os_error()
                    .raw_os_error()
                    .unwrap_or(libc::EIO);
                saved = policy::save_exec_error(saved, last, libc::ENOENT, libc::ENOTDIR);
            }
            Err(io::Error::from_raw_os_error(saved.unwrap_or(last)))
        });
    }
    command.stdin(Stdio::inherit()).output()
}
