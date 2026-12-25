//! One invocation of the canonical project. Selection occurs before any
//! method runs. Results must come from the calls in the selected order.
use crate::policy;
pub use crate::policy::{Identity, Outcome};

// Keep original arguments in the display name, separate from the method name.
macro_rules! case {
    ($id:literal, $class:literal, $method:literal $(, $arguments:literal)?) => {
        Identity {
            assembly: "StrataLint.ArchitectureTests",
            class_name: concat!("StrataLint.ArchitectureTests.", $class),
            method_name: $method,
            display_name: concat!("StrataLint.ArchitectureTests.", $class, ".", $method $(, $arguments)?),
            test_id: $id,
        }
    };
}

/// Canonical #459 identities in recorded start order. Outcomes are never inputs.
#[rustfmt::skip]
pub const CASES: &[Identity<'static>; 53] = &[
    case!("ce7e004c-3577-3391-fd02-9058540e1e0d", "WorktreeCopyPolicyTests", "CandidateSourceViolationsAreRejected", "(state: \"unstaged\")"),
    case!("5ef3592d-ec45-0608-83ee-db244edf3aae", "BoundedProcessRunnerBudgetTests", "ThirtySecondHangBudgetHasNoScatteredRepresentatives"),
    case!("ff1d93c7-5cdb-cb53-a990-baa65a850e4c", "ColdBuildBudgetReviewLineTests", "EnumerateDeclaredReturnsEveryTrackedFileUnderThePrefix"),
    case!("39502b34-d85a-0bd9-2573-a6d08fba48b3", "ProductionSourceGraphTests", "ProductionReferencePathsIncludesInvocation"),
    case!("ca3e108a-8119-b1ed-39db-22a1bed5a3c3", "BannedApiCoverageTests", "CompileProofComparesEveryMarkedLineWithAnRs0030Diagnostic"),
    case!("32dca3ad-29ce-953b-d5e3-331113ef3054", "EngineeringProjectRegistrationTests", "RepositoryRegistrationKeepsScriptCiExclusionAndBothProofProjects"),
    case!("3eea5fe0-b031-9efc-09d3-4b5b23b71344", "ProductionTypesReferencedOnlyByTestsTests", "ProductionTypesAreNotReferencedOnlyByTests"),
    case!("91f56d77-ce55-3fdc-5d28-961b9b8f4df3", "WorkflowTestProhibitionTests", "TheScanSurfaceActuallyEnumeratesTheTestTree"),
    case!("fa387231-1f11-8429-8a9c-67c42731fa3f", "HangGuardRoutingTests", "EveryHangGuardBudgetGoesThroughTheSkipClassifyingRunner"),
    case!("ffab3fc8-c00f-df72-953e-dcc68031a305", "TestProjectTopologyPolicyTests", "CanonicalSolutionIncludesTruthOwnedTestProjectExactlyOnce"),
    case!("ce8d24ee-3c2d-d000-14d4-1a4c9051b676", "DependencyDirectionTests", "CliReferencesExactlyConfigurationEngineScribeTestEvidenceTomlynAndTruth"),
    case!("ffe0a2f3-2814-3dd1-1105-164dabd6de25", "RepositoryIoAccessPolicyTests", "TemporaryFileSystemEveryPathBearingApiRoutesThroughEnsureTemporaryPath"),
    case!("ad73fdf0-6e44-27de-991c-05b201de1b42", "RemoteStateEarlyFeedbackPolicyTests", "RecognizedRealRepositoryRemoteRevisionProducesEarlyFeedbackWithFileAndLineWitness"),
    case!("7bfadc72-2ba6-e34a-410e-640b107f2e9e", "DependencyDirectionTests", "FunctionalTestsReferenceOnlyCliEngineAndScribe"),
    case!("03df5c62-d98c-e5f7-d4c6-b72a72040aff", "TestProjectTopologyPolicyTests", "CurrentRepositoryTopologyContainsKnownDebtAndOwnedPairs"),
    case!("8179203c-1324-7919-1500-47807a1e1977", "DependencyDirectionTests", "ConfigurationReferencesExactlyEngineAndYamlDotNet"),
    case!("5e7c4204-3fac-4162-7873-6c630b9f48ea", "DependencyDirectionTests", "TestEvidenceReferencesOnlyIdentitySchemaAndProcessRuntime"),
    case!("06f651d0-3239-d35f-7157-d01df6046882", "DependencyDirectionTests", "ScribeReferencesExactlyEngineJintQuestPdfAndTruth"),
    case!("e0cc2785-0cea-9b68-e7ac-0f04e139ecaa", "DependencyDirectionTests", "EngineReferencesExactlyDeclaredDependencies"),
    case!("a2511c49-9ee2-e665-26ce-26c7f804d131", "DependencyDirectionTests", "ArchitectureTestsReferenceOnlyDeclaredDependencies"),
    case!("13c72fc9-998a-ff41-3611-4a66c5939242", "DependencyDirectionTests", "RegisteredProgramCompileInputsExcludeBlueprintDefinitions"),
    case!("15f516c4-6e59-d8c3-65cd-8915d4566b37", "BannedApiCoverageTests", "DeterminismBanNamesEveryWallClockAndDelaySymbol"),
    case!("e1e987d1-adef-4e50-6988-ad93e6496810", "BannedApiCoverageTests", "CompileFailProofMarksEveryExpectedDiagnosticLine"),
    case!("717d7b24-bcc7-b900-d76d-ee8d7d3e8804", "WorktreeCopyPolicyTests", "CandidateSourceViolationsAreRejected", "(state: \"staged\")"),
    case!("d229c106-77e6-8539-4011-cda0697ca2ca", "RemoteStateEarlyFeedbackPolicyTests", "RealRepositoryRevisionMustBeProvablyLocalOrContentAddressed"),
    case!("4b90c313-eb08-a37c-e356-fb829da7ac06", "RemoteStateEarlyFeedbackPolicyTests", "RealRepositoryBoundedProcessFetchIsRejected"),
    case!("038a67ab-4845-607f-62be-252445a3b9cb", "RemoteStateEarlyFeedbackPolicyTests", "FixtureRepositoryMayResolveRemoteTrackingRevision"),
    case!("5ed79f76-39cc-eacb-293f-a65cb930a445", "RemoteStateEarlyFeedbackPolicyTests", "ComposedRemoteTrackingNamespaceIsRejected"),
    case!("f67f0615-6c77-bf42-d136-e4892be0764c", "RemoteStateEarlyFeedbackPolicyTests", "InertRemoteShapedLiteralsInExistingTestsStayGreen", "(relativePath: \"tools/tests/StrataLint.Tests/Commands/WorktreeComm\"···)"),
    case!("cc90a105-e75e-cc5b-a8e8-5dda325f0196", "WorktreeCopyPolicyTests", "CandidateSourceViolationsAreRejected", "(state: \"untracked\")"),
    case!("eda52c3b-9ada-1874-ec86-c461dba0cc23", "WorktreeCopyPolicyTests", "CandidateSourceViolationsAreRejected", "(state: \"committed\")"),
    case!("f575501a-1640-eb58-d9db-3f09b00371e5", "RemoteStateEarlyFeedbackPolicyTests", "RealRepositoryOnlyHeadAndBaseReferencesAreAllowed", "(revision: \"refs/tags/v1\")"),
    case!("d2aa4ee0-ebaf-cc79-5ba1-1257bca706d0", "RemoteStateEarlyFeedbackPolicyTests", "RealRepositoryOnlyHeadAndBaseReferencesAreAllowed", "(revision: \"refs/heads/dev\")"),
    case!("557e6258-0cfe-f423-ddd2-8255d993b04f", "RemoteStateEarlyFeedbackPolicyTests", "RealRepositoryOnlyHeadAndBaseReferencesAreAllowed", "(revision: \"HEAD~1\")"),
    case!("d58168ee-1323-10d9-d980-11e35a59185e", "RemoteStateEarlyFeedbackPolicyTests", "RealRepositoryOnlyHeadAndBaseReferencesAreAllowed", "(revision: \"0123456789012345678901234567890123456789\")"),
    case!("4b1250e3-8929-743a-bfe7-501e99b50888", "RemoteStateEarlyFeedbackPolicyTests", "RealRepositoryWorkingTreeAndHeadReadsStayGreen"),
    case!("be258c0e-8282-1037-79e2-786d7fcc65ba", "RemoteStateEarlyFeedbackPolicyTests", "LiveRepositoryHttpApiIsRejectedButLoopbackFixtureStaysGreen"),
    case!("d1605926-e0a8-b714-7c61-b617e16fe8e1", "RemoteStateEarlyFeedbackPolicyTests", "RealRepositoryProcessStartInfoFetchIsRejected"),
    case!("e350cc70-e1ea-df64-85bd-86d997c37d64", "RemoteStateEarlyFeedbackPolicyTests", "RealRepositoryFetchIsRejected"),
    case!("9b76d098-6de7-dadc-ce00-fd4d8fbf961a", "RemoteStateEarlyFeedbackPolicyTests", "RealRepositoryBoundedProcessUnknownArgumentsFailClosed"),
    case!("16e5b3e7-04e4-7338-49b8-6deab4538eef", "RemoteStateEarlyFeedbackPolicyTests", "FixtureRepositoryBoundedProcessFetchStaysGreen"),
    case!("96599045-b64d-8b99-eac4-fcbf020442f8", "WorktreeCopyPolicyTests", "ExecutableSourcesUseTheCanonicalCopyImplementation"),
    case!("462b62f6-99e8-1f62-4a98-61ba2d42b882", "ProductionSourceGraphTests", "ProductionReferencePathsIncludesMethodGroupReference"),
    case!("5f3a94b8-35d2-65dd-940a-f75568128e95", "ProductionSourceGraphTests", "ProductionReferencePathsIgnoresCommentsAndStrings"),
    case!("9ebdeb86-f2d1-d53a-146a-13071f13be65", "WorkflowTestProhibitionTests", "EveryExemptionIsStillPresentAndStillNeedsIt"),
    case!("16dd256e-544b-6d8d-6be4-d3e931fa9a49", "BoundedProcessRunnerBudgetTests", "TestScratchWallClockBridgeHasOneExactLocationPerCapability"),
    case!("6e3f9a08-0e02-29b8-ce0b-0121a293febd", "DependencyDirectionTests", "ScribeTestsReferenceOnlyEngineAndScribe"),
    case!("5e12f7a6-f27d-7876-bd52-5110cb00cd98", "ColdBuildBudgetReviewLineTests", "CommandCutoffAndConfiguredFloorRemainIndependentlyPinned"),
    case!("50f3a152-cd28-0ea4-28a0-9412b174542e", "ColdBuildBudgetReviewLineTests", "CandidateEnumerationAndHangGuardReadUntrackedBytes"),
    case!("5cb0751b-0cfd-e6f0-2eec-e25201b6dde0", "ColdBuildBudgetReviewLineTests", "DeclaredD5LeanFilesIncludeTheProtectedFrontier"),
    case!("48be99a4-083d-6755-88ed-37b7be6a4b44", "RetiredLedgerSurfaceTests", "TrackedDotnetExecutableEntryPointsAreEnumerated"),
    case!("b361f0e6-f94f-45e4-3f02-761e48a81e69", "WorkflowTestProhibitionTests", "SyntheticWorkflowFixturesAreNotFlagged"),
    case!("9a0f14d0-3e19-9a48-d7d1-74fbb1cda8be", "WorkflowTestProhibitionTests", "NoTestSourceReadsTheRealWorkflow"),
];

pub struct Plan {
    selected: Vec<Identity<'static>>,
}

impl Plan {
    /// A filter is evaluated once per canonical row. It cannot introduce
    /// arbitrary identities, replace theory arguments or schedule repeats.
    pub fn select(mut matches: impl FnMut(Identity<'static>) -> bool) -> Self {
        Self {
            selected: CASES.iter().copied().filter(|c| matches(*c)).collect(),
        }
    }

    pub fn cases(&self) -> &[Identity<'static>] {
        &self.selected
    }

    pub fn start(&self) -> Execution<'_> {
        Execution {
            plan: self,
            results: Some(Vec::with_capacity(self.selected.len())),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Summary {
    /// Cases that actually passed or failed, excluding skips and infrastructure errors.
    pub executed: usize,
    /// Distinct class and method names among the executed cases.
    pub methods: usize,
    pub exit: i32,
}

pub struct Execution<'a> {
    plan: &'a Plan,
    results: Option<Vec<Outcome>>,
}

impl Execution<'_> {
    /// Record the identity returned by the implementation. A mismatch
    /// poisons the complete invocation, even if the caller retries that row.
    pub fn record(&mut self, actual: Identity<'_>, result: Outcome) {
        let Some(rows) = &mut self.results else {
            return;
        };
        if policy::matches_next(&self.plan.selected, rows.len(), &actual) {
            rows.push(result);
        } else {
            self.results = None;
        }
    }

    /// An absent summary is an infrastructure failure. A summary with a
    /// nonzero exit is a complete account of an unsuccessful run.
    #[must_use]
    pub fn finish(self) -> Option<Summary> {
        let results = self.results?;
        let exit = policy::execution_exit(self.plan.selected.len(), &results)?;
        let executed: Vec<_> = self
            .plan
            .selected
            .iter()
            .zip(results)
            .filter_map(|(case, outcome)| policy::executed(outcome).then_some(*case))
            .collect();
        Some(Summary {
            executed: executed.len(),
            methods: policy::methods(&executed),
            exit,
        })
    }
}
