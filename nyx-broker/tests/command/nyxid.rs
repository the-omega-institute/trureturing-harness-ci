//! Local NyxID stand-in. Only the two exact proxy requests are accepted.
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    // Use the private invocation path, even when multiple fixtures share one binary.
    let executable = env::current_dir()
        .unwrap()
        .join(env::args_os().next().unwrap());
    if executable.file_name() != Some(std::ffi::OsStr::new("nyxid")) {
        return ExitCode::from(99);
    }
    let dir = executable.parent().unwrap();
    let args: Vec<_> = env::args().skip(1).collect();
    let cwd = env::current_dir().unwrap();
    let expected = env::var_os("EXPECTED_CWD");
    let request = if expected.is_some() {
        "answer.txt.request.json"
    } else {
        "out.request.json"
    };
    let listing = args
        == [
            "proxy",
            "request",
            "oracle",
            "api/v1/oracle/pools",
            "--output",
            "json",
        ];
    let chat = args
        == [
            "proxy",
            "request",
            "oracle",
            "api/v1/oracle/openai/v1/chat/completions",
            "--method",
            "POST",
            "--stream",
            "--data",
            &format!("@{request}"),
        ];
    if cwd
        != expected
            .as_deref()
            .map(Path::new)
            .unwrap_or(dir)
            .canonicalize()
            .unwrap()
        || !(listing || chat)
        || io::stdin().read(&mut [0]).unwrap() != 0
    {
        fs::write(dir.join("unexpected"), format!("{cwd:?} {args:?}")).unwrap();
        return ExitCode::from(99);
    }
    let mut calls = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("calls"))
        .unwrap();
    if listing {
        writeln!(calls, "pools").unwrap();
        io::stdout()
            .write_all(&fs::read(dir.join("listing")).unwrap())
            .unwrap();
        if env::var_os("REMOVE_CARRIER").is_some() {
            fs::remove_file(&executable).unwrap();
        }
        return ExitCode::from(env::var("LISTING_EXIT").map_or(0, |s| s.parse().unwrap()));
    }

    writeln!(calls, "chat").unwrap();
    let attempt = fs::read_to_string(dir.join("calls"))
        .unwrap()
        .lines()
        .filter(|&s| s == "chat")
        .count();
    let body = fs::read(request).unwrap();
    if expected.is_some() {
        fs::write(dir.join(format!("request.{attempt}")), body).unwrap();
        let prefix = dir.join(format!("chat.{attempt}"));
        io::stdout()
            .write_all(&fs::read(prefix.join("stream")).unwrap())
            .unwrap();
        io::stderr()
            .write_all(&fs::read(prefix.join("stderr")).unwrap())
            .unwrap();
        return ExitCode::from(
            fs::read_to_string(prefix.join("exit"))
                .unwrap()
                .parse::<u8>()
                .unwrap(),
        );
    }

    assert_eq!(body, fs::read("expected.request.json").unwrap());
    if env::var_os("RECOVER_CARRIER").is_some() {
        if attempt == 1 {
            println!("data: malformed");
        } else {
            println!(
                r#"data: {{"choices":[{{"delta":{{"content":"answer"}},"finish_reason":"stop"}}],"oracle":{{"task_id":"task"}}}}"#
            );
            println!("data: [DONE]");
        }
        return ExitCode::SUCCESS;
    }
    println!(r#"data: {{"choices":[{{"delta":{{"content":"partial"}}}}]}}"#);
    eprintln!("carrier diagnostic");
    if env::var_os("STALL_CARRIER").is_some() {
        println!(": keepalive\n");
        io::stdout().flush().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(8));
    }
    if env::var_os("SIGNAL_CARRIER").is_some() {
        // SAFETY: raise sends SIGTERM to this single-threaded mock process.
        unsafe { libc::raise(libc::SIGTERM) };
    }
    ExitCode::from(4)
}
