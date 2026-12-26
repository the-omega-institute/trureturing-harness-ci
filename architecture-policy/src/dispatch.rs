//! Dispatch one canonical test ID. The caller owns the checkout, authenticates
//! the inputs and validates the returned observation against its execution plan.
use crate::{Check, File, Inputs, Observation, dependencies, observe, policy, registration};
use std::path::{Path, PathBuf};

/// Each request is a new read. In particular, Tracked excludes untracked files
/// and uses the engine inventory before the registration method adds sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Query {
    Current,
    DeclaredTests,
    DeclaredD5,
    Tracked,
}

#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub checkout: &'a Path,
    pub assemblies: &'a Path,
    pub registered: &'a [File<'a>],
}

impl Context<'_> {
    fn lookup(&self, path: &str) -> PathBuf {
        self.registered
            .iter()
            .find(|f| policy::equal(f.relative_path.as_bytes(), path.as_bytes()))
            .map_or_else(|| self.checkout.join(path), |f| f.full_path.to_owned())
    }
}

#[derive(Clone, Copy)]
pub(super) enum Lookup {
    Solution,
    Functional,
    Architecture,
    Scribe,
}

impl Lookup {
    fn logical(self) -> &'static str {
        match self {
            Self::Solution => "tools/StrataLint.sln",
            Self::Functional => "tools/tests/StrataLint.Tests/StrataLint.Tests.csproj",
            Self::Architecture => {
                "tools/tests/StrataLint.ArchitectureTests/StrataLint.ArchitectureTests.csproj"
            }
            Self::Scribe => "tools/tests/StrataLint.Scribe.Tests/StrataLint.Scribe.Tests.csproj",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum FileCheck {
    Scan(Query, fn(&[File<'_>]) -> Check),
    Compare(Query, Query, fn(&[File<'_>], &[File<'_>]) -> Check),
    Direct(Lookup, fn(&Path) -> Check),
}

impl FileCheck {
    // Existing callers may supply a single immutable snapshot.
    pub(super) fn snapshot(self, i: Inputs<'_>) -> Check {
        let files = |query| match query {
            Query::Current | Query::Tracked => i.files,
            Query::DeclaredTests => i.tests,
            Query::DeclaredD5 => i.d5,
        };
        match self {
            Self::Scan(q, check) => check(files(q)),
            Self::Compare(a, b, check) => check(files(a), files(b)),
            Self::Direct(key, check) => check(match key {
                Lookup::Solution => i.solution,
                Lookup::Functional => i.functional,
                Lookup::Architecture => i.architecture,
                Lookup::Scribe => i.scribe,
            }),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error<E> {
    DuplicateId,
    Read(E),
}

enum Producer {
    Files(crate::Method),
    Registration(registration::Method),
    Assembly(dependencies::Method),
}

fn files(rows: &[(String, PathBuf)]) -> Vec<File<'_>> {
    rows.iter()
        .map(|(name, path)| File {
            relative_path: name,
            full_path: path,
        })
        .collect()
}

pub use policy::Cardinality;

/// Resolve an exact test ID across a producer table before calling any row.
pub fn resolve(keys: &[&str], id: &str) -> Cardinality {
    policy::single(&policy::matching_ids(keys, id))
}

/// Return None only for IDs outside these three method tables. A read failure
/// belongs to this invocation and must never be counted as a pass or zero hits.
pub fn execute<E>(
    id: &str,
    context: Context<'_>,
    mut enumerate: impl FnMut(Query) -> Result<Vec<(String, PathBuf)>, E>,
) -> Result<Option<Observation>, Error<E>> {
    let producers = crate::METHODS
        .into_iter()
        .map(Producer::Files)
        .chain(
            registration::METHODS
                .into_iter()
                .map(Producer::Registration),
        )
        .chain(dependencies::METHODS.into_iter().map(Producer::Assembly));
    let keys: Vec<_> = producers
        .clone()
        .map(|p| match p {
            Producer::Files(m) => m.test_id,
            Producer::Registration(m) => m.test_id,
            Producer::Assembly(m) => m.test_id,
        })
        .collect();
    let index = match resolve(&keys, id) {
        policy::Cardinality::Empty => return Ok(None),
        policy::Cardinality::Multiple => return Err(Error::DuplicateId),
        policy::Cardinality::One(index) => index,
    };
    let mut read = |q| enumerate(q).map_err(Error::Read);
    let row = match producers
        .into_iter()
        .nth(index)
        .expect("index into the same producer tables")
    {
        Producer::Files(m) => {
            let result = match m.check {
                FileCheck::Scan(q, check) => check(&files(&read(q)?)),
                FileCheck::Compare(a, b, check) => {
                    let first = read(a)?;
                    let second = read(b)?;
                    check(&files(&first), &files(&second))
                }
                FileCheck::Direct(key, check) => check(&context.lookup(key.logical())),
            };
            observe(m.class_name, m.method_name, m.test_id, result)
        }
        Producer::Registration(m) => m.execute(registration::Inputs {
            checkout: context.checkout,
            files: &files(&read(m.query)?),
            registered_sources: context.registered,
        }),
        Producer::Assembly(m) => m.execute(dependencies::Inputs {
            assemblies: context.assemblies,
            test_evidence_project: &context
                .lookup("tools/StrataLint.TestEvidence/StrataLint.TestEvidence.csproj"),
        }),
    };
    Ok(Some(row))
}
