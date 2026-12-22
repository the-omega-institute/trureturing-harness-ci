//! Keep descendants in the caller's process group. Only a still-live child
//! owned by this invocation can be the root of failure cleanup.
use rustix::process::{Pid, Signal, kill_process};
use std::process::Child;

#[cfg(target_os = "macos")]
fn children(parent: Pid) -> Vec<Pid> {
    unsafe extern "C" {
        fn proc_listchildpids(parent: i32, entries: *mut i32, bytes: i32) -> i32;
    }
    let mut entries = vec![0i32; 16];
    loop {
        let Ok(bytes) = i32::try_from(size_of_val(&entries[..])) else {
            return vec![];
        };
        // SAFETY: libproc writes at most the supplied byte count into the
        // live, aligned pid_t array and returns a count of child PIDs.
        let n = unsafe {
            proc_listchildpids(parent.as_raw_nonzero().get(), entries.as_mut_ptr(), bytes)
        };
        if n <= 0 {
            return vec![];
        }
        if (n as usize) < entries.len() {
            return entries[..n as usize]
                .iter()
                .copied()
                .filter_map(Pid::from_raw)
                .collect();
        }
        entries.resize(entries.len() * 2, 0);
    }
}

#[cfg(target_os = "linux")]
fn children(parent: Pid) -> Vec<Pid> {
    // Each task reports only the children it started.
    let root = format!("/proc/{}/task", parent.as_raw_nonzero());
    let mut children = Vec::new();
    if let Ok(tasks) = std::fs::read_dir(root) {
        for task in tasks.flatten() {
            if let Ok(pids) = std::fs::read_to_string(task.path().join("children")) {
                children.extend(
                    pids.split_whitespace()
                        .filter_map(|id| Pid::from_raw(id.parse().ok()?)),
                );
            }
        }
    }
    children
}

pub(super) fn terminate(child: &mut Child) {
    if !matches!(child.try_wait(), Ok(None)) {
        return;
    }
    // As in the managed runner, suspend the live parent before enumerating
    // its children, so it cannot reap them or start more while we walk.
    let root = Pid::from_child(child);
    let mut tree = vec![root];
    let mut next = 0;
    while next < tree.len() {
        let parent = tree[next];
        next += 1;
        if kill_process(parent, Signal::STOP).is_ok() {
            tree.extend(children(parent));
        }
    }
    for pid in tree.into_iter().rev() {
        let _ = kill_process(pid, Signal::KILL);
    }
    let _ = child.kill();
}

#[cfg(test)]
#[test]
fn children_include_a_process_started_by_another_thread() {
    use std::process::{Command, Stdio};
    use std::{sync::mpsc, thread};

    thread::scope(|scope| {
        let (send, receive) = mpsc::channel();
        let worker = scope.spawn(move || {
            let mut child = Command::new("/bin/cat")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            // Keep the spawning task alive in wait() while the observer holds
            // stdin open. On Linux this PID belongs to that task's children list.
            let stdin = child.stdin.take().unwrap();
            send.send((Pid::from_child(&child), stdin)).unwrap();
            child.wait().unwrap()
        });
        let (pid, stdin) = receive.recv().unwrap();
        let found = children(rustix::process::getpid());
        drop(stdin);
        assert!(worker.join().unwrap().success());
        assert!(found.contains(&pid), "missing worker child {pid:?}");
    });
}
