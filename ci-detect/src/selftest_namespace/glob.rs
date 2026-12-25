// SPDX-License-Identifier: Apache-2.0

use regex::Regex;

#[derive(Debug)]
pub struct FileMapGlob {
    pattern: String,
    wildcard: Option<(usize, Regex)>,
}

impl FileMapGlob {
    pub fn compile(pattern: &str) -> Result<Self, String> {
        Self::validate(pattern)?;

        let wildcard = if let Some(index) = pattern.find('*') {
            let mut expression = String::from(r"\A");
            let mut tail = &pattern[index..];
            while !tail.is_empty() {
                if let Some(rest) = tail.strip_prefix("**/") {
                    expression.push_str("(?:.*/)?");
                    tail = rest;
                } else if let Some(rest) = tail.strip_prefix("**") {
                    expression.push_str(".*");
                    tail = rest;
                } else if let Some(rest) = tail.strip_prefix('*') {
                    expression.push_str("[^/]*");
                    tail = rest;
                } else {
                    let end = tail.find('*').unwrap_or(tail.len());
                    expression.push_str(&regex::escape(&tail[..end]));
                    tail = &tail[end..];
                }
            }
            expression.push_str(r"\z");
            let regex = Regex::new(&expression)
                .map_err(|error| format!("cannot compile FILEMAP pattern {pattern}: {error}"))?;
            Some((index, regex))
        } else {
            None
        };
        Ok(Self {
            pattern: pattern.to_owned(),
            wildcard,
        })
    }

    pub(crate) fn validate(pattern: &str) -> Result<(), String> {
        if pattern.is_empty()
            || pattern != pattern.trim()
            || pattern.contains(['\\', '?'])
            || !pattern.bytes().all(|byte| (b' '..=b'~').contains(&byte))
            || pattern
                .split('/')
                .any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(format!("unsafe FILEMAP pattern: {pattern}"));
        }

        Ok(())
    }

    pub fn matches(&self, path: &str) -> bool {
        match &self.wildcard {
            None => path == self.pattern,
            Some((index, regex)) => path
                .strip_prefix(&self.pattern[..*index])
                .is_some_and(|suffix| regex.is_match(suffix)),
        }
    }
}

#[test]
fn filemap_globs_follow_the_managed_star_grammar() {
    let glob = FileMapGlob::compile("tools/**/test+*.cs").unwrap();
    for path in [
        "tools/test+.cs",
        "tools/a/b/test+One.cs",
        "tools/test+a\nb.cs",
    ] {
        assert!(glob.matches(path), "{path}");
    }
    for path in [
        "tools/a\nb/test+.cs",
        "Tools/test+.cs",
        "tools/test+/A.cs",
        "tools/test+.cs\n",
    ] {
        assert!(!glob.matches(path), "{path}");
    }
    assert!(
        FileMapGlob::compile("literal.cs")
            .unwrap()
            .matches("literal.cs")
    );
    for path in ["a//b", "../file.cs", "a/?", "a/é", "a/.", "/file.cs", "a/"] {
        assert_eq!(
            FileMapGlob::compile(path).unwrap_err(),
            format!("unsafe FILEMAP pattern: {path}")
        );
    }
}
