//! Original fact and theory identities. Each selected row reads only its own inputs.
use crate::{markdown::Document, prose::*};
use std::path::Path;

pub struct Case {
    pub class: &'static str,
    pub method: &'static str,
    pub arguments: &'static str,
    pub check: fn(&Path) -> Result<(), String>,
}

fn expect(value: bool, expected: bool) -> Result<(), String> {
    if value == expected {
        Ok(())
    } else {
        Err(format!("Expected {expected}, actual {value}"))
    }
}
const FORMAL_ANSWER: &str = "StrataLint.InstructionContract.Tests.CodexFormalAnswerSkillTests";
const FORMALIZATION: &str =
    "StrataLint.InstructionContract.Tests.FormalizationWorkflowInstructionTests";
const REPOSITORY_POLICY: &str =
    "StrataLint.InstructionContract.Tests.RepositoryPolicyInstructionTests";
const WORKTREE_ROUTING: &str =
    "StrataLint.InstructionContract.Tests.WorktreeRoutingInstructionTests";

pub fn cases() -> [Case; 49] {
    [
        Case {
            class: FORMAL_ANSWER,
            method: "ConversationContractWithoutDisclosureModeIsRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"## Conversation contract

Apply the first matching mode:

1. `plain`: answer in ordinary prose.
2. `in-repository`: model in `D5/` and judge with `make lean`."###,
                );
                expect(doc.conversation(), false)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "ConversationContractWhoseDisclosureModeDoesNotAttachTheRecordIsRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"## Conversation contract

Apply the first matching mode:

1. `plain`: answer in ordinary prose.
2. `show-work`: explain the reasoning again in fresh prose.
3. `in-repository`: model in `D5/` and judge with `make lean`."###,
                );
                expect(doc.conversation(), false)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "ConversationContractWithPlainDisclosureAndRepositoryModesIsAccepted",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"## Conversation contract

Apply the first matching mode:

1. `plain`: answer in ordinary prose.
2. `show-work`: append the run `record` on request.
3. `in-repository`: model in `D5/`, judge with `make lean`, and retain successful exact specializations as `tracked-S`."###,
                );
                expect(doc.conversation(), true)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "CodexFormalAnswerDefinesConversationContract",
            arguments: "",
            check: |root| {
                let doc = Document::parse(&read(root, SKILL)?);
                expect(doc.conversation(), true)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "AnchorRegistryWithDanglingDeclarationIsRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"## Self anchors

- `settle_first_match` - `D5/Answering/AssertionSettlementCeiling.lean`
- `missing_theorem` - `D5/Answering/AssertionSettlementCeiling.lean`
- `absent_module_theorem` - `D5/Answering/Absent.lean`"###,
                );
                doc.check_fixture(
                    &[(
                        "D5/Answering/AssertionSettlementCeiling.lean",
                        "theorem settle_first_match (e : Evidence) : True := trivial\n",
                    )],
                    &["missing_theorem", "absent_module_theorem"],
                )
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "AnchorRegistryResolvingEveryDeclarationIsAccepted",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"## Self anchors

- `settle_first_match` - `D5/Answering/AssertionSettlementCeiling.lean`
- `settle_first_match_prefix_does_not_count` - `D5/Answering/Other.lean`"###,
                );
                doc.check_fixture(
                    &[
                        (
                            "D5/Answering/AssertionSettlementCeiling.lean",
                            "theorem settle_first_match (e : Evidence) : True := trivial\n",
                        ),
                        (
                            "D5/Answering/Other.lean",
                            "theorem settle_first_match_prefix_does_not_count : True := trivial\n",
                        ),
                    ],
                    &[],
                )
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "CodexFormalAnswerAnchorsResolveToTrackedTheorems",
            arguments: "",
            check: |root| {
                let doc = Document::parse(&read(root, SKILL)?);
                doc.check_tracked(root)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "AnswerWorkflowAsDefaultMathematicalDestinationIsRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"## 4. Implement the inferential completion

Run a `placement-audit` and choose the `canonical-domain` from the
`mathematical-subject` and `dependency-neighborhood`. Use
`D5/S3/ConceptDynamics/Answering/` as the default destination."###,
                );
                expect(doc.placement(), false)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "CodexFormalAnswerPlacesSourceByMathematicalOwnership",
            arguments: "",
            check: |root| {
                let doc = Document::parse(&read(root, SKILL)?);
                expect(doc.placement(), true)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "RulesOutsideAnOrderedListAreRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"### 5. Settle outcomes and freeze the answer register

Apply the first matching rule:

- alpha
- beta otherwise

## Acceptance

alpha"###,
                );
                expect(doc.authority(), false)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "OrderedListWithoutTerminalCatchAllIsRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"### 5. Settle outcomes and freeze the answer register

Apply the first matching rule:

1. alpha
2. beta

## Acceptance

alpha"###,
                );
                expect(doc.authority(), false)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "ParallelAcceptanceTableIsRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"### 5. Settle outcomes and freeze the answer register

Apply the first matching rule:

1. alpha
2. beta otherwise

## Acceptance

| Check |
| --- |
| alpha |"###,
                );
                expect(doc.authority(), false)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "OrderedFirstMatchWithTerminalCatchAllAndNoParallelTableIsAccepted",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"### 5. Settle outcomes and freeze the answer register

Apply the first matching rule:

1. alpha
2. beta otherwise

## Acceptance

alpha"###,
                );
                expect(doc.authority(), true)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "CodexFormalAnswerOutcomeAuthorityIsSingleAndStructurallyTotal",
            arguments: "",
            check: |root| {
                if !root.join(SKILL).is_file() {
                    return Err("Required skill file is missing: skills/formal-thinking-and-answer/SKILL.md".into());
                }
                let doc = Document::parse(&read(root, SKILL)?);
                expect(doc.authority(), true)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "BroadNonformalClassificationWithoutFormalizableCoreExtractionIsRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"### 1. Inventory raw clauses

Classify the whole conceptual question as `not-formalizable` when its outer
interpretation is ambiguous, and record that no exact `P` exists."###,
                );
                expect(doc.core(), false)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "CodexFormalAnswerExtractsTheMaximalFormalizableCore",
            arguments: "",
            check: |root| {
                let doc = Document::parse(&read(root, SKILL)?);
                expect(doc.core(), true)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "GeneralizationWithoutConcreteSpecializationIsRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"## 3. Fix the exact statement echo

1. Record the concrete proposition `P`.
2. Record the generalized theorem `G`."###,
                );
                expect(doc.general(), false)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "CodexFormalAnswerGeneralizationReturnsToTheConcreteProposition",
            arguments: "",
            check: |root| {
                let doc = Document::parse(&read(root, SKILL)?);
                expect(doc.general(), true)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "FormalLibrarySearchWithoutRepositoryConceptDiscoveryIsRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"## 2. Search and model

1. `F`: Search `D5/` and mathlib for exact declarations.
2. `M`: Construct `P`, `G`, and `S`."###,
                );
                expect(doc.search(), false)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "CodexFormalAnswerSearchesRepositoryTheoryBeforeDeclaringAmbiguity",
            arguments: "",
            check: |root| {
                let doc = Document::parse(&read(root, SKILL)?);
                expect(doc.search(), true)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "SearchWithoutInferentialCompletionIsRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"## 2. Search and model

1. `C`: Search repository concepts.
2. `F`: Search Lean declarations.
3. `M`: Render the hits as an answer.

## 6. Persist project source and account for the worktree

1. `reuse-complete`: cite a hit.
2. `discard-thin`: discard `run-local` wrappers.
3. `persist-synthesis`: retain `tracked-lean` after `make lean`.
4. `open-compile`: preserve an `open` compiler failure."###,
                );
                expect(doc.growth(), false)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "TruthDagGatedPersistenceIsRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"## 4. Implement the inferential completion

1. `premise-map`: identify premises.
2. `G`: derive a reusable theorem.
3. `S`: apply `G` to exact `P`.

## 6. Persist project source and account for the worktree

1. `reuse-complete`: cite `project-source` and require `active-frozen` evidence.
2. `discard-thin`: discard `run-local` wrappers.
3. `persist-synthesis`: retain `tracked-lean` with `Describe`, verify `make lean`, and invoke `codex-formalize` and `deposit-new`.
4. `open-compile`: preserve an `open` compiler failure."###,
                );
                expect(doc.growth(), false)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "DeletingASuccessfulSpecializationIsRejected",
            arguments: "",
            check: |_| {
                let doc = Document::parse(
                    r###"## 4. Implement the inferential completion

1. Build a `premise-map`.
2. Write a reusable `G` after checking `project-source`, then mark it `tracked-lean`.
3. Apply `G` to `P` through `S` and classify a successful exact build as `tracked-S`.

## 6. Persist project source and account for the worktree

1. `reuse-complete`: cite `project-source`, delete the successful `S`, and verify with `make lean`.
2. `persist-generalization`: retain `G` after `generalization-audit` as `tracked-lean` with `Describe`, delete the successful `S`, and verify with `make lean`.
3. `retain-specialization-open`: delete `S` after a failed `generalization-audit` and keep the result `open`.
4. `discard-thin`: remove only `failed-or-uncompiled` code and keep the result `open`.
5. `open-compile`: record an `open` compiler failure."###,
                );
                expect(doc.growth(), false)
            },
        },
        Case {
            class: FORMAL_ANSWER,
            method: "CodexFormalAnswerRequiresReusableLibraryGrowth",
            arguments: "",
            check: |root| {
                let doc = Document::parse(&read(root, SKILL)?);
                expect(doc.growth(), true)
            },
        },
        Case {
            class: FORMALIZATION,
            method: "WorktreeDisciplineDoesNotRequireCommittedBlobBeforeDeposit",
            arguments: "",
            check: discipline,
        },
        Case {
            class: FORMALIZATION,
            method: "BatchDepositLaneDocumentsFourArtifacts",
            arguments: "",
            check: batch,
        },
        Case {
            class: FORMALIZATION,
            method: "FormalAnswerSkillDoesNotImportRetiredFormalizationReceiptLedger",
            arguments: "",
            check: ledger,
        },
        Case {
            class: REPOSITORY_POLICY,
            method: "FormalizationInstructionsPermitCheckpointHistoryBeforePublication",
            arguments: "",
            check: publication,
        },
        Case {
            class: REPOSITORY_POLICY,
            method: "GoverningInstructionsDoNotRequirePublishingEveryLocalCheckpoint",
            arguments: "",
            check: local_history,
        },
        Case {
            class: REPOSITORY_POLICY,
            method: "WorktreeCheckpointInstructionsSeparateSavingFromDelivery",
            arguments: "",
            check: checkpoint,
        },
        Case {
            class: REPOSITORY_POLICY,
            method: "WorktreeReleaseUsesNativeStaleMarkerWithoutDeliveryGates",
            arguments: "(path: \"CLAUDE.md\")",
            check: |root| stale(root, "CLAUDE.md"),
        },
        Case {
            class: REPOSITORY_POLICY,
            method: "WorktreeReleaseUsesNativeStaleMarkerWithoutDeliveryGates",
            arguments: "(path: \"skills/formal-thinking-and-answer/SKILL.md\")",
            check: |root| stale(root, "skills/formal-thinking-and-answer/SKILL.md"),
        },
        Case {
            class: REPOSITORY_POLICY,
            method: "WorktreeReleaseUsesNativeStaleMarkerWithoutDeliveryGates",
            arguments: "(path: \"docs/develop/spec/golden-ledger-repo-spec.md\")",
            check: |root| stale(root, "docs/develop/spec/golden-ledger-repo-spec.md"),
        },
        Case {
            class: REPOSITORY_POLICY,
            method: "PrToolDocumentationNoLongerRequiresCallerPolling",
            arguments: "",
            check: pr,
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "GoverningRoutingKeepsObservationAndIssueWorkInExistingCheckouts",
            arguments: "(path: \"CLAUDE.md\", start: \"### 6.1\", end: \"### 6.2\")",
            check: |root| observation(root, "CLAUDE.md", "### 6.1", "### 6.2"),
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "GoverningRoutingKeepsObservationAndIssueWorkInExistingCheckouts",
            arguments: "(path: \"docs/develop/spec/golden-ledger-repo-spec.md\", start: \"**A20 \", end: \"**A20.1 \")",
            check: |root| {
                observation(
                    root,
                    "docs/develop/spec/golden-ledger-repo-spec.md",
                    "**A20 ",
                    "**A20.1 ",
                )
            },
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "GoverningRoutingPreservesIsolationForMutationsAndBuildSideEffects",
            arguments: "(path: \"CLAUDE.md\", start: \"### 6.1\", end: \"### 6.2\")",
            check: |root| mutation(root, "CLAUDE.md", "### 6.1", "### 6.2"),
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "GoverningRoutingPreservesIsolationForMutationsAndBuildSideEffects",
            arguments: "(path: \"docs/develop/spec/golden-ledger-repo-spec.md\", start: \"**A20 \", end: \"**A20.1 \")",
            check: |root| {
                mutation(
                    root,
                    "docs/develop/spec/golden-ledger-repo-spec.md",
                    "**A20 ",
                    "**A20.1 ",
                )
            },
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "ObservationOnlyAnsweringDoesNotForceThinkingFilesOrCompilation",
            arguments: "",
            check: routing,
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "EditingSkillsReuseSuitableTreesAndDoNotBuildForInspection",
            arguments: "(path: \"skills/codex-formalize/SKILL.md\")",
            check: |root| editing(root, "skills/codex-formalize/SKILL.md"),
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "IssueAndHotfixInstructionsDoNotRequireAWorktreeForInvestigation",
            arguments: "",
            check: hotfix,
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "CommonEntrancesRouteReadsAndRequireCompatibleReuseForEdits",
            arguments: "(path: \"agents/CONTEXT.md\")",
            check: |root| entrance(root, "agents/CONTEXT.md"),
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "CommonEntrancesRouteReadsAndRequireCompatibleReuseForEdits",
            arguments: "(path: \"docs/CONTRIBUTING.md\")",
            check: |root| entrance(root, "docs/CONTRIBUTING.md"),
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "ReviewSeatsAllowFetchAndAssignedWorktreeBuildsWithoutChangingHeadOrStatus",
            arguments: "",
            check: review_build,
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "ReviewSeatsUsePinnedReadsAndAskCallerForAnotherWorktree",
            arguments: "",
            check: review_reads,
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "ContributingPolicyLinksTargetCurrentHeadings",
            arguments: "(anchor: \"61-reusable-collaborative-worktrees-and-merged-del\"···, heading: \"### 6.1 Reusable collaborative worktrees and MERGE\"···, count: 2)",
            check: |root| {
                link(
                    root,
                    "61-reusable-collaborative-worktrees-and-merged-delivery",
                    "### 6.1 Reusable collaborative worktrees and MERGED delivery",
                    2,
                )
            },
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "ContributingPolicyLinksTargetCurrentHeadings",
            arguments: "(anchor: \"3-形式化逃逸内容用途与研究\", heading: \"## 3. 形式化、逃逸内容、用途与研究\", count: 1)",
            check: |root| {
                link(
                    root,
                    "3-形式化逃逸内容用途与研究",
                    "## 3. 形式化、逃逸内容、用途与研究",
                    1,
                )
            },
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "ContributingPolicyLinksTargetCurrentHeadings",
            arguments: "(anchor: \"52-工件产地与独立性披露\", heading: \"### 5.2 工件产地与独立性披露\", count: 1)",
            check: |root| {
                link(
                    root,
                    "52-工件产地与独立性披露",
                    "### 5.2 工件产地与独立性披露",
                    1,
                )
            },
        },
        Case {
            class: WORKTREE_ROUTING,
            method: "ContributingPolicyLinksTargetCurrentHeadings",
            arguments: "(anchor: \"75-base-判官永久禁令与-sl-030-边界\", heading: \"### 7.5 base 判官永久禁令与 SL-030 边界\", count: 1)",
            check: |root| {
                link(
                    root,
                    "75-base-判官永久禁令与-sl-030-边界",
                    "### 7.5 base 判官永久禁令与 SL-030 边界",
                    1,
                )
            },
        },
    ]
}
