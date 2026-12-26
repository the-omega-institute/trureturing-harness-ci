#![forbid(unsafe_code)]
use repository_contract_project::{execute, inputs};
use std::{env, process::ExitCode};
fn main() -> ExitCode {
    match execute(|| {
        let bytes = inputs::read_file(&env::current_exe()?.with_file_name("callers.json"))?;
        inputs::check(&bytes)?;
        Ok(serde_json::from_slice(&bytes)?)
    }) {
        Ok(code) => code.into(),
        Err(error) => {
            eprintln!("{error}");
            2.into()
        }
    }
}
