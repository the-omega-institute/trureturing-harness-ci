mod github;
mod input;
mod policy;
mod reading;
mod section_context;

use input::{Result, error};
use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(clap::Parser)]
#[command(
    about = "Compute issue-backed prediction scores and five-mode research readings",
    args_override_self = true,
    subcommand_negates_reqs = true,
    args_conflicts_with_subcommands = true
)]
struct Arguments {
    /// UTC snapshot cutoff, in YYYY-MM-DDTHH:MM:SSZ format.
    #[arg(long, value_name = "UTC", required = true)]
    as_of: Option<String>,
    /// Fetch this preregistration issue. Repeat for a batch, or supply a REST snapshot on stdin.
    #[arg(long, value_name = "NUMBER")]
    issue: Vec<u64>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Print the original source passage between a section heading and its theorem.
    SectionContext { source: PathBuf, theorem: String },
}

fn run(args: Arguments) -> Result<serde_json::Value> {
    let cutoff = args.as_of.expect("the default command requires --as-of");
    let mut numbers = args.issue;
    if numbers.is_empty() {
        match std::env::var("READOUT_ISSUES") {
            Ok(list) => {
                for number in list.split_ascii_whitespace() {
                    numbers.push(
                        number
                            .parse()
                            .map_err(|_| error("ISSUE_IDENTITY", number))?,
                    );
                }
            }
            Err(std::env::VarError::NotPresent) => {}
            Err(err) => return Err(error("ISSUE_IDENTITY", err)),
        }
    }
    let batch = if numbers.is_empty() {
        let mut input = String::new();
        std::io::stdin()
            .read_to_string(&mut input)
            .map_err(|e| error("INPUT", e))?;
        input::decode(&input)?
    } else {
        github::load(&numbers)?
    };
    reading::recompute(&batch, &cutoff)
}
fn main() -> ExitCode {
    let mut args = <Arguments as clap::Parser>::parse();
    if let Some(Command::SectionContext { source, theorem }) = args.command.take() {
        return match section_context::print(&source, &theorem) {
            Ok(()) => ExitCode::SUCCESS,
            Err((code, message)) => {
                eprintln!("{message}");
                ExitCode::from(code)
            }
        };
    }
    match run(args) {
        Ok(result) => {
            println!("{result}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("READOUT {error}");
            ExitCode::from(2)
        }
    }
}
