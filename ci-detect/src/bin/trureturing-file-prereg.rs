use serde_json::Value;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use trureturing_ci_detect::policy::{FilingAction, filing_action};

type Result<T> = std::result::Result<T, Failure>;
#[derive(Debug)]
struct Failure(u8, String);

fn brief(code: u8, message: impl AsRef<str>) -> Failure {
    Failure(code, format!("BRIEF_ERROR {}", message.as_ref()))
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self(16, format!("BRIEF_IO_ERROR {error}"))
    }
}

fn text(path: &Path) -> Result<String> {
    if !path.is_file() {
        return Err(brief(11, format!("missing input: {}", path.display())));
    }
    let bytes = fs::read(path)?;
    String::from_utf8(bytes)
        .map(|value| value.replace("\r\n", "\n").replace('\r', "\n"))
        .map_err(|error| {
            Failure(
                13,
                format!("BRIEF_INVALID_INPUT UnicodeDecodeError: {error}"),
            )
        })
}

fn name(value: &str) -> Result<()> {
    let bytes = value.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        || !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(b))
    {
        return Err(brief(13, format!("invalid name: {value}")));
    }
    Ok(())
}

fn positive(value: &str) -> bool {
    value
        .as_bytes()
        .first()
        .is_some_and(|b| (b'1'..=b'9').contains(b))
        && value.bytes().all(|b| b.is_ascii_digit())
}

struct Table(Vec<(String, String)>);
impl Table {
    fn read(path: &Path, numbers: bool) -> Result<Self> {
        let mut rows = Self(Vec::new());
        for line in text(path)?
            .split([
                '\n', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{0085}', '\u{2028}', '\u{2029}',
            ])
            .filter(|s| !s.is_empty())
        {
            let Some((key, value)) = line.split_once('\t').filter(|(k, v)| {
                !k.is_empty() && !v.is_empty() && !v.contains('\t') && rows.get(k).is_none()
            }) else {
                return Err(brief(
                    13,
                    format!("invalid or repeated TSV row: {}", path.display()),
                ));
            };
            if numbers {
                if !positive(value) {
                    return Err(brief(
                        13,
                        format!("invalid issue number: {}", path.display()),
                    ));
                }
                name(key)?;
            }
            rows.0.push((key.to_owned(), value.to_owned()));
        }
        Ok(rows)
    }
    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(candidate, _)| candidate == key)
            .map(|(_, v)| v.as_str())
    }
    fn save(&self, lock: &Path, path: &Path) -> Result<()> {
        let tmp = lock.join("issues.tsv.tmp");
        let mut output = fs::File::create(&tmp)?;
        for (key, number) in &self.0 {
            writeln!(output, "{key}\t{number}")?;
        }
        drop(output);
        fs::rename(tmp, path)?;
        Ok(())
    }
}

fn validate(body: &str) -> Result<()> {
    if body.trim().is_empty() {
        return Err(brief(13, "empty preregistration body"));
    }
    for token in ["LEAN_BLOCK", "COMPILE_LINE", "SHA_"] {
        if body.contains(token) {
            return Err(brief(
                13,
                format!("unexpanded preregistration placeholder: {token}"),
            ));
        }
    }
    let bytes = body.as_bytes();
    for (i, &c) in bytes.iter().enumerate() {
        if c != b'`' || (i > 0 && bytes[i - 1] == b'`') {
            continue;
        }
        let next = bytes[i + 1..]
            .iter()
            .position(|b| !matches!(b, b' ' | b'\t'))
            .map(|off| i + 1 + off);
        if let Some(end) = next
            && bytes[end] == b'`'
            && bytes.get(end + 1) != Some(&b'`')
        {
            return Err(brief(13, "empty backtick pair in preregistration body"));
        }
    }
    Ok(())
}

struct Request {
    key: String,
    title: String,
    path: PathBuf,
    body: String,
}
fn requests(args: &[String], pending: &Path) -> Result<Vec<Request>> {
    let titles = Table::read(&pending.join("post/titles.tsv"), false)?;
    let mut keys = HashSet::new();
    let mut used = HashSet::new();
    let mut result = Vec::new();
    for arg in args {
        let (key, draft) = arg
            .split_once(':')
            .filter(|(_, d)| !d.contains(':'))
            .ok_or_else(|| brief(10, "expected KEY:DRAFT"))?;
        name(key)?;
        name(draft)?;
        if !keys.insert(key) {
            return Err(brief(14, format!("repeated key: {key}")));
        }
        let filename = format!("prereg-{draft}.md");
        let path = pending.join(&filename);
        let body = text(&path)?;
        validate(&body)?;
        let title = titles
            .get(&filename)
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| brief(11, format!("missing title: {draft}")))?;
        if !used.insert(title) {
            return Err(brief(14, format!("duplicate requested title: {title}")));
        }
        result.push(Request {
            key: key.to_owned(),
            title: title.to_owned(),
            path,
            body,
        });
    }
    Ok(result)
}

struct Lock(PathBuf);
impl Lock {
    fn acquire(path: PathBuf) -> Result<Self> {
        fs::create_dir(&path).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                brief(
                    14,
                    format!("preregistration filing already locked: {}", path.display()),
                )
            } else {
                e.into()
            }
        })?;
        Ok(Self(path))
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        for name in ["body.md", "issues.tsv.tmp"] {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}
fn remote() -> Result<String> {
    let root = env::var_os("TRURETURING_RESEARCH_REPOSITORY")
        .map(PathBuf::from)
        .unwrap_or(env::current_dir()?);
    let out = Command::new("git")
        .args(["remote", "get-url", "origin"])
        .current_dir(root)
        .output()?;
    if !out.status.success() {
        return Err(Failure(
            16,
            format!(
                "BRIEF_IO_ERROR git remote get-url origin: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ));
    }
    let url = String::from_utf8_lossy(&out.stdout);
    let repo = url.trim().trim_end_matches(".git");
    Ok(repo
        .rsplit_once("github.com/")
        .or_else(|| repo.rsplit_once("github.com:"))
        .map_or(repo, |(_, v)| v)
        .to_owned())
}
fn duplicate(repo: &str, request: &Request) -> Result<bool> {
    let out = Command::new("gh")
        .args([
            "issue",
            "list",
            "-R",
            repo,
            "--state",
            "all",
            "--search",
            &format!("{} in:title", request.title),
            "--limit",
            "1000",
            "--json",
            "number,title",
        ])
        .output()?;
    if !out.status.success() {
        return Err(brief(
            16,
            format!("preregistration duplicate search failed: {}", request.key),
        ));
    }
    let value: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| Failure(13, format!("BRIEF_INVALID_INPUT JSONDecodeError: {e}")))?;
    value
        .as_array()
        .map(|hits| !hits.is_empty())
        .ok_or_else(|| brief(13, "invalid issue search response"))
}
fn create(repo: &str, request: &Request, lock: &Path) -> Result<String> {
    let snapshot = lock.join("body.md");
    fs::write(&snapshot, &request.body)?;
    let out = Command::new("gh")
        .args([
            "issue",
            "create",
            "-R",
            repo,
            "--title",
            &request.title,
            "--body-file",
        ])
        .arg(snapshot)
        .output()?;
    if !out.status.success() {
        return Err(brief(
            16,
            format!("preregistration create failed: {}", request.key),
        ));
    }
    let prefix = format!("https://github.com/{repo}/issues/");
    let stdout = String::from_utf8_lossy(&out.stdout);
    stdout
        .trim()
        .strip_prefix(&prefix)
        .filter(|n| positive(n))
        .map(str::to_owned)
        .ok_or_else(|| {
            brief(
                16,
                format!(
                    "unexpected created issue URL; reconcile before retry: {}",
                    request.key
                ),
            )
        })
}
fn require_tools() -> Result<()> {
    let path = env::var_os("PATH").unwrap_or_default();
    for tool in ["git", "gh"] {
        let installed = env::split_paths(&path).any(|directory| {
            directory
                .join(tool)
                .metadata()
                .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
        });
        if !installed {
            return Err(brief(12, format!("missing tool: {tool}")));
        }
    }
    Ok(())
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a.starts_with("--invalid")) {
        return Err(brief(10, "invalid arguments; see module usage"));
    }
    require_tools()?;
    let scratch = env::var_os("OP_SCRATCH")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| brief(11, "OP_SCRATCH required"))?;
    if !Path::new(&scratch).is_dir() {
        return Err(brief(
            11,
            format!(
                "scratch directory missing: {}",
                Path::new(&scratch).display()
            ),
        ));
    }
    if let Ok(prefix) = env::var("OP_NAME_PREFIX")
        && !prefix.is_empty()
    {
        name(&prefix)?;
    }
    let repo = remote()?;
    let pending = env::var_os("OP_PENDING")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .ok_or_else(|| brief(11, "OP_PENDING must name an existing directory"))?
        .canonicalize()?;
    let requests = requests(&args, &pending)?;
    let post = pending.join("post");
    let lock = Lock::acquire(post.join("issues.lock"))?;
    let path = post.join("issues.tsv");
    let mut mapping = if path.exists() {
        Table::read(&path, true)?
    } else {
        Table(Vec::new())
    };
    for request in &requests {
        if mapping.get(&request.key).is_none() && duplicate(&repo, request)? {
            return Err(brief(
                14,
                format!("duplicate title search hit: {}", request.key),
            ));
        }
    }
    for request in requests {
        let mapped = mapping.get(&request.key);
        let same = mapped.is_some() || text(&request.path)? == request.body;
        match filing_action(mapped.is_some(), same) {
            FilingAction::Keep => println!(
                "PREREG_EXISTING {} {}",
                request.key,
                mapped.expect("mapped request selected")
            ),
            FilingAction::Changed => {
                return Err(brief(
                    14,
                    format!("draft changed while filing: {}", request.key),
                ));
            }
            FilingAction::Create => {
                let number = create(&repo, &request, &lock.0)?;
                mapping.0.push((request.key.clone(), number.clone()));
                mapping.save(&lock.0, &path)?;
                println!("PREREG_FILED {} {number}", request.key);
                io::stdout().flush()?;
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure(code, message)) => {
            eprintln!("{message}");
            ExitCode::from(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_an_empty_inline_span_without_rejecting_code_fences() {
        for v in ["``", "` \t`", "surrounding `  ` text"] {
            assert!(validate(v).is_err());
        }
        for v in [
            "```lean\nexample : True := trivial\n```",
            "two `valid` spans",
            "Unicode αβ",
        ] {
            assert!(validate(v).is_ok());
        }
    }
    #[test]
    fn owns_its_lock_and_preserves_prior_map() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("issues.lock");
        let first = Lock::acquire(p.clone()).unwrap();
        assert!(matches!(Lock::acquire(p.clone()), Err(Failure(14, _))));
        let table = Table(vec![
            ("first".into(), "13".into()),
            ("next".into(), "45".into()),
        ]);
        let destination = dir.path().join("issues.tsv");
        table.save(&first.0, &destination).unwrap();
        drop(first);
        assert!(!p.exists());
        assert_eq!(text(&destination).unwrap(), "first\t13\nnext\t45\n");
    }
}
