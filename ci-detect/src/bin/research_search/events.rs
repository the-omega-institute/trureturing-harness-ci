//! Wait for the legacy lock directory to change, a broker process to exit, or cancellation.
use signal_hook::{
    consts::{SIGINT, SIGTERM},
    flag,
    low_level::pipe,
};
#[cfg(target_os = "macos")]
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, ExitStatus};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Instant;

fn owned(raw: i32) -> io::Result<OwnedFd> {
    if raw < 0 {
        Err(io::Error::last_os_error())
    } else {
        // Each syscall that uses this helper returns a newly owned descriptor.
        Ok(unsafe { OwnedFd::from_raw_fd(raw) })
    }
}

#[cfg(target_os = "macos")]
fn subscription(id: usize, filter: i16, flags: u32) -> io::Result<OwnedFd> {
    let fd = owned(unsafe { libc::kqueue() })?;
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) } == -1 {
        return Err(io::Error::last_os_error());
    }
    let mut event: libc::kevent = unsafe { std::mem::zeroed() };
    event.ident = id;
    event.filter = filter;
    event.flags = libc::EV_ADD | libc::EV_ONESHOT;
    event.fflags = flags;
    let rc = unsafe {
        libc::kevent(
            fd.as_raw_fd(),
            &event,
            1,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
        )
    };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(fd)
    }
}

pub struct Directory {
    pub event: OwnedFd,
    #[cfg(target_os = "macos")]
    _directory: File,
}

impl Directory {
    pub fn new(path: &Path) -> io::Result<Self> {
        #[cfg(target_os = "macos")]
        {
            let directory = File::open(path)?;
            let event = subscription(
                directory.as_raw_fd() as usize,
                libc::EVFILT_VNODE,
                libc::NOTE_WRITE | libc::NOTE_DELETE | libc::NOTE_RENAME,
            )?;
            Ok(Self {
                event,
                _directory: directory,
            })
        }
        #[cfg(target_os = "linux")]
        {
            use std::{ffi::CString, os::unix::ffi::OsStrExt};
            let path = CString::new(path.as_os_str().as_bytes())?;
            let event = owned(unsafe { libc::inotify_init1(libc::IN_CLOEXEC) })?;
            let rc = unsafe {
                libc::inotify_add_watch(
                    event.as_raw_fd(),
                    path.as_ptr(),
                    libc::IN_DELETE
                        | libc::IN_MOVED_FROM
                        | libc::IN_DELETE_SELF
                        | libc::IN_MOVE_SELF,
                )
            };
            if rc < 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(Self { event })
            }
        }
    }
}

pub fn process_exit(pid: i32) -> io::Result<Option<OwnedFd>> {
    #[cfg(target_os = "macos")]
    let fd = subscription(pid as usize, libc::EVFILT_PROC, libc::NOTE_EXIT);
    #[cfg(target_os = "linux")]
    let fd = owned(unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0u32) } as i32);
    match fd {
        Err(e) if e.raw_os_error() == Some(libc::ESRCH) => Ok(None),
        other => other.map(Some),
    }
}

pub struct Signals {
    wake: UnixStream,
    received: Arc<AtomicUsize>,
}

impl Signals {
    pub fn new() -> io::Result<Self> {
        let (wake, write) = UnixStream::pair()?;
        let received = Arc::new(AtomicUsize::new(0));
        for sig in [SIGINT, SIGTERM] {
            flag::register_usize(sig, Arc::clone(&received), sig as usize)?;
            pipe::register(sig, write.try_clone()?)?;
        }
        Ok(Self { wake, received })
    }

    pub fn signal(&self) -> i32 {
        self.received.load(Ordering::SeqCst) as i32
    }

    pub fn wait(&self, fd: &OwnedFd, deadline: Option<Instant>) -> io::Result<bool> {
        let mut descriptors = [self.wake.as_raw_fd(), fd.as_raw_fd()].map(|fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        });
        loop {
            if self.signal() != 0 {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let timeout = deadline.map_or(-1, |d| {
                d.saturating_duration_since(Instant::now())
                    .as_millis()
                    .min(i32::MAX as u128) as i32
            });
            let rc =
                unsafe { libc::poll(descriptors.as_mut_ptr(), descriptors.len() as _, timeout) };
            if rc < 0 {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error);
            }
            if self.signal() != 0 {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if rc != 0 {
                return Ok(true);
            }
            if deadline.is_some_and(|d| Instant::now() >= d) {
                return Ok(false);
            }
        }
    }

    pub fn run(&self, command: &mut Command) -> io::Result<i32> {
        if self.signal() != 0 {
            return Ok(128 + self.signal());
        }
        let mut child = command.process_group(0).spawn()?;
        let pid = child.id() as i32;
        let waiting = process_exit(pid).and_then(|event| match event {
            Some(event) => self.wait(&event, None).map(|_| ()),
            None => Ok(()),
        });
        if waiting.is_err() {
            let sig = self.signal();
            // Reap the owned process group before releasing a shared request lock.
            unsafe { libc::kill(-pid, if sig == 0 { SIGTERM } else { sig }) };
        }
        let status = child.wait()?;
        let sig = self.signal();
        if sig != 0 {
            return Ok(128 + sig);
        }
        waiting?;
        Ok(exit_code(status))
    }
}

pub fn exit_code(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}
