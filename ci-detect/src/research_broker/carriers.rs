//! Identify the executable and operand slots in the flattened ps command column.
use std::io;
use std::path::Path;
use std::process::Command;

pub const BROKER: &str = "trureturing-nyx-broker";

fn after_program<'a>(words: &'a [String], names: &[&str]) -> Option<&'a [String]> {
    for end in 1..=words.len() {
        let text = words[..end].join(" ");
        let path = Path::new(&text);
        if path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| names.contains(&s))
            && (end == 1 || path.is_file())
        {
            return Some(&words[end..]);
        }
        if end == 1 && (!path.is_absolute() || path.is_file()) {
            break;
        }
    }
    None
}

fn mise_args(mut args: &[String]) -> Option<&[String]> {
    while let Some((flag, rest)) = args.split_first() {
        match flag.as_str() {
            "-q" | "--quiet" => args = rest,
            "-C" | "--cd" => {
                if rest.is_empty() {
                    return None;
                }
                let n = (1..rest.len())
                    .find(|&n| Path::new(&rest[..n].join(" ")).is_dir())
                    .unwrap_or(1);
                args = &rest[n..];
            }
            _ => break,
        }
    }
    if !args.starts_with(&["exec".into(), format!("http:{BROKER}"), "--".into()]) {
        return None;
    }
    after_program(&args[3..], &[BROKER])
}

fn request(text: &str) -> bool {
    let words =
        shlex::split(text).unwrap_or_else(|| text.split_whitespace().map(str::to_owned).collect());
    let Some((program, args)) = words.split_first() else {
        return false;
    };
    if args.iter().any(|a| a == "-h" || a == "--help") {
        return false;
    }
    let interpreter = Path::new(program)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let operands = if let Some(rest) = after_program(&words, &[BROKER]) {
        Some(rest)
    } else if let Some(rest) = after_program(&words, &["mise"]) {
        mise_args(rest)
    } else if interpreter
        .strip_prefix("python")
        .is_some_and(|suffix| suffix.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
        || program.ends_with("/Python.app/Contents/MacOS/Python")
    {
        let first = args
            .iter()
            .position(|s| {
                !s.strip_prefix('-')
                    .is_some_and(|f| !f.is_empty() && f.bytes().all(|b| b"BEIObsSuvx".contains(&b)))
            })
            .unwrap_or(args.len());
        let rest = &args[first..];
        let rest = rest.strip_prefix(&["--".into()]).unwrap_or(rest);
        if after_program(rest, &["run-oracle-worker.py"]).is_some() {
            return true;
        }
        after_program(rest, &["nyx.py"])
    } else {
        let rest = if interpreter == "bash" {
            args.strip_prefix(&["--".into()]).unwrap_or(args)
        } else {
            &words
        };
        return after_program(rest, &["nyx-seat.sh", "run-oracle-worker.sh"]).is_some();
    };
    operands.is_some_and(|v| v.len() >= 3 && v[0] == "ask")
}

pub fn active() -> io::Result<Option<i32>> {
    let output = Command::new("ps")
        .args(["-axww", "-o", "pid=,ppid=,command="])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other("ps failed"));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut any = false;
    for line in text.lines() {
        let Some((pid, rest)) = line.trim_start().split_once(char::is_whitespace) else {
            continue;
        };
        let Some((_, command)) = rest.trim_start().split_once(char::is_whitespace) else {
            continue;
        };
        if let Ok(pid) = pid.parse::<i32>()
            && pid > 0
        {
            any = true;
            if request(command.trim_start()) {
                return Ok(Some(pid));
            }
        }
    }
    if any {
        Ok(None)
    } else {
        Err(io::Error::other("empty process list"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_active_request_carriers_are_busy() {
        for text in [
            "trureturing-nyx-broker ask brief out",
            "/opt/mise --quiet -C /tmp exec http:trureturing-nyx-broker -- trureturing-nyx-broker ask brief out",
            "/bin/bash -- /tmp/nyx-seat.sh x",
            "/usr/bin/python3.14 -B -- /tmp/run-oracle-worker.py a",
            "python3 /tmp/nyx.py ask b o",
        ] {
            assert!(request(text), "{text}");
        }
        for text in [
            "trureturing-nyx-broker rules brief out",
            "trureturing-nyx-broker ask -h out",
            "bash -c 'nyx-seat.sh a'",
            "python3 -c 'run-oracle-worker.py a'",
            "mise -C /tmp exec http:other -- trureturing-nyx-broker ask b o",
            "ps -axww -o pid=,ppid=,command=",
        ] {
            assert!(!request(text), "{text}");
        }
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Folder Here").join(BROKER);
        std::fs::create_dir(exe.parent().unwrap()).unwrap();
        std::fs::File::create(&exe).unwrap();
        assert!(request(&format!("{} ask brief out", exe.display())));
        assert!(request(&format!(
            "mise -C {} exec http:{BROKER} -- {BROKER} ask brief out",
            exe.parent().unwrap().display()
        )));
    }
}
