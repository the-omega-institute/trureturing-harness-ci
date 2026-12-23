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
                    assert!(matches!(
                        script.as_str(),
                        "tools/scripts/agent/selfaudit.sh" | "tools-282-selfaudit.sh"
                    ));
                    assert_eq!(selected, "project-transcripts/selected.jsonl");
                    assert_eq!(
                        fs::read(selected).unwrap(),
                        fs::read("primary.input").unwrap()
                    );
                    if !Path::new("script-withdrawn").exists() {
                        println!(
                            "bash_calls=4 viol_i_amp_no_wait=1 legal_amp_with_wait=0 viol_ii_foreground_long=1 viol_iii_extra_wait_channel=1"
                        );
                        eprintln!(
                            "[ii  #0] make test\n[i   #1] printf done &\n[iii-a #0] TaskOutput block=true"
                        );
                        return ExitCode::SUCCESS;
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
