//! ProductionTypesAreNotReferencedOnlyByTests over caller-selected files.
//! The binder supplies original symbol identities, never a reachability verdict.
#![forbid(unsafe_code)]

mod census;
mod policy;
mod source;
mod traversal;

pub use traversal::{Bindings, Call, Visit};

pub use census::Finding;
pub use policy::{DeclarationKind, Main, Name};
pub use source::{File, Source};

/// Scope of a single preview-language DLL compilation, with unsafe code
/// enabled and distinct platform references. The synthetic tree participates
/// only in binding, never in either census traversal.
pub const IMPLICIT_USINGS: &str = "global using System;
global using System.Collections.Generic;
global using System.IO;
global using System.Linq;
global using System.Net.Http;
global using System.Threading;
global using System.Threading.Tasks;";

/// IDs are shared across the compilation by original definition, using
/// default symbol equality. Different symbols can have the same display name.
#[derive(Debug)]
pub struct Declaration {
    pub id: u64,
    pub kind: DeclarationKind,
    pub qualified_name: String,
    pub type_name: String,
    /// All Main methods on the merged type, paired with ReturnType.Name.
    pub main_members: Vec<(Main, String)>,
}

/// One bound invocation. The two attribution routes are independent.
#[derive(Debug, Default)]
pub struct Invocation {
    pub reduced_from_owner: Option<u64>,
    pub is_extension_method: bool,
    pub owner: Option<u64>,
    /// ContainingType.ContainingType only for a synthesized extension grouping.
    pub extension_outer: Option<u64>,
    pub enclosing_types: Vec<u64>,
}

/// One complete semantic-model traversal. Emit a row even for a file
/// without matches. Missing binder capabilities must return an error.
#[derive(Debug)]
pub struct BoundFile {
    pub path: String,
    pub declarations: Vec<Declaration>,
    pub names: Vec<Name>,
    pub invocations: Vec<Invocation>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FailureKind {
    Assertion,
    InvalidOperation,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed { kind: FailureKind, message: String },
    Error { message: String },
}

#[derive(Debug)]
pub struct Observation {
    pub assembly: &'static str,
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub display_name: String,
    pub test_id: &'static str,
    pub outcome: Outcome,
    /// Includes allowed entries on both assertion success and failure.
    pub census: Vec<Finding>,
}

pub struct Method {
    pub assembly: &'static str,
    pub class_name: &'static str,
    pub method_name: &'static str,
    pub test_id: &'static str,
}

pub const METHOD: Method = Method {
    assembly: "StrataLint.ArchitectureTests",
    class_name: "StrataLint.ArchitectureTests.ProductionTypesReferencedOnlyByTestsTests",
    method_name: "ProductionTypesAreNotReferencedOnlyByTests",
    test_id: "3eea5fe0-b031-9efc-09d3-4b5b23b71344",
};

impl Method {
    pub fn display_name(&self) -> String {
        format!("{}.{}", self.class_name, self.method_name)
    }

    /// Call once inside the selected case's timer. The native resolver
    /// receives every selected source together, including Blueprint.
    #[must_use]
    pub fn execute(
        &self,
        files: &[File<'_>],
        resolve: impl FnOnce(&[Source<'_>], &str) -> Result<Vec<BoundFile>, String>,
    ) -> Observation {
        let result = source::read(files)
            .map_err(|message| Outcome::Failed {
                kind: FailureKind::InvalidOperation,
                message,
            })
            .and_then(|sources| {
                let bound = resolve(&sources, IMPLICIT_USINGS)
                    .map_err(|message| Outcome::Error { message })?;
                census::inspect(&sources, bound).map_err(|message| Outcome::Error { message })
            });
        let (outcome, census) = match result {
            Ok(findings) => (census::assertion(&findings), findings),
            Err(error) => (error, Vec::new()),
        };
        Observation {
            assembly: self.assembly,
            class_name: self.class_name,
            method_name: self.method_name,
            display_name: self.display_name(),
            test_id: self.test_id,
            outcome,
            census,
        }
    }
}
