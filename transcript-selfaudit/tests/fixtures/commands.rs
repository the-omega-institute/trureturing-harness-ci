//! Standalone mocks for project discovery and the shell used by the withdrawal check.
use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut input = Vec::new();
    io::stdin().read_to_end(&mut input).unwrap();
    assert!(input.is_empty());
    let cwd = env::current_dir().unwrap();
    let args = env::args().collect::<Vec<_>>();
    let argv = &args[1..];
    match Path::new(&args[0]).file_name().unwrap().to_str().unwrap() {
        "git" => {
            assert_eq!(
                argv,
                ["rev-parse", "--path-format=absolute", "--git-common-dir"]
            );
            assert!(cwd.ends_with("linked checkout"));
            fs::write("called", b"git").unwrap();
            eprintln!("mock git diagnostic");
            println!("{}/primary checkout/.git", cwd.parent().unwrap().display());
            if Path::new("failure").exists() {
                return ExitCode::from(128);
            }
        }
        "bash" => {
            let path = match argv {
                [flag, script, shell, path, selected] => {
                    assert_eq!(flag, "-c");
                    assert_eq!(script, "\"$@\"");
                    assert_eq!(shell, "bash");
                    assert_eq!(selected, "project-transcripts/selected.jsonl");
                    assert_eq!(
                        Path::new(path),
                        cwd.join("artifact/trureturing-transcript-selfaudit")
                    );
                    assert!(!Path::new(path).exists());
                    path
                }
                [script, selected] => {
                    let history: serde_json::Value =
                        serde_json::from_str(include_str!("history.json")).unwrap();
                    let sources = &history["sources"];
                    let digest = match script.as_str() {
                        "tools/scripts/agent/selfaudit.sh" => {
                            assert_eq!(sources["legacy"]["member"], script.as_str());
                            &sources["legacy"]["member_sha256"]
                        }
                        "tools-282-selfaudit.sh" => &sources["predecessor"]["sha256"],
                        _ => panic!("unexpected script path {script}"),
                    };
                    assert_eq!(selected, "project-transcripts/selected.jsonl");
                    assert_eq!(
                        fs::read(selected).unwrap(),
                        fs::read("primary.input").unwrap()
                    );
                    if let Ok(metadata) = fs::symlink_metadata(script) {
                        let marker = format!("fixture\0selfaudit {}\n", digest.as_str().unwrap());
                        if !metadata.is_file() || fs::read(script).unwrap() != marker.as_bytes() {
                            eprintln!("bash: {script}: invalid selfaudit fixture");
                            return ExitCode::from(126);
                        }
                        let selected = &history["selected"];
                        print!("{}", selected["stdout"].as_str().unwrap());
                        eprint!("{}", selected["stderr"].as_str().unwrap());
                        return ExitCode::from(
                            u8::try_from(selected["exit"].as_u64().unwrap()).unwrap(),
                        );
                    }
                    script
                }
                _ => panic!("unexpected shell arguments {argv:?}"),
            };
            eprintln!("bash: {path}: No such file or directory");
            return ExitCode::from(127);
        }
        other => panic!("unexpected command {other}"),
    }
    ExitCode::SUCCESS
}
