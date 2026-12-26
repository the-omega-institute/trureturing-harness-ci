//! Individually callable ArchitectureTests graph assertions.
//!
//! ```
//! use architecture_source_graph::{METHODS, Outcome};
//! for method in METHODS {
//!     let row = method.execute();
//!     assert_eq!(row.outcome, Outcome::Passed, "{}", row.display_name);
//! }
//! ```
#![forbid(unsafe_code)]

pub mod binding;
mod diagnostic;
mod graph;
mod policy;
mod syntax;

pub use graph::{Graph, MethodSymbol, Reference, ReferenceKind};
use std::fmt;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub struct Source<'a> {
    pub relative_path: &'a str,
    pub text: &'a str,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum FailureKind {
    Assertion,
    UnsupportedSyntax,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    pub message: String,
}

impl Failure {
    fn unsupported(path: &str, detail: impl fmt::Display) -> Self {
        Self {
            kind: FailureKind::UnsupportedSyntax,
            message: format!("{path}: {detail}"),
        }
    }
    fn assertion(message: String) -> Self {
        Self {
            kind: FailureKind::Assertion,
            message,
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Failure {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed { kind: FailureKind, message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub assembly: &'static str,
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub test_id: &'static str,
    pub display_name: String,
    pub outcome: Outcome,
}

const CLASS: &str = "StrataLint.ArchitectureTests.ProductionSourceGraphTests";
const TARGET: Source<'static> = Source {
    relative_path: "tools/Synthetic/TargetType.cs",
    text: include_str!("../fixtures/TargetType.cs.txt"),
};

#[derive(Debug, Clone, Copy)]
pub struct Method {
    name: &'static str,
    id: &'static str,
    consumer: Source<'static>,
    positive: bool,
}

/// Original declaration order. Each call constructs an independent compilation.
pub const METHODS: [Method; 3] = [
    Method {
        name: "ProductionReferencePathsIncludesMethodGroupReference",
        id: "462b62f6-99e8-1f62-4a98-61ba2d42b882",
        consumer: Source {
            relative_path: "tools/Synthetic/MethodGroupConsumer.cs",
            text: include_str!("../fixtures/MethodGroupConsumer.cs.txt"),
        },
        positive: true,
    },
    Method {
        name: "ProductionReferencePathsIgnoresCommentsAndStrings",
        id: "5f3a94b8-35d2-65dd-940a-f75568128e95",
        consumer: Source {
            relative_path: "tools/Synthetic/LexicalOnlyConsumer.cs",
            text: include_str!("../fixtures/LexicalOnlyConsumer.cs.txt"),
        },
        positive: false,
    },
    Method {
        name: "ProductionReferencePathsIncludesInvocation",
        id: "39502b34-d85a-0bd9-2573-a6d08fba48b3",
        consumer: Source {
            relative_path: "tools/Synthetic/InvocationConsumer.cs",
            text: include_str!("../fixtures/InvocationConsumer.cs.txt"),
        },
        positive: true,
    },
];

impl Method {
    /// Stable key for selection before executing the timed case.
    pub fn test_id(&self) -> &'static str {
        self.id
    }

    pub fn sources(&self) -> [Source<'static>; 2] {
        [TARGET, self.consumer]
    }

    /// Evaluate the assertion on a supplied compilation without issuing a test identity.
    pub fn check(&self, sources: &[Source<'_>]) -> Result<(), Failure> {
        let graph = Graph::from_sources(sources)?;
        let paths = graph.production_reference_paths("Target")?;
        let consumer = self.consumer.relative_path;
        let observed = paths.iter().map(|p| p.as_bytes()).collect::<Vec<_>>();
        if policy::failed(&observed, consumer.as_bytes(), self.positive) {
            return Err(Failure::assertion(diagnostic::membership(&paths, consumer)));
        }
        Ok(())
    }

    /// Time this call in the runner. Only original inputs can produce a row.
    #[must_use]
    pub fn execute(&self) -> Observation {
        let outcome = match self.check(&self.sources()) {
            Ok(()) => Outcome::Passed,
            Err(Failure { kind, message }) => Outcome::Failed { kind, message },
        };
        Observation {
            assembly: "StrataLint.ArchitectureTests",
            class_name: CLASS,
            method_name: self.name,
            test_id: self.id,
            display_name: format!("{CLASS}.{}", self.name),
            outcome,
        }
    }
}
