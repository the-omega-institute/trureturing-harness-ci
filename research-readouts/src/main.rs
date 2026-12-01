mod github;
mod input;
mod policy;
mod reading;

use input::{Result, error};
use std::io::Read;
use std::process::ExitCode;

#[derive(clap::Parser)]
#[command(
    about = "Compute issue-backed prediction scores and five-mode research readings",
    args_override_self = true
)]
struct Arguments {
    /// UTC snapshot cutoff, in YYYY-MM-DDTHH:MM:SSZ format.
    #[arg(long, value_name = "UTC")]
    as_of: String,
    /// Fetch this preregistration issue. Repeat for a batch, or supply a REST snapshot on stdin.
    #[arg(long, value_name = "NUMBER")]
    issue: Vec<u64>,
}

fn run(args: Arguments) -> Result<serde_json::Value> {
    let cutoff = args.as_of;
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
    match run(<Arguments as clap::Parser>::parse()) {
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
