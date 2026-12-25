//! The launcher starts its own session. Its group can outlive its leader.
use crate::policy::{self, Assertion};
use crate::{MARKER, Report};
use std::collections::BTreeMap;
use std::ffi::{CString, OsStr, OsString};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Output, Stdio};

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

pub trait Commands {
    type Leader: Leader;
    type Input: Write;
    type Output: Read;

    fn capture(&mut self, command: &mut Command) -> io::Result<Output>;
    fn reader_git(&self, repo: &Path) -> io::Result<PathBuf> {
        let path = std::env::var_os("PATH").ok_or_else(|| io::Error::other("KeyError: 'PATH'"))?;
        crate::reader::find_git(repo, &path)
    }
    fn start(
        &mut self,
        command: Command,
    ) -> io::Result<Session<Self::Leader, Self::Input, Self::Output>>;
}

pub trait Leader {
    fn wait(&mut self) -> io::Result<i32>;
    fn kill_group(&self, signal: i32) -> Result<(), i32>;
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

// Search the child's PATH after chdir for bare names. An explicit adapter
// path gets one attempt. Never interpret bad executables via /bin/sh.
fn direct_exec(command: &mut Command, new_session: bool) -> io::Result<()> {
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
    let candidates = if Path::new(program).is_absolute() {
        vec![CString::new(program.to_owned().into_vec())?]
    } else {
        std::env::split_paths(path)
            .map(|dir| CString::new(dir.join(program).into_os_string().into_vec()))
            .collect::<Result<Vec<_>, _>>()?
    };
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

    // SAFETY: after fork use only setsid, execve and raw errno handling.
    // All C strings and both pointer tables are owned by the closure. A
    // successful execve never returns. Returning Err makes spawn report the
    // startup error to the parent before a Session can be created.
    unsafe {
        command.pre_exec(move || {
            if new_session && libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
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
    Ok(())
}

pub struct System;

impl Commands for System {
    type Leader = Child;
    type Input = ChildStdin;
    type Output = io::PipeReader;

    fn capture(&mut self, command: &mut Command) -> io::Result<Output> {
        direct_exec(command, false)?;
        command.stdin(Stdio::inherit()).output()
    }

    fn start(
        &mut self,
        mut command: Command,
    ) -> io::Result<Session<Child, ChildStdin, io::PipeReader>> {
        let (reader, writer) = io::pipe()?;
        command
            .stdin(Stdio::piped())
            .stdout(writer.try_clone()?)
            .stderr(writer);
        direct_exec(&mut command, true)?;
        let mut child = command.spawn()?;
        let input = child.stdin.take().expect("piped stdin");
        Ok(Session::new(child, input, reader))
    }
}

impl Leader for Child {
    fn wait(&mut self) -> io::Result<i32> {
        let status = Child::wait(self)?;
        Ok(status
            .code()
            .unwrap_or_else(|| -status.signal().expect("terminated child")))
    }

    fn kill_group(&self, signal: i32) -> Result<(), i32> {
        // SAFETY: setsid established this child's PID as the process group ID.
        let pgid = self.id() as libc::pid_t;
        if unsafe { libc::killpg(pgid, signal) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error()
                .raw_os_error()
                .expect("killpg errno"))
        }
    }
}

pub struct Session<L, I, O> {
    leader: L,
    input: Option<I>,
    pending_reply: &'static [u8],
    output: Option<O>,
    text: String,
    partial: Vec<u8>,
}

impl<L: Leader, I: Write, O: Read> Session<L, I, O> {
    pub fn new(leader: L, input: I, output: O) -> Self {
        Self {
            leader,
            input: Some(input),
            pending_reply: &[],
            output: Some(output),
            text: String::new(),
            partial: Vec::new(),
        }
    }

    // Text-mode readline decodes an entire read before returning its first
    // line, even if a bad byte follows the newline. Keep the valid remainder
    // and any incomplete code point for the waiter's second acknowledgement.
    pub fn line(&mut self) -> io::Result<String> {
        let output = self.output.as_mut().expect("open stdout");
        let mut buf = [0; 8192];
        loop {
            if let Some(end) = self.text.find(['\r', '\n']) {
                let tail = &self.text[end..];
                if tail != "\r" {
                    let len = if tail.starts_with("\r\n") { 2 } else { 1 };
                    let line = format!("{}\n", &self.text[..end]);
                    self.text.drain(..end + len);
                    return Ok(line);
                }
            }
            let n = match output.read(&mut buf) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                result => result?,
            };
            self.partial.extend_from_slice(&buf[..n]);
            let valid = match std::str::from_utf8(&self.partial) {
                Ok(all) => all,
                Err(error)
                    if policy::defer_utf8_error(
                        n == 0,
                        error.error_len().is_none(),
                        &self.partial[error.valid_up_to()..],
                    ) =>
                {
                    std::str::from_utf8(&self.partial[..error.valid_up_to()]).expect("valid prefix")
                }
                Err(error) => return Err(decode_error(&self.partial, error)),
            };
            self.text.push_str(valid);
            self.partial.drain(..valid.len());
            if n == 0 {
                return Ok(std::mem::take(&mut self.text).replace('\r', "\n"));
            }
        }
    }

    // Keep only bytes the pipe has not accepted. A failed phase flush can
    // leave them buffered until the leader is reaped and stdin is closed.
    fn flush_reply(&mut self) -> io::Result<()> {
        let input = self.input.as_mut().expect("open stdin");
        while !self.pending_reply.is_empty() {
            match input.write(self.pending_reply) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => self.pending_reply = &self.pending_reply[n..],
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        input.flush()
    }

    // Unlike communicate, a phase keeps stdin open and propagates EPIPE.
    pub fn reply(&mut self, code: &'static [u8]) -> io::Result<()> {
        self.pending_reply = code;
        self.flush_reply()
    }

    pub fn wait(&mut self) -> io::Result<i32> {
        self.leader.wait()
    }

    pub fn finish_phase(&mut self) -> io::Result<i32> {
        self.reply(b"0\n")?;
        self.wait()
    }

    pub fn terminate(&mut self) -> io::Result<i32> {
        // The ESRCH exception applies only to the final SIGKILL cleanup.
        self.leader
            .kill_group(libc::SIGTERM)
            .map_err(io::Error::from_raw_os_error)?;
        self.wait()
    }

    pub fn remaining(&mut self) -> io::Result<String> {
        // readline may have already consumed bytes past its newline.
        let mut tail = std::mem::take(&mut self.partial);
        self.output
            .as_mut()
            .expect("open stdout")
            .read_to_end(&mut tail)?;
        let text = std::str::from_utf8(&tail).map_err(|e| decode_error(&tail, e))?;
        self.text.push_str(text);
        Ok(self.text.replace("\r\n", "\n").replace('\r', "\n"))
    }

    fn close_reply(&mut self) -> io::Result<()> {
        if self.pending_reply.is_empty() {
            return Ok(());
        }
        // Text close flushes first. The underlying buffered close still
        // drains pending bytes on failure. Both belong to one cleanup error.
        let Err(first) = self.flush_reply() else {
            return Ok(());
        };
        if !self.pending_reply.is_empty()
            && let Err(last) = self.flush_reply()
        {
            return Err(io::Error::other(format!(
                "{}\n\nDuring handling of the above exception, another exception occurred:\n\n{}",
                crate::diagnostic(&first),
                crate::diagnostic(&last)
            )));
        }
        Err(first)
    }

    pub(crate) fn communicate(&mut self) -> io::Result<(i32, String)> {
        let input = self.input.as_mut().expect("open stdin");
        // communicate ignores an early close by a child that has already failed.
        if let Err(error) = input.write_all(b"0\n").and_then(|_| input.flush())
            && error.kind() != io::ErrorKind::BrokenPipe
        {
            return Err(error);
        }
        self.input.take();
        let mut bytes = Vec::new();
        self.output
            .as_mut()
            .expect("open stdout")
            .read_to_end(&mut bytes)?;
        self.output.take();
        let status = self.leader.wait()?;
        Ok((status, decode_text(&bytes)?))
    }

    pub fn cleanup(&mut self) -> io::Result<()> {
        let error = self.leader.kill_group(libc::SIGKILL).err();
        if !policy::should_reap(error, libc::ESRCH) {
            return Err(io::Error::from_raw_os_error(error.expect("group failure")));
        }
        self.leader.wait()?;
        let close = self.close_reply();
        self.input.take();
        close?;
        self.output.take();
        Ok(())
    }

    pub fn missing_identity(mut self, report: &mut Report) {
        match self.communicate() {
            Err(error) => report.errors.push(error),
            Ok((status, output)) => {
                match policy::judge(status, output.as_bytes(), MARKER.as_bytes()) {
                    Assertion::Passed => (),
                    Assertion::ZeroStatus => report.failure = Some("0 == 0".into()),
                    Assertion::Entered => {
                        report.failure = Some(format!(
                            "'{MARKER}' unexpectedly found in {}",
                            super::quoted(&output)
                        ))
                    }
                }
            }
        }
        // unittest registers cleanup before the first interaction with the child.
        // It runs even after a failed assertion, read, decode or wait.
        if let Err(error) = self.cleanup() {
            report.errors.push(error);
        }
    }
}
