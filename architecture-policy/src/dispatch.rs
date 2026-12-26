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

#[derive(Clone, Copy)]
pub enum Producer {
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

/// One entry for each original fact. Selection order belongs to the runner.
pub fn producers() -> impl Iterator<Item = Producer> + Clone {
    crate::METHODS
        .into_iter()
        .map(Producer::Files)
        .chain(
            registration::METHODS
                .into_iter()
                .map(Producer::Registration),
        )
        .chain(dependencies::METHODS.into_iter().map(Producer::Assembly))
}

impl Producer {
    /// Class, method and UUID are supplied by the producer, including on read failure.
    pub fn identity(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Files(m) => (m.class_name, m.method_name, m.test_id),
            Self::Registration(m) => (m.class_name, m.method_name, m.test_id),
            Self::Assembly(m) => (m.class_name, m.method_name, m.test_id),
        }
    }

    /// Direct project paths and assembly checks do not query Git.
    pub fn uses_inventory(self) -> bool {
        match self {
            Self::Files(method) => !matches!(method.check, FileCheck::Direct(..)),
            Self::Registration(_) => true,
            Self::Assembly(_) => false,
        }
    }

    /// Perform only the reads required by this fact, in its original order.
    pub fn invoke<E>(
        self,
        context: Context<'_>,
        mut read: impl FnMut(Query) -> Result<Vec<(String, PathBuf)>, E>,
        lookup: impl FnOnce(&str) -> Result<PathBuf, E>,
    ) -> Result<Observation, E> {
        let row = match self {
            Producer::Files(m) => {
                let result = match m.check {
                    FileCheck::Scan(q, check) => check(&files(&read(q)?)),
                    FileCheck::Compare(a, b, check) => {
                        let first = read(a)?;
                        let second = read(b)?;
                        check(&files(&first), &files(&second))
                    }
                    FileCheck::Direct(key, check) => check(&lookup(key.logical())?),
                };
                observe(m.class_name, m.method_name, m.test_id, result)
            }
            Producer::Registration(m) => m.execute(registration::Inputs {
                checkout: context.checkout,
                files: &files(&read(m.query)?),
                registered_sources: context.registered,
            }),
            Producer::Assembly(m) => m.execute_with(context.assemblies, || {
                lookup("tools/StrataLint.TestEvidence/StrataLint.TestEvidence.csproj")
            })?,
        };
        Ok(row)
    }
}

/// Return None only for IDs outside these three method tables. A read failure
/// belongs to this invocation and must never be counted as a pass or zero hits.
pub fn execute<E>(
    id: &str,
    context: Context<'_>,
    enumerate: impl FnMut(Query) -> Result<Vec<(String, PathBuf)>, E>,
) -> Result<Option<Observation>, Error<E>> {
    let keys: Vec<_> = producers().map(|p| p.identity().2).collect();
    let index = match resolve(&keys, id) {
        Cardinality::Empty => return Ok(None),
        Cardinality::Multiple => return Err(Error::DuplicateId),
        Cardinality::One(index) => index,
    };
    producers()
        .nth(index)
        .expect("index into the same producer tables")
        .invoke(context, enumerate, |key| Ok(context.lookup(key)))
        .map(Some)
        .map_err(Error::Read)
}
