mod policy;
use regex::bytes::Regex;
use std::os::unix::fs::MetadataExt;
use std::path::Component;
use std::{
    collections::BTreeSet,
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};
use tempfile::tempdir_in;
const JIS: &str = "https://cs.uwaterloo.ca/journals/JIS";
const INTEGERS: &str = "https://math.colgate.edu/~integers";

struct Volume {
    jis: bool,
    number: String,
    tag: String,
}
impl Volume {
    fn index(&self) -> (String, String) {
        if self.jis {
            let name = format!("vol{}.html", self.number);
            (format!("{JIS}/{name}"), name)
        } else {
            (
                format!("{INTEGERS}/vol{}.html", self.number),
                format!("int{}.html", self.number),
            )
        }
    }
    fn papers(&self, page: &[u8]) -> BTreeSet<String> {
        let pattern = if self.jis {
            format!(r"VOL{}/[A-Za-z0-9]+/[A-Za-z0-9]+\.html", self.number)
        } else {
            r"https://math\.colgate\.edu/~integers/[a-z]+[0-9]+/[a-z]+[0-9]+\.pdf".into()
        };
        let links = Regex::new(&pattern).expect("decimal volume and fixed ASCII grammar");
        links
            .find_iter(page)
            .map(|found| {
                let path = std::str::from_utf8(found.as_bytes()).expect("ASCII path");
                if self.jis {
                    format!("{}.pdf", path.strip_suffix(".html").unwrap())
                } else {
                    path.to_owned()
                }
            })
            .collect()
    }
    fn paper(&self, path: &str) -> (String, String) {
        let stem = path.strip_suffix(".pdf").unwrap();
        let (url, basename) = if self.jis {
            (format!("{JIS}/{path}"), stem.replace('/', "_"))
        } else {
            (path.to_owned(), stem.rsplit('/').next().unwrap().to_owned())
        };
        (url, format!("{}_{basename}.txt", self.tag))
    }
}

fn command_exists(name: &str) -> bool {
    env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|d| {
        fs::metadata(d.join(name)).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

fn download(url: &str, path: &Path, timeout: &str) -> io::Result<bool> {
    Ok(Command::new("curl")
        .args(["-sL", "--max-time", timeout, url, "-o"])
        .arg(path)
        .status()?
        .success())
}

fn unfinished(target: &Path) -> bool {
    let metadata = fs::metadata(target).ok();
    policy::needs_extraction(metadata.is_some(), metadata.map_or(0, |m| m.len()))
}

fn extract(volume: &Volume, dir: &Path, path: &str) -> io::Result<()> {
    let (url, name) = volume.paper(path);
    let target = dir.join(name);
    if !unfinished(&target) {
        return Ok(());
    }
    let staging = tempdir_in(dir)?;
    let pdf = staging.path().join("paper.pdf");
    let transferred = download(&url, &pdf, "90")?;
    if !transferred {
        return Ok(());
    }
    let text = staging.path().join("paper.txt");
    let converted = Command::new("pdftotext")
        .arg(&pdf)
        .arg(&text)
        .stderr(Stdio::null())
        .status()?
        .success();
    if policy::publish_text(transferred, converted) && unfinished(&target) {
        fs::rename(text, target)?;
    }
    Ok(())
}

fn fetch(volume: &Volume, dir: &Path) -> io::Result<u8> {
    let (url, name) = volume.index();
    let staging = tempdir_in(dir)?;
    let index = staging.path().join("index.html");
    if !download(&url, &index, "120")? {
        eprintln!("cannot fetch {url}");
        return Ok(2);
    }
    let papers = volume.papers(&fs::read(&index)?);
    fs::rename(index, dir.join(name))?;
    let listing = staging.path().join("papers.paths");
    let mut manifest = fs::File::create(&listing)?;
    for path in &papers {
        writeln!(manifest, "{path}")?;
    }
    drop(manifest);
    fs::rename(listing, dir.join(format!("{}.paths", volume.tag)))?;
    if papers.is_empty() {
        return Ok(1);
    }
    for path in &papers {
        extract(volume, dir, path)?;
    }
    let prefix = format!("{}_", volume.tag);
    let mut count = 0;
    for file in fs::read_dir(dir)? {
        let name = file?.file_name();
        let text = name.to_string_lossy();
        if text.starts_with(&prefix) && text.ends_with(".txt") {
            count += 1;
        }
    }
    println!("extracted={count} directory={}", dir.display());
    Ok(0)
}

// The shell operator reports its logical working directory, including symlink names.
fn logical_directory(requested: &Path) -> io::Result<PathBuf> {
    let current = env::current_dir()?;
    let current_meta = fs::metadata(&current)?;
    let base = env::var_os("PWD")
        .map(PathBuf::from)
        .filter(|dir| {
            dir.is_absolute()
                && fs::metadata(dir).is_ok_and(|meta| {
                    (meta.dev(), meta.ino()) == (current_meta.dev(), current_meta.ino())
                })
        })
        .unwrap_or(current);
    let mut result = PathBuf::new();
    for element in base.join(requested).components() {
        match element {
            Component::ParentDir => {
                result.pop();
            }
            Component::CurDir => {}
            entry => result.push(entry.as_os_str()),
        }
    }
    Ok(result)
}

fn run(argv: &[OsString]) -> Result<u8, String> {
    if argv.len() < 2 {
        return Err("usage: fetch-journal.sh <jis|integers> <volume> [output-directory]".into());
    }
    let number = argv[1].to_string_lossy();
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("volume must be a positive integer, got: {number}"));
    }
    for tool in ["curl", "pdftotext"] {
        if !command_exists(tool) {
            return Err(format!("required tool not found on PATH: {tool}"));
        }
    }
    let requested = argv
        .get(2)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    fs::create_dir_all(&requested).map_err(|e| e.to_string())?;
    let dir = logical_directory(&requested).map_err(|e| e.to_string())?;
    let name = argv[0].to_string_lossy();
    let jis = match name.as_ref() {
        "jis" => true,
        "integers" => false,
        other => {
            return Err(format!(
                "unknown journal: {other} (expected jis or integers)"
            ));
        }
    };
    let tag = format!("{}{number}", if jis { "JIS" } else { "INTEGERS" });
    fetch(
        &Volume {
            jis,
            number: number.into_owned(),
            tag,
        },
        &dir,
    )
    .map_err(|e| e.to_string())
}
fn main() -> ExitCode {
    match run(&env::args_os().skip(1).collect::<Vec<_>>()) {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorted_distinct_jis_links_retain_the_volume_and_author_in_output_names() {
        let v = Volume {
            jis: true,
            number: "27".into(),
            tag: "JIS27".into(),
        };
        let links=v.papers(b"VOL27/Tenner/tenner12.html VOL27/Harris/h2.html VOL28/Tenner/tenner12.html VOL27/Tenner/tenner12.html VOL27/H/a-b.html");
        assert_eq!(
            links.into_iter().collect::<Vec<_>>(),
            ["VOL27/Harris/h2.pdf", "VOL27/Tenner/tenner12.pdf"]
        );
        assert_eq!(
            v.paper("VOL27/Tenner/tenner12.pdf").1,
            "JIS27_VOL27_Tenner_tenner12.txt"
        );
    }

    #[test]
    fn integers_volume_uses_absolute_pdf_links_and_original_names() {
        let v = Volume {
            jis: false,
            number: "24".into(),
            tag: "INTEGERS24".into(),
        };
        let links=v.papers(b"y81/y81.pdf https://math.colgate.edu/~integers/y104/y104.pdf https://math.colgate.edu/~integers/y81/y81.pdf");
        assert_eq!(links.len(), 2);
        assert_eq!(v.paper(links.first().unwrap()).1, "INTEGERS24_y104.txt");
        assert_eq!(v.index().1, "int24.html");
    }

    #[test]
    fn missing_or_empty_text_can_be_retried_and_a_failed_conversion_never_publishes() {
        assert!(policy::needs_extraction(false, 0));
        assert!(policy::needs_extraction(true, 0));
        assert!(!policy::needs_extraction(true, 1));
        for transport in [false, true] {
            for extractor in [false, true] {
                assert_eq!(
                    policy::publish_text(transport, extractor),
                    transport && extractor
                );
            }
        }
    }
}
