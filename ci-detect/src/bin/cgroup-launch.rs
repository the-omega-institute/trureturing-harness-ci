//! Linux-only helper packaged next to trureturing-benchmark-round.
#![cfg_attr(all(target_os = "linux", not(test)), no_main)]

#[cfg(target_os = "linux")]
#[allow(dead_code)]
#[path = "../benchmark_round/policy.rs"]
mod policy;

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    std::process::ExitCode::from(125)
}

// Use the C entry point to preserve inherited signal dispositions, including
// SIGPIPE on the private announcement pipe, and pass argv unchanged to execvp.
#[cfg(all(target_os = "linux", not(test)))]
#[unsafe(no_mangle)]
unsafe extern "C" fn main(argc: libc::c_int, argv: *const *const libc::c_char) -> libc::c_int {
    use libc::{c_int, c_long, close, perror};
    unsafe extern "C" {
        fn dprintf(fd: c_int, format: *const libc::c_char, ...) -> c_int;
    }
    if argc < 4 {
        return 125;
    }
    // The C runtime provides argc arguments followed by a null pointer. The
    // observer passes an open group and a PID pipe as the first two arguments.
    unsafe {
        let group = libc::atoi(*argv.add(1));
        let announce = libc::atoi(*argv.add(2));
        let mut args: libc::clone_args = std::mem::zeroed();
        // linux/sched.h defines bit 33. libc 0.2.191 truncates it to c_int.
        const CLONE_INTO_CGROUP: u64 = 1 << 33;
        args.flags = CLONE_INTO_CGROUP;
        args.cgroup = group as u64;
        args.exit_signal = libc::SIGCHLD as u64;
        let pid = libc::syscall(libc::SYS_clone3, &args, size_of_val(&args)) as libc::pid_t;
        if pid < 0 {
            perror(c"clone3(CLONE_INTO_CGROUP)".as_ptr());
            return 125;
        }
        close(group);
        if pid == 0 {
            close(announce);
            libc::execvp(*argv.add(3), argv.add(3));
            perror(c"exec".as_ptr());
            libc::_exit(126);
        }
        if dprintf(announce, c"%ld\n".as_ptr(), pid as c_long) < 0 {
            perror(c"announce".as_ptr());
            return 125;
        }
        close(announce);
        loop {
            let mut status = 0;
            let failed = libc::waitpid(pid, &mut status, 0) < 0;
            let interrupted = failed && *libc::__errno_location() == libc::EINTR;
            if let Some(code) = policy::launcher_wait(
                failed,
                interrupted,
                libc::WIFEXITED(status),
                libc::WEXITSTATUS(status) as u8,
                libc::WTERMSIG(status) as u8,
            ) {
                if failed {
                    perror(c"waitpid".as_ptr());
                }
                return code;
            }
        }
    }
}
