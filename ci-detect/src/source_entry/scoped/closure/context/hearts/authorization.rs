use crate::policy;
use regex::Regex;
use std::sync::LazyLock;

pub(super) const PATH: &str = "D5/X_Frontier/HeartsAuthorizations.md";
pub(super) const HEADER: &str = concat!(
    "# Hearts Authorizations\n\n",
    "| date | authorization | statement | statement-sha256 |\n",
    "|---|---|---|---|\n"
);

// DateOnly.TryParseExact with the invariant Gregorian calendar and yyyy-MM-dd.
fn valid_date(text: &str) -> bool {
    let mut parts = text.split('-');
    let mut part = |width| {
        parts
            .next()
            .filter(|p| policy::gid_digits(p.as_bytes(), width))?
            .parse::<u32>()
            .ok()
    };
    let (Some(year), Some(month), Some(day)) = (part(4), part(2), part(2)) else {
        return false;
    };
    parts.next().is_none() && policy::frozen::authorization_date(year, month, day)
}

pub(super) fn check(text: &str) -> Result<(), &'static str> {
    static NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)+\z").unwrap()
    });
    let Some(rows) = text.strip_prefix(HEADER).filter(|_| text.ends_with('\n')) else {
        return Err("Hearts authorization ledger has a noncanonical header or ending.");
    };
    for row in rows.split_terminator('\n') {
        let fields: Vec<_> = row.split('|').collect();
        let ["", date, auth, name, sha, ""] = fields.as_slice() else {
            return Err("Hearts authorization ledger row must have exactly four columns.");
        };
        let [date, auth, name, sha] = [date, auth, name, sha].map(|s| s.trim());
        if row != format!("| {date} | {auth} | {name} | {sha} |") {
            return Err("Hearts authorization ledger row is not canonical.");
        }
        if !valid_date(date) {
            return Err("Hearts authorization ledger date must be YYYY-MM-DD.");
        }
        if auth.is_empty() {
            return Err("Hearts authorization ledger authorization must not be empty.");
        }
        if !NAME.is_match(name) {
            return Err("Hearts authorization ledger statement must be fully qualified.");
        }
        if !policy::release_hex(sha.as_bytes(), true) {
            return Err("Hearts authorization ledger statement-sha256 is malformed.");
        }
    }
    Ok(())
}
