//! Single-request transport. Only generated relative endpoints are passed to gh.
//! Never include credentials, response bodies or child diagnostics in errors.
use crate::policy::{self, Fault};
use crate::{Error, Result};
use serde_json::Value;
use std::borrow::Cow;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Page {
    pub body: Value,
    pub next: bool,
}

pub trait Api {
    fn call(&mut self, path: &str, body: Option<&Value>) -> Result<Page>;
}

pub struct Gh;

impl Api for Gh {
    fn call(&mut self, path: &str, body: Option<&Value>) -> Result<Page> {
        let mut command = Command::new("gh");
        command
            .env("GH_HOST", "github.com")
            .args(["api", "--include", "--method"]);
        let response = if let Some(input) = body {
            let mut child = command
                .args(["POST", path, "--input", "-"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()?;
            let written = child
                .stdin
                .take()
                .ok_or(Error::Protocol)?
                .write_all(input.to_string().as_bytes());
            let response = child.wait_with_output()?;
            written?;
            response
        } else {
            command.args(["GET", path]).stdin(Stdio::null()).output()?
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Error::Protocol)?
            .as_secs();
        parse(
            response.status.success(),
            &response.stdout,
            &response.stderr,
            now,
        )
    }
}

pub(crate) fn parse(success: bool, stdout: &[u8], stderr: &[u8], now: u64) -> Result<Page> {
    // A reset can split a UTF-8 sequence after the status line. Read the status
    // before decoding JSON and never accept a repaired response as a success.
    let output = if success {
        Cow::Borrowed(std::str::from_utf8(stdout).map_err(|_| Error::Protocol)?)
    } else {
        String::from_utf8_lossy(stdout)
    };
    let (headers, body) = output
        .split_once("\r\n\r\n")
        .or_else(|| output.split_once("\n\n"))
        .unwrap_or((&output, ""));
    let mut status = headers
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace();
    let code = if status
        .next()
        .is_some_and(|version| version.starts_with("HTTP/"))
    {
        status
            .next()
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or(Error::Protocol)?
    } else {
        0
    };
    let fields = headers
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(':'));
    let header = |name: &str| {
        fields
            .clone()
            .find_map(|(key, value)| key.eq_ignore_ascii_case(name).then(|| value.trim()))
    };
    if !success || !(200..300).contains(&code) {
        let retry = header("retry-after");
        let exhausted = header("x-ratelimit-remaining") == Some("0");
        let hint = retry.is_some() || exhausted || body.to_ascii_lowercase().contains("rate limit");
        let message = String::from_utf8_lossy(stderr).to_ascii_lowercase();
        let network = [
            "econnreset",
            "etimedout",
            "eai_again",
            "connection reset",
            "i/o timeout",
            "timeout awaiting response headers",
            "temporary failure in name resolution",
        ]
        .iter()
        .any(|term| message.contains(term));
        let fault = policy::classify(code, hint, success, network);
        if fault == Fault::Permanent && code < 400 {
            return Err(Error::Protocol);
        }
        let seconds = |s: &str| s.parse::<u64>().map_err(|_| Error::InvalidLimit);
        let (after, reset) = if fault == Fault::Limited {
            let until = if exhausted {
                header("x-ratelimit-reset")
                    .map(seconds)
                    .transpose()?
                    .unwrap_or(0)
                    .saturating_add(1)
                    .saturating_sub(now)
            } else {
                0
            };
            (retry.map(seconds).transpose()?, until)
        } else {
            (None, 0)
        };
        return Err(Error::Api {
            code,
            fault,
            after,
            reset,
        });
    }
    let next = fields
        .filter(|(key, _)| key.eq_ignore_ascii_case("link"))
        .flat_map(|(_, value)| value.split(','))
        .any(|link| {
            link.split(';')
                .skip(1)
                .any(|part| part.trim() == "rel=\"next\"")
        });
    let body = serde_json::from_str(body).map_err(|_| Error::Protocol)?;
    Ok(Page { body, next })
}

// Follow rel=next without handing a response-controlled URL to a credentialed process.
pub fn pages(
    api: &mut impl Api,
    path: &str,
    mut visit: impl FnMut(Value) -> Result<bool>,
) -> Result<bool> {
    let mut page = 1u64;
    loop {
        let response = if page == 1 {
            api.call(path, None)?
        } else {
            api.call(&format!("{path}&page={page}"), None)?
        };
        if visit(response.body)? {
            return Ok(true);
        }
        if !response.next {
            return Ok(false);
        }
        page = page.checked_add(1).ok_or(Error::Protocol)?;
    }
}
