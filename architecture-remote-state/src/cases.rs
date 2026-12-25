use crate::{ASSEMBLY, CLASS, Case, Detail::*, Input::*, fixtures::*};

const fn case(method_name: &'static str, test_id: &'static str, input: crate::Input) -> Case {
    Case {
        assembly: ASSEMBLY,
        class_name: CLASS,
        method_name,
        test_id,
        input,
    }
}

const REVISIONS: &str = "RealRepositoryOnlyHeadAndBaseReferencesAreAllowed";

/// Original invocation order. Each theory argument has its own identity.
pub const CASES: [Case; 16] = [
    case(
        "RecognizedRealRepositoryRemoteRevisionProducesEarlyFeedbackWithFileAndLineWitness",
        "ad73fdf0-6e44-27de-991c-05b201de1b42",
        Single(
            "RemoteDependentTests.cs",
            REMOTE,
            7,
            Operation("disallowed revision"),
        ),
    ),
    case(
        "RealRepositoryRevisionMustBeProvablyLocalOrContentAddressed",
        "d229c106-77e6-8539-4011-cda0697ca2ca",
        Single(
            "DynamicRevisionTests.cs",
            DYNAMIC,
            6,
            Message("not head or base"),
        ),
    ),
    case(
        "RealRepositoryBoundedProcessFetchIsRejected",
        "4b90c313-eb08-a37c-e356-fb829da7ac06",
        Single("ProcessFetchTests.cs", BOUNDED, 6, Operation("git fetch")),
    ),
    case(
        "FixtureRepositoryMayResolveRemoteTrackingRevision",
        "038a67ab-4845-607f-62be-252445a3b9cb",
        Empty("FixtureRepositoryTests.cs", FIXTURE),
    ),
    case(
        "ComposedRemoteTrackingNamespaceIsRejected",
        "5ed79f76-39cc-eacb-293f-a65cb930a445",
        Single("EquivalentRemoteTests.cs", COMPOSED, 8, LocationOnly),
    ),
    case(
        "InertRemoteShapedLiteralsInExistingTestsStayGreen",
        "f67f0615-6c77-bf42-d136-e4892be0764c",
        Selected,
    ),
    case(
        REVISIONS,
        "f575501a-1640-eb58-d9db-3f09b00371e5",
        Revision("refs/tags/v1"),
    ),
    case(
        REVISIONS,
        "d2aa4ee0-ebaf-cc79-5ba1-1257bca706d0",
        Revision("refs/heads/dev"),
    ),
    case(
        REVISIONS,
        "557e6258-0cfe-f423-ddd2-8255d993b04f",
        Revision("HEAD~1"),
    ),
    case(
        REVISIONS,
        "d58168ee-1323-10d9-d980-11e35a59185e",
        Revision("0123456789012345678901234567890123456789"),
    ),
    case(
        "RealRepositoryWorkingTreeAndHeadReadsStayGreen",
        "4b1250e3-8929-743a-bfe7-501e99b50888",
        Empty("WorkingTreeTests.cs", WORKING_TREE),
    ),
    case(
        "LiveRepositoryHttpApiIsRejectedButLoopbackFixtureStaysGreen",
        "be258c0e-8282-1037-79e2-786d7fcc65ba",
        LiveAndLoopback,
    ),
    case(
        "RealRepositoryProcessStartInfoFetchIsRejected",
        "d1605926-e0a8-b714-7c61-b617e16fe8e1",
        Single(
            "ProcessStartInfoFetchTests.cs",
            START,
            6,
            Operation("git fetch"),
        ),
    ),
    case(
        "RealRepositoryFetchIsRejected",
        "e350cc70-e1ea-df64-85bd-86d997c37d64",
        Single("FetchTests.cs", FETCH, 6, Operation("git fetch")),
    ),
    case(
        "RealRepositoryBoundedProcessUnknownArgumentsFailClosed",
        "9b76d098-6de7-dadc-ce00-fd4d8fbf961a",
        Single("ProcessGitTests.cs", UNKNOWN, 6, Operation("git command")),
    ),
    case(
        "FixtureRepositoryBoundedProcessFetchStaysGreen",
        "16e5b3e7-04e4-7338-49b8-6deab4538eef",
        Empty("FixtureProcessFetchTests.cs", FIXTURE_PROCESS),
    ),
];
