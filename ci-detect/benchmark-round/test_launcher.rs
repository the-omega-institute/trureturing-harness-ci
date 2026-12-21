//! Run inside the installed service's observer on the delegated ARM worker.
use std::{
    env,
    fs::{self, File},
    io::Read,
    os::{
        fd::AsRawFd,
        unix::{net::UnixStream, process::CommandExt},
    },
    path::Path,
    process::{self, Command},
};

fn main() {
    let args: Vec<_> = env::args_os().collect();
    if args[1] == "child" {
        for fd in &args[2..] {
            let entry = Path::new("/proc/self/fd").join(fd);
            assert_eq!(
                fs::read_link(&entry).unwrap_err().kind(),
                std::io::ErrorKind::NotFound
            );
        }
        eprint!("{}", process::id());
        eprint!(" {}", fs::read_to_string("/proc/self/cgroup").unwrap());
        process::exit(23);
    }
    let [_, launcher, flag, parent] = args.as_slice() else {
        panic!("expected launcher and delegated parent");
    };
    assert_eq!(flag, "--cgroup-parent");
    let leaf = Path::new(parent).join(format!("test-launch-{}", process::id()));
    fs::create_dir(&leaf).unwrap();

    // Mirror linux::launch. Only the launcher inherits the two observer descriptors.
    let launch = |command: &[&str]| {
        let group = File::open(&leaf).unwrap();
        let (mut reader, writer) = UnixStream::pair().unwrap();
        let fds = [group.as_raw_fd(), writer.as_raw_fd()];
        assert!(fds.iter().all(|&fd| fd > 2));
        let names = fds.map(|fd| fd.to_string());
        let mut place = Command::new(launcher);
        place.args(&names).args(command);
        if command.last() == Some(&"child") {
            place.args(&names);
        }
        unsafe {
            place.pre_exec(move || {
                unsafe extern "C" {
                    fn fcntl(fd: i32, op: i32, ...) -> i32;
                }
                const F_SETFD: i32 = 2; // Linux
                for fd in fds {
                    if fcntl(fd, F_SETFD, 0) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        let output = place.output().unwrap();
        drop(writer);
        let mut line = String::new();
        reader.read_to_string(&mut line).unwrap();
        assert!(output.stdout.is_empty());
        (output, line)
    };
    let missing = launch(&[]);
    let child = launch(&[args[0].to_str().unwrap(), "child"]);
    let signal = launch(&["/bin/sh", "-c", "kill -TERM $$"]);
    let invalid = launch(&["/nonexistent/launcher-test"]);
    fs::remove_dir(&leaf).unwrap();
    assert_eq!(missing.0.status.code(), Some(125));
    assert!(missing.1.is_empty() && missing.0.stderr.is_empty());
    assert_eq!(child.0.status.code(), Some(23), "{child:?}");
    assert_eq!(signal.0.status.code(), Some(143));
    assert_eq!(invalid.0.status.code(), Some(126));
    assert!(invalid.0.stderr.starts_with(b"exec: "));
    for (output, line) in [&child, &signal, &invalid] {
        let pid = line.strip_suffix('\n').unwrap().parse::<u32>().unwrap();
        assert!(pid > 0);
        if output.status.code() == Some(23) {
            let group = leaf.strip_prefix("/sys/fs/cgroup").unwrap();
            let expected = format!("{pid} 0::/{}\n", group.display());
            assert_eq!(output.stderr, expected.as_bytes());
        }
    }
}
