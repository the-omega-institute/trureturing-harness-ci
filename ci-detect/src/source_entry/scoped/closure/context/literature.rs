//! SL-017 reads references from the current document. A malformed document
//! supplies no references, but becomes a finding when the query pass runs.
use super::super::{Finding, ledger};
use super::{DeltaRuleContext, Result, Snapshot};
use crate::{
    gid, git_release,
    literature::QueryReader,
    policy::literature::Step,
    source_entry::process,
    tower::yaml::{self, Value},
};
use regex::Regex;
use std::{collections::HashSet, sync::LazyLock};

const DOCUMENT: &str = "Library/queries.yaml";

fn field<'a>(row: &'a Value, key: &str) -> Option<&'a Value> {
    let Value::Map(fields) = row else { return None };
    fields.get(key)
}

fn string<'a>(row: &'a Value, key: &str) -> Option<&'a str> {
    let Value::Text(text) = field(row, key)? else {
        return None;
    };
    Some(text)
}

impl DeltaRuleContext<'_> {
    pub(super) fn literature_affected(&self) -> Result<bool> {
        let changes = self.delta.raw();
        if changes.contains_key(DOCUMENT) {
            return Ok(true);
        }
        let Some(file) = self.current.files.get(DOCUMENT) else {
            return Ok(false);
        };
        let Ok(root) = yaml::parse_ledger(process::strict(file.bytes())?) else {
            return Ok(false);
        };
        let Some(Value::List(queries)) = field(&root, "queries") else {
            return Ok(false);
        };
        let mut references = HashSet::new();
        for row in queries {
            if let Some(source) = string(row, "source_path") {
                references.insert(source.to_owned());
            }
            if let Some(path) = string(row, "target_gid").and_then(gid::target_path) {
                references.insert(path);
            }
        }
        Ok(changes.keys().any(|p| references.contains(p)))
    }

    pub(super) fn literature_findings(&self) -> Result<Vec<Finding>> {
        if !self.implementation_changed && !self.literature_affected()? {
            return Ok(Vec::new());
        }
        let mut queries = Queries {
            current: self.current,
            document: Value::Null,
            error: String::new(),
            tasks: HashSet::new(),
            rows: Vec::new().into_iter(),
            row: Value::Null,
            target: None,
            findings: Vec::new(),
        };
        queries.run()?;
        Ok(queries.findings)
    }
}

struct Queries<'a> {
    current: &'a Snapshot,
    document: Value,
    error: String,
    tasks: HashSet<Vec<u16>>,
    rows: std::vec::IntoIter<Value>,
    row: Value,
    target: Option<String>,
    findings: Vec<Finding>,
}

impl Queries<'_> {
    fn required(&self, key: &str) -> Result<&str> {
        string(&self.row, key).ok_or_else(|| "invalid native literature step".into())
    }

    fn message(&self, step: Step) -> Result<String> {
        use Step::*;
        let id = string(&self.row, "id").unwrap_or_default();
        Ok(match step {
            MissingDocument => "required governance document is missing".into(),
            ParseError => self.error.clone(),
            MissingList => "queries must be a list".into(),
            MissingId => "query entry needs an id".into(),
            BadId => format!("invalid or duplicate query id {id}"),
            MissingGid => format!("query {id} has noncanonical target: target_gid is missing"),
            NeedsTag => format!(
                "query {id} has noncanonical target: Evidence GID needs an explicit supported artifact kind tag"
            ),
            InvalidGid => {
                format!("query {id} has noncanonical target: target inverse is not an identity")
            }
            InvalidPath => format!("query {id} source path is not workspace-relative"),
            MissingSource => format!(
                "query {id} source path is missing: {}",
                self.required("source_path")?
            ),
            Unresolved => format!(
                "query {id} has unresolved pending case {}",
                self.required("pending_case")?
            ),
            MissingTarget => format!(
                "query {id} target GID is missing: {}",
                self.required("target_gid")?
            ),
            NoIdentifier => format!("query {id} needs DOI/arXiv or a pending case"),
            _ => return Err("invalid native literature step".into()),
        })
    }
}

impl QueryReader<String> for Queries<'_> {
    fn text(&mut self, step: Step) -> Result<Option<Vec<u16>>> {
        let value = match step {
            Step::Id => string(&self.row, "id"),
            Step::Gid => {
                let raw =
                    string(&self.row, "target_gid").ok_or("invalid native literature step")?;
                self.target = gid::target_path(raw);
                self.target.is_none().then_some(raw)
            }
            Step::Pending => string(&self.row, "pending_case"),
            Step::Arxiv => string(&self.row, "arxiv"),
            _ => return Err("invalid native literature step".into()),
        };
        Ok(value.map(|s| s.encode_utf16().collect()))
    }

    fn flag(&mut self, step: Step) -> Result<bool> {
        use Step::*;
        static DOI: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\A10\.[0-9]{4,9}/\S+\z").unwrap());
        let files = &self.current.files;
        Ok(match step {
            Document => files.contains_key(DOCUMENT),
            Parse => match yaml::parse_ledger(process::strict(files[DOCUMENT].bytes())?) {
                Ok(root) => {
                    self.document = root;
                    true
                }
                Err(error) => {
                    self.error = error;
                    false
                }
            },
            Queries => {
                let Value::Map(root) = &mut self.document else {
                    return Ok(false);
                };
                let Some(Value::List(rows)) = root.shift_remove("queries") else {
                    return Ok(false);
                };
                self.rows = rows.into_iter();
                true
            }
            Tasks => {
                self.tasks = ledger::tasks(self.current)?;
                true
            }
            Next => {
                let Some(row) = self.rows.next() else {
                    return Ok(false);
                };
                self.row = row;
                true
            }
            Target => string(&self.row, "target_gid").is_some(),
            Source => field(&self.row, "source_path").is_some(),
            Path => string(&self.row, "source_path").is_some_and(git_release::valid),
            SourceFile => files.contains_key(self.required("source_path")?),
            Known => self.tasks.contains(
                &self
                    .required("pending_case")?
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ),
            TargetFile => files.contains_key(
                self.target
                    .as_deref()
                    .ok_or("invalid native literature step")?,
            ),
            Doi => string(&self.row, "doi").is_some_and(|s| DOI.is_match(s)),
            _ => {
                self.findings
                    .push(Finding::new(DOCUMENT, &self.message(step)?, None));
                true
            }
        })
    }
}
