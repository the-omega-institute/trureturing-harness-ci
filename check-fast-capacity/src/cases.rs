use crate::{FailureKind, Observation, Outcome, fixtures, index::Index};
use Kind::*;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind {
    Corruption,
    Past,
    Changed(usize),
    Invalid(&'static str),
    DispatchPast,
    Oversized,
    Missing,
    RunPast,
    Batches,
    ReadError,
    DispatchClean,
    Arguments,
    Allowed,
    EnumerationError,
    Shortened,
    RunClean,
}

#[derive(Clone, Copy, Debug)]
pub struct Case {
    kind: Kind,
    method: &'static str,
    id: &'static str,
}
const fn case(kind: Kind, method: &'static str, id: &'static str) -> Case {
    Case { kind, method, id }
}

const CLASS: &str = "StrataLint.Tests.CapacityAuditCommandTests";
const CHANGED: &str = "CapacityAuditRejectsChangedSizeForTheSameIndexedObject";
const INVALID: &str = "CapacityAuditRejectsInvalidSizeInventory";

// The order is the start order of the original suite, including theory rows.
pub const CASES: [Case; 21] = [
    case(
        Corruption,
        "CapacityAuditRejectsCorruptionInALaterBatch",
        "3952b008-5713-8398-79c5-dcc8d19b9ded",
    ),
    case(
        Past,
        "CapacityAuditRejectsPastRepositoryTolerance",
        "1a76e187-cd9b-9c97-7549-4c512f0054d1",
    ),
    case(Changed(2), CHANGED, "731a2974-6045-3971-955c-0d85b8f01bde"),
    case(Changed(0), CHANGED, "29082162-2a8d-0615-841a-1dbf43301a9a"),
    case(
        Invalid("negative-size"),
        INVALID,
        "6f789661-7bf6-6179-57df-cf78341d2638",
    ),
    case(
        Invalid("wrong-object"),
        INVALID,
        "5811bdae-ca5d-0f2f-00f2-b7db882d0543",
    ),
    case(
        Invalid("wrong-type"),
        INVALID,
        "9c63df66-7a57-5d34-1698-d451b42002a2",
    ),
    case(
        Invalid("extra"),
        INVALID,
        "7be23025-e9df-f67e-c84a-034a41ecf5e6",
    ),
    case(
        Invalid("missing"),
        INVALID,
        "d0161c9f-afc9-fa09-7408-d452abc6db91",
    ),
    case(
        DispatchPast,
        "CliApplicationDispatchesCapacityAuditViolationThroughProductionEnvironment",
        "d89427c0-6d94-baba-26af-ba48e582c003",
    ),
    case(
        Oversized,
        "CapacityAuditRejectsAnOversizedIndexedBlobBeforeReadingItsBody",
        "e2377b2d-cf0a-bb06-fd1d-de7a7df6b624",
    ),
    case(
        Missing,
        "CapacityAuditRunUsesIndexedPathWhenTrackedWorkingTreeFileIsMissing",
        "a5961f86-8182-145f-4188-72d4e7e7308a",
    ),
    case(
        RunPast,
        "CapacityAuditRunWithNoArgumentsReturnsOneForTrackedRepositoryPastTolerance",
        "c60369c5-27a7-7cb2-1cb2-3531569b01f3",
    ),
    case(
        Batches,
        "CapacityAuditReadsCompleteIndexAcrossBoundedBatches",
        "fa41edfb-2622-41fc-cb18-4cf530d6d159",
    ),
    case(
        ReadError,
        "CapacityAuditRunReturnsTwoWhenTrackedFileReadFails",
        "fb652dad-56d6-8a91-3e17-59a0e8f271f7",
    ),
    case(
        DispatchClean,
        "CliApplicationDispatchesCapacityAuditCleanIndexThroughProductionEnvironment",
        "89292d4c-b46d-ed05-519b-30809a8c03ee",
    ),
    case(
        Arguments,
        "CapacityAuditRejectsEveryAuthoritativeContextArgument",
        "99a97220-1433-be0c-a8d5-8b6ab9058324",
    ),
    case(
        Allowed,
        "CapacityAuditAllowsAtRepositoryTolerance",
        "72e7ec11-2bfa-e99c-70b0-39f2fdfbfa55",
    ),
    case(
        EnumerationError,
        "CapacityAuditRunReturnsTwoWhenIndexEnumerationFails",
        "0d4f422b-13b7-333c-3be4-0ea1b84e754e",
    ),
    case(
        Shortened,
        "CapacityAuditRunUsesIndexedBlobWhenWorkingTreeFileIsShortened",
        "96082a91-11ef-47bd-49bb-01970e4d035c",
    ),
    case(
        RunClean,
        "CapacityAuditRunWithNoArgumentsReturnsZeroForTrackedRepositoryWithinTolerance",
        "5fb509e8-95b0-e90a-79a7-995a642893ef",
    ),
];

impl Case {
    pub fn test_id(&self) -> &'static str {
        self.id
    }

    pub fn execute(&self) -> Observation {
        self.execute_with(&mut Index)
    }

    pub(crate) fn execute_with(&self, git: &mut impl fixtures::Git) -> Observation {
        let method_name = self.method;
        let label = format!("{CLASS}.{method_name}");
        let display_name = match self.kind {
            Changed(n) => format!("{label}(bodySize: {n})"),
            Invalid(name) => format!("{label}(fault: \"{name}\")"),
            _ => label,
        };
        let outcome = match fixtures::execute(self.kind, git) {
            Ok(()) => Outcome::Passed,
            Err(fixtures::Fault::Assertion(message)) => Outcome::Failed {
                kind: FailureKind::Assertion,
                message,
            },
            Err(fixtures::Fault::Read(error)) => {
                let (kind, name) = error.exception();
                Outcome::Failed {
                    kind,
                    message: format!("{name} : {}", error.message()),
                }
            }
            Err(fixtures::Fault::ArgumentOutOfRange) => Outcome::Failed {
                kind: FailureKind::ArgumentOutOfRange,
                message: "System.ArgumentOutOfRangeException : Index was out of range. Must be non-negative and less than the size of the collection. (Parameter 'index')".into(),
            },
            Err(fixtures::Fault::Error(message)) => Outcome::Error { message },
        };
        Observation {
            assembly: "StrataLint.Tests",
            class_name: CLASS,
            method_name,
            display_name,
            test_id: self.id,
            outcome,
        }
    }
}
