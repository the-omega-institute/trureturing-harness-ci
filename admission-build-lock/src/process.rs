//! The launcher starts its own session. Its group can outlive its leader.
use crate::policy::{self, Assertion};
use crate::{MARKER, Report};
use std::io::{self, Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};

fn decode_error(error: std::string::FromUtf8Error) -> io::Error {
    let utf8 = error.utf8_error();
    let start = utf8.valid_up_to();
    let first = error.as_bytes()[start];
    let (len, reason) = match utf8.error_len() {
        None => (error.as_bytes().len() - start, "unexpected end of data"),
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

    fn git(&mut self, command: &mut Command) -> io::Result<ExitStatus>;
    fn start(
        &mut self,
        command: Command,
    ) -> io::Result<Session<Self::Leader, Self::Input, Self::Output>>;
}

pub trait Leader {
    fn wait(&mut self) -> io::Result<i32>;
    fn kill_group(&self, signal: i32) -> Result<(), i32>;
}

pub struct System;

impl Commands for System {
    type Leader = Child;
    type Input = ChildStdin;
    type Output = io::PipeReader;

    fn git(&mut self, command: &mut Command) -> io::Result<ExitStatus> {
        Ok(command.stdin(Stdio::inherit()).output()?.status)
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
        // SAFETY: only the async-signal-safe setsid and errno access run after fork.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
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
    output: Option<O>,
}

impl<L: Leader, I: Write, O: Read> Session<L, I, O> {
    pub fn new(leader: L, input: I, output: O) -> Self {
        Self {
            leader,
            input: Some(input),
            output: Some(output),
        }
    }

    fn communicate(&mut self) -> io::Result<(i32, String)> {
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
        let text = String::from_utf8(bytes).map_err(decode_error)?;
        Ok((status, text.replace("\r\n", "\n").replace('\r', "\n")))
    }

    pub fn cleanup(&mut self) -> io::Result<()> {
        let error = self.leader.kill_group(libc::SIGKILL).err();
        if !policy::should_reap(error, libc::ESRCH) {
            return Err(io::Error::from_raw_os_error(error.expect("group failure")));
        }
        self.leader.wait()?;
        self.input.take();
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
