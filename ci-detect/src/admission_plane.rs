//! SL-029 classifies an ordered projection before full FILEMAP validation.
use crate::policy;
use regex::Regex;
use serde::Deserialize;

pub(crate) mod manifest;

// Same wildcard language as the FILEMAP producer's entry::Pattern (#451).
// At this stage only exclusions must be safe repository patterns.
pub(crate) struct Pattern {
    text: String,
    wildcard: Option<(usize, Regex)>,
}

impl Pattern {
    pub(crate) fn parse(s: &str, strict: bool) -> Result<Self, String> {
        if s.contains('?')
            || strict
                && (s.trim() != s
                    || s.bytes().any(|b| !(b' '..=b'~').contains(&b) || b == b'\\')
                    || s.split('/').any(|part| matches!(part, "" | "." | "..")))
        {
            return Err(format!("unsafe FILEMAP pattern: {s}"));
        }
        let wildcard = if let Some(offset) = s.find('*') {
            let mut parts = s[offset..].chars().peekable();
            let mut expression = String::from(r"\A");
            while let Some(ch) = parts.next() {
                if ch != '*' {
                    expression.push_str(&regex::escape(&ch.to_string()));
                } else if parts.next_if_eq(&'*').is_none() {
                    expression.push_str("[^/]*");
                } else if parts.next_if_eq(&'/').is_some() {
                    expression.push_str("(?:.*/)?");
                } else {
                    expression.push_str(".*");
                }
            }
            expression.push_str(r"\z");
            Some((offset, Regex::new(&expression).map_err(|e| e.to_string())?))
        } else {
            None
        };
        Ok(Self {
            text: s.into(),
            wildcard,
        })
    }
    pub(crate) fn matches(&self, s: &str) -> bool {
        match &self.wildcard {
            Some((offset, re)) => s
                .strip_prefix(&self.text[..*offset])
                .is_some_and(|suffix| re.is_match(suffix)),
            None => self.text == s,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Row {
    pub(crate) pattern: String,
    pub(crate) judge: bool,
    pub(crate) exclude: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Endpoint {
    pub(crate) path: String,
    pub(crate) current: bool,
    pub(crate) protected: bool,
    pub(crate) policy: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub(crate) candidate: Vec<Row>,
    pub(crate) baseline: Option<Vec<Row>>,
    pub(crate) endpoints: Vec<Endpoint>,
}

struct Rule {
    pattern: Pattern,
    judge: bool,
    exclude: Vec<Pattern>,
}

impl Rule {
    fn matches(&self, path: &str) -> bool {
        self.pattern.matches(path) && !self.exclude.iter().any(|pattern| pattern.matches(path))
    }
}

fn compile(rows: Vec<Row>, strict: bool) -> Result<Vec<Rule>, String> {
    rows.into_iter()
        .map(|row| {
            Ok(Rule {
                pattern: Pattern::parse(&row.pattern, strict)?,
                judge: row.judge,
                exclude: row
                    .exclude
                    .iter()
                    .map(|s| Pattern::parse(s, true))
                    .collect::<Result<_, _>>()?,
            })
        })
        .collect()
}

// Return the classification, or the first failing endpoint and its exact match count.
pub(crate) fn evaluate(request: Request) -> Result<[u32; 3], String> {
    let current = compile(request.candidate, false)?;
    let protected = request
        .baseline
        .map(|rows| compile(rows, false))
        .transpose()?;
    let mut state = 0;
    for (i, endpoint) in request.endpoints.iter().enumerate() {
        let rules = if policy::plane_use_protected(endpoint.current, endpoint.protected) {
            protected.as_ref().ok_or("missing protected FILEMAP")?
        } else {
            &current
        };
        let mut matches = rules.iter().filter(|r| r.matches(&endpoint.path));
        let first = matches.next();
        let count = usize::from(first.is_some()) + matches.count();
        state = policy::plane_step(
            state,
            count,
            endpoint.policy,
            first.is_some_and(|r| r.judge),
        );
        if state >= 4 {
            return Ok([
                state,
                u32::try_from(i).map_err(|e| e.to_string())?,
                u32::try_from(count).map_err(|e| e.to_string())?,
            ]);
        }
    }
    Ok([state, 0, 0])
}

/// # Safety
/// The caller provides an immutable UTF-8 request of len bytes and a disjoint
/// writable array of three aligned u32 values for the result.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_admission_plane_v1(
    data: *const u8,
    len: i32,
    output: *mut u32,
) -> i32 {
    if data.is_null() || len <= 0 || output.is_null() || !output.is_aligned() {
        return -1;
    }
    let bytes = unsafe { std::slice::from_raw_parts(data, len as usize) };
    std::panic::catch_unwind(|| {
        let Ok(input) = serde_json::from_slice(bytes) else {
            return -1;
        };
        let Ok(result) = evaluate(input) else {
            return -1;
        };
        unsafe {
            std::ptr::copy_nonoverlapping(result.as_ptr(), output, result.len());
        }
        0
    })
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rule(pattern: &str, judge: bool) -> Row {
        Row {
            pattern: pattern.to_owned(),
            judge,
            exclude: vec![],
        }
    }
    fn endpoint(path: &str, current: bool, protected: bool) -> Endpoint {
        Endpoint {
            path: path.to_owned(),
            current,
            protected,
            policy: false,
        }
    }
    #[test]
    fn candidate_overrides_baseline_except_for_confirmed_deletions() {
        for (current, old, expected) in [
            (true, true, 2),
            (false, true, 1),
            (false, false, 2),
            (true, false, 2),
        ] {
            let input = Request {
                candidate: vec![rule("a/**/b", false)],
                baseline: Some(vec![rule("a/*", true)]),
                endpoints: vec![endpoint("a/b", current, old)],
            };
            assert_eq!(evaluate(input).unwrap(), [expected, 0, 0]);
        }
    }
    #[test]
    fn exclusions_and_failed_cardinality_precede_later_policy_errors() {
        let mut general = rule("docs/**", false);
        general.exclude.push("docs/private/*".to_owned());
        let mut policy = endpoint("Meta/FILEMAP.toml", true, true);
        policy.policy = true;
        let mut input = Request {
            candidate: vec![
                general,
                rule("docs/private/*", true),
                rule("Meta/FILEMAP.toml", false),
            ],
            baseline: None,
            endpoints: vec![
                endpoint("docs/public/a", true, false),
                endpoint("docs/private/b", true, false),
            ],
        };
        let prepared = || Request {
            candidate: vec![rule("**", true), rule("docs/*", false)],
            baseline: None,
            endpoints: vec![
                endpoint("plain", true, false),
                endpoint("docs/a", true, false),
            ],
        };
        assert_eq!(evaluate(prepared()).unwrap(), [4, 1, 2]);
        input.endpoints.push(endpoint("missing", true, false));
        input.endpoints.push(policy);
        assert_eq!(evaluate(input).unwrap(), [4, 2, 0]);
    }
    #[test]
    fn mixed_and_misassigned_policy_are_distinct() {
        let data=br#"{"candidate":[{"pattern":"**","judge":false,"exclude":["judge"]},{"pattern":"judge","judge":true,"exclude":[]}],"baseline":null,"endpoints":[{"path":"judge","current":true,"protected":false,"policy":true},{"path":"article","current":true,"protected":true,"policy":false}]}"#;
        let mut result = [0u32; 3];
        assert_eq!(
            unsafe {
                trureturing_admission_plane_v1(
                    data.as_ptr(),
                    data.len() as i32,
                    result.as_mut_ptr(),
                )
            },
            0
        );
        assert_eq!(result, [3, 0, 0]);
        let mut input: Request = serde_json::from_slice(data).unwrap();
        input.endpoints[1].policy = true;
        assert_eq!(evaluate(input).unwrap(), [5, 1, 1]);
    }
    #[test]
    fn pattern_validation_is_projection_specific() {
        assert!(Pattern::parse("a/../b", false).is_ok());
        assert!(Pattern::parse("a/../b", true).is_err());
        assert!(Pattern::parse("a/?", false).is_err());
        assert!(!Pattern::parse("a/*.md", false).unwrap().matches("a/b/x.md"));
        assert!(
            Pattern::parse("a/**/*.md", false)
                .unwrap()
                .matches("a/b/x.md")
        );
        assert!(
            Pattern::parse("a/**/*.md", false)
                .unwrap()
                .matches("a/x.md")
        );
    }
}
