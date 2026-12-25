//! The documented StrataLint manifest route, with native policy, inventory and rendering.
mod decision;
mod input;
mod policy;
mod repository;
mod semantic;

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::Path;

use decision::Preflight;
use policy::Policy;
use semantic::{Coordinate, Manifest};

const USAGE: &str = "USAGE: StrataLint route MANIFEST|-\n";
type RouteResult<T> = Result<T, String>;

pub fn run(arguments: &[OsString]) -> i32 {
    let [argument] = arguments else {
        eprint!("{USAGE}");
        return 2;
    };
    let result = std::env::current_dir()
        .map_err(|error| format!("INFRASTRUCTURE_FAILURE {error}"))
        .and_then(|root| {
            route(
                &root,
                argument.to_str(),
                io::stdin().lock(),
                &repository::git,
            )
        });
    match result {
        Ok(output) => match io::stdout().lock().write_all(&output) {
            Ok(()) => 0,
            Err(error) => {
                eprintln!("INFRASTRUCTURE_FAILURE {error}");
                2
            }
        },
        Err(error) => {
            eprintln!("{error}");
            2
        }
    }
}

fn route(
    root: &Path,
    argument: Option<&str>,
    mut stdin: impl Read,
    git: &impl Fn(&Path, &[&str]) -> RouteResult<Vec<u8>>,
) -> RouteResult<Vec<u8>> {
    let infrastructure = |message| format!("INFRASTRUCTURE_FAILURE {message}");
    let policy = Policy::load(root).map_err(infrastructure)?;
    let bytes = match argument {
        Some("-") => {
            let mut bytes = Vec::new();
            stdin
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            Ok(bytes)
        }
        Some(path) if repository::relative(path) => repository::read_file(root, path),
        _ => Err("manifest path must be repository-relative".into()),
    }
    .map_err(infrastructure)?;
    let manifest = Manifest::parse(&bytes).map_err(infrastructure)?;
    let coordinate = Coordinate::route(&policy, &manifest)?;
    // Other planes do not read the index or consult the old release pin.
    let structural = coordinate.structural_stem();
    let pin_present = structural.is_some() && root.join(repository::PIN).is_file();
    let archive = match decision::preflight(structural.is_some(), pin_present) {
        Preflight::Skip => return coordinate.render(&manifest).map_err(infrastructure),
        Preflight::Worktree => false,
        Preflight::WorktreeAndArchive => true,
    };
    let paths = repository::inventory(root, &policy, archive, git).map_err(infrastructure)?;
    if let Some(failure) = repository::capacity(&paths, &policy, &coordinate, structural.unwrap()) {
        return Err(format!("SL-003 route: {failure}"));
    }
    coordinate.render(&manifest).map_err(infrastructure)
}

#[cfg(test)]
mod tests;
