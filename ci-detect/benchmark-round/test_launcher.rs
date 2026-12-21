//! Run inside the installed service's observer on the delegated ARM worker.
use std::{
    env,
    fs::{self, File},
    path::Path,
    process::{self, Command},
};

fn main() {
    let args: Vec<_> = env::args_os().collect();
    if args[1] == "child" {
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

    // Stdin carries the open group descriptor, stdout is the private PID pipe.
    let launch = |command: &[&str]| {
        Command::new(launcher)
            .args(["0", "1"])
            .args(command)
            .stdin(File::open(&leaf).unwrap())
            .output()
            .unwrap()
    };
    let missing = launch(&[]);
    let child = launch(&[args[0].to_str().unwrap(), "child"]);
    let signal = launch(&["/bin/sh", "-c", "kill -TERM $$"]);
    let invalid = launch(&["/nonexistent/launcher-test"]);
    fs::remove_dir(&leaf).unwrap();
    assert_eq!(missing.status.code(), Some(125));
    assert!(missing.stdout.is_empty() && missing.stderr.is_empty());
    assert_eq!(child.status.code(), Some(23), "{child:?}");
    assert_eq!(signal.status.code(), Some(143));
    assert_eq!(invalid.status.code(), Some(126));
    assert!(invalid.stderr.starts_with(b"exec: "));
    for output in [&child, &signal, &invalid] {
        let line = std::str::from_utf8(&output.stdout).unwrap();
        let pid = line.strip_suffix('\n').unwrap().parse::<u32>().unwrap();
        assert!(pid > 0);
        if output.status.code() == Some(23) {
            let group = leaf.strip_prefix("/sys/fs/cgroup").unwrap();
            let expected = format!("{pid} 0::/{}\n", group.display());
            assert_eq!(child.stderr, expected.as_bytes());
        }
    }
}
