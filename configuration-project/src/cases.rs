//! The four pinned suites use typed inputs. Only display names truncate strings.
//! Full arguments remain available both to the assertion and the row identity.
use crate::{
    Check,
    fixture::{self, Fixture},
    model, routes,
};

pub struct Case {
    pub class: &'static str,
    pub method: &'static str,
    pub arguments: String,
    pub identity: String,
    pub check: Box<dyn Fn(&Fixture) -> Check>,
}

trait DisplayArgument {
    fn display(self) -> String;
}
impl DisplayArgument for &str {
    fn display(self) -> String {
        let mut output = String::new();
        for c in self.chars() {
            match c {
                '\n' => output.push_str("\\n"),
                '"' => output.push_str("\\\""),
                '\\' => output.push_str("\\\\"),
                _ if c.len_utf16() == 2 => {
                    for unit in c.encode_utf16(&mut [0; 2]) {
                        output.push_str(&format!("\\u{unit:04x}"));
                    }
                }
                _ => output.push(c),
            }
            if output.chars().count() > 50 {
                break;
            }
        }
        let short: String = output.chars().take(50).collect();
        let suffix = if short.len() == output.len() {
            ""
        } else {
            "···"
        };
        format!("\"{short}\"{suffix}")
    }
}
impl DisplayArgument for bool {
    fn display(self) -> String {
        if self { "True" } else { "False" }.into()
    }
}
impl DisplayArgument for u16 {
    fn display(self) -> String {
        self.to_string()
    }
}
impl DisplayArgument for Option<&str> {
    fn display(self) -> String {
        self.map_or_else(|| "null".into(), DisplayArgument::display)
    }
}

macro_rules! row {
    ($out:ident, $class:ident, $method:ident, [$(($label:literal, $arg:expr)),* $(,)?], $check:expr $(,)?) => {{
        let fields: &[String] = &[$(format!("{}: {}", $label, ($arg).display())),*];
        $out.push(Case {
            class: concat!("StrataLint.Configuration.Tests.", stringify!($class)),
            method: stringify!($method),
            arguments: if fields.is_empty() {
                String::new()
            } else {
                format!("({})", fields.join(", "))
            },
            identity: format!("{:?}", ($($arg,)*)),
            check: Box::new($check),
        });
    }}
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    loader(&mut out);
    route(&mut out);
    strict(&mut out);
    types(&mut out);
    out
}
fn loader(out: &mut Vec<Case>) {
    row!(
        out,
        RepositoryPolicyLoaderTests,
        CanonicalFileMapProducesPrivatePolicyAndStableTwoPassBytes,
        [],
        fixture::stable
    );
    for mutate_file_map in [true, false] {
        row!(
            out,
            RepositoryPolicyLoaderTests,
            PolicyLoaderNormalizesAcceptedFileMapAndDomainSpellings,
            [("mutateFileMap", mutate_file_map)],
            move |ctx| fixture::normalize(ctx, mutate_file_map)
        );
    }
    for bad in fixture::INVALID {
        let (file_map, domains, marker) = bad.documents(fixture::INPUT);
        row!(
            out,
            RepositoryPolicyLoaderTests,
            PolicyLoaderFailsClosedForInvalidSchemaOrDomainYamlFeature,
            [
                ("fileMap", file_map.as_str()),
                ("domains", domains.as_str()),
                ("marker", marker)
            ],
            move |ctx| fixture::reject(ctx, bad, false)
        );
    }
    for bad in fixture::INVALID {
        let (file_map, domains, marker) = bad.documents(fixture::INPUT);
        row!(
            out,
            RepositoryPolicyLoaderTests,
            PolicyLoadAssertCarriesTheFailureReasonNotJustTheOutcomeType,
            [
                ("fileMap", file_map.as_str()),
                ("domains", domains.as_str()),
                ("marker", marker)
            ],
            move |ctx| fixture::reject(ctx, bad, true)
        );
    }
}
fn route(out: &mut Vec<Case>) {
    row!(
        out,
        RouteTests,
        RouteSkeletonEmitsEditMe,
        [],
        routes::skeleton
    );
    for (plane, domain, module, selector, artifact, tag, expected_gid, expected_path) in [
        (
            "F",
            "Carrier",
            "Probe",
            "",
            "lean",
            "",
            "D5/S0/Carrier/Probe",
            "D5/S0/Carrier/Probe.lean",
        ),
        (
            "B",
            "Carrier",
            "Probe",
            "",
            "markdown",
            "",
            "D5/B/S0/Carrier/Probe",
            "Blueprint/D5/S0/Carrier/Probe.md",
        ),
        (
            "E",
            "Carrier",
            "Probe",
            "result",
            "json",
            "",
            "D5/E/S0/Carrier/Probe.result--json",
            "Evidence/D5/S0/Carrier/Probe.result.json",
        ),
        (
            "C",
            "2026-07-11",
            "round-168",
            "",
            "markdown",
            "",
            "D5/C/2026-07-11/round-168",
            "Chronicle/2026/07/11-round-168.md",
        ),
        (
            "L",
            "Notes",
            "sample2026paper",
            "",
            "markdown",
            "",
            "D5/L/sample2026paper",
            "Library/notes/sample2026paper.md",
        ),
        (
            "L",
            "Weil",
            "sample2026paper",
            "",
            "markdown",
            "",
            "D5/L/Weil/sample2026paper",
            "Library/Weil/sample2026paper.md",
        ),
        (
            "P",
            "Papers",
            "D5-P001",
            "",
            "recipe",
            "",
            "D5/P/D5-P001",
            "Papers/recipes/D5-P001.yaml",
        ),
        (
            "P",
            "Papers",
            "D5-P001",
            "",
            "frozen",
            "frozen",
            "D5/P/D5-P001--frozen",
            "Papers/frozen/D5-P001/manifest.sha256",
        ),
    ] {
        row!(
            out,
            RouteTests,
            RouteCoversAllPlanesThroughCanonicalGidCodec,
            [
                ("plane", plane),
                ("domain", domain),
                ("module", module),
                ("selector", selector),
                ("artifact", artifact),
                ("tag", tag),
                ("expectedGid", expected_gid),
                ("expectedPath", expected_path)
            ],
            move |ctx| routes::plane(
                ctx,
                (plane, domain, module, selector, artifact, tag),
                expected_gid,
                expected_path
            )
        );
    }
    for (plane, artifact, selector, expected_gid, expected_path) in [
        (
            "F",
            "lean",
            "",
            "D5/S0/Carrier/Algebra/Probe",
            "D5/S0/Carrier/Algebra/Probe.lean",
        ),
        (
            "B",
            "markdown",
            "",
            "D5/B/S0/Carrier/Algebra/Probe",
            "Blueprint/D5/S0/Carrier/Algebra/Probe.md",
        ),
        (
            "E",
            "json",
            "result",
            "D5/E/S0/Carrier/Algebra/Probe.result--json",
            "Evidence/D5/S0/Carrier/Algebra/Probe.result.json",
        ),
    ] {
        row!(
            out,
            RouteTests,
            RouteWithSubDomainProducesFourCoordinateArtifactPaths,
            [
                ("plane", plane),
                ("artifact", artifact),
                ("selector", selector),
                ("expectedGid", expected_gid),
                ("expectedPath", expected_path)
            ],
            move |ctx| routes::chain(
                ctx,
                "Algebra",
                plane,
                artifact,
                selector,
                expected_gid,
                expected_path
            )
        );
    }
    for (plane, artifact, selector, expected_gid, expected_path) in [
        (
            "F",
            "lean",
            "",
            "D5/S0/Carrier/Algebra/Graded/Probe",
            "D5/S0/Carrier/Algebra/Graded/Probe.lean",
        ),
        (
            "B",
            "markdown",
            "",
            "D5/B/S0/Carrier/Algebra/Graded/Probe",
            "Blueprint/D5/S0/Carrier/Algebra/Graded/Probe.md",
        ),
        (
            "E",
            "json",
            "result",
            "D5/E/S0/Carrier/Algebra/Graded/Probe.result--json",
            "Evidence/D5/S0/Carrier/Algebra/Graded/Probe.result.json",
        ),
    ] {
        row!(
            out,
            RouteTests,
            RouteWithMultiSegmentSubDomainProducesDeeperArtifactPaths,
            [
                ("plane", plane),
                ("artifact", artifact),
                ("selector", selector),
                ("expectedGid", expected_gid),
                ("expectedPath", expected_path)
            ],
            move |ctx| routes::chain(
                ctx,
                "Algebra/Graded",
                plane,
                artifact,
                selector,
                expected_gid,
                expected_path
            )
        );
    }
    for (sub_domain, expected_message) in [
        ("algebra", "subdomain must be CamelCase"),
        ("Carrier", "subdomain must differ from domain"),
        ("", "subdomain must not be empty"),
        ("Algebra/graded", "subdomain must be CamelCase"),
        ("Algebra//Graded", "subdomain must be CamelCase"),
        ("Carrier/Graded", "subdomain must differ from domain"),
        ("Algebra/Algebra", "subdomain segments must not repeat"),
    ] {
        row!(
            out,
            RouteTests,
            RouteRejectsInvalidSubDomainAtTheCoordinateAssertion,
            [
                ("subDomain", sub_domain),
                ("expectedMessage", expected_message)
            ],
            move |ctx| routes::bad_chain(ctx, "Carrier", sub_domain, expected_message)
        );
    }
    for special_zone in ["X_Assumptions", "X_Certificates", "X_Frontier"] {
        row!(
            out,
            RouteTests,
            SpecialZoneRouteRejectsSubDomainAtItsOwningAssertion,
            [("specialZone", special_zone)],
            move |ctx| routes::bad_chain(
                ctx,
                special_zone,
                "Algebra",
                "special-zone route cannot have a subdomain"
            )
        );
    }
    for (plane, domain, module, selector, artifact, tag) in [
        ("C", "2026-07-11", "round-168", "", "markdown", ""),
        ("L", "Notes", "sample2026paper", "", "markdown", ""),
        ("P", "Papers", "D5-P001", "", "recipe", ""),
        ("E", "kernels", "Probe", "result", "json", ""),
    ] {
        row!(
            out,
            RouteTests,
            RouteRejectsSubDomainForNonFormalManifestShapes,
            [
                ("plane", plane),
                ("domain", domain),
                ("module", module),
                ("selector", selector),
                ("artifact", artifact),
                ("tag", tag)
            ],
            move |ctx| routes::nonformal(
                ctx,
                (plane, domain, module, selector, artifact, tag),
                false
            )
        );
    }
    for (include_subdomain, expected) in [(false, None), (true, Some("Algebra"))] {
        row!(
            out,
            RouteTests,
            ManifestLoaderAcceptsOptionalSubdomainWithoutWeakeningStrictKeys,
            [
                ("includeSubdomain", include_subdomain),
                ("expected", expected)
            ],
            move |ctx| routes::optional(ctx, include_subdomain, expected)
        );
    }
    row!(
        out,
        RouteTests,
        ManifestLoaderAcceptsOptionalSubdomainFromYamlAndRoutesIt,
        [],
        routes::yaml_subdomain
    );
    for (encoding, manifest) in [
        (
            "json",
            "{\"artifact\":\"lean\",\"domain\":\"Carrier\",\"generality\":\"G\",\"module\":\"Probe\",\"plane\":\"F\",\"selector\":\"\",\"subdomain\":\"\",\"tag\":\"\",\"theory\":\"D5\"}",
        ),
        (
            "yaml",
            "artifact: lean\ndomain: Carrier\ngenerality: G\nmodule: Probe\nplane: F\nselector: ''\nsubdomain: ''\ntag: ''\ntheory: D5\n",
        ),
    ] {
        row!(
            out,
            RouteTests,
            ManifestLoaderRejectsPresentButEmptySubdomain,
            [("_", encoding), ("manifest", manifest)],
            move |_| routes::invalid_input(manifest, "subdomain must not be empty")
        );
    }
    for (plane, domain, module, selector, artifact, tag) in [
        ("C", "2026-07-11", "round-168", "", "markdown", ""),
        ("L", "Notes", "sample2026paper", "", "markdown", ""),
        ("P", "Papers", "D5-P001", "", "recipe", ""),
        ("E", "kernels", "Probe", "result", "json", ""),
    ] {
        row!(
            out,
            RouteTests,
            ManifestLoaderRejectsSubdomainForNonFormalManifestShapes,
            [
                ("plane", plane),
                ("domain", domain),
                ("module", module),
                ("selector", selector),
                ("artifact", artifact),
                ("tag", tag)
            ],
            move |ctx| routes::nonformal(
                ctx,
                (plane, domain, module, selector, artifact, tag),
                true
            )
        );
    }
    row!(
        out,
        RouteTests,
        RouteRejectsUninstantiatedTheoryAndDanglingArtifactReference,
        [],
        routes::unroutable
    );
    row!(
        out,
        RouteTests,
        RouteRejectsLibrarySplitBucketOutsideControlledDomains,
        [],
        routes::uncontrolled
    );
    row!(
        out,
        RouteTests,
        ManifestLoaderRejectsUnknownOrMissingKeys,
        [],
        routes::keys
    );
}
fn strict(out: &mut Vec<Case>) {
    for (pattern, value, admitted) in [
        ("strict/**/*.lean", "strict/OmegaInit.lean", true),
        (
            "strict/**/*.lean",
            "strict/OmegaMathlib/Logic/Function/Defs.lean",
            true,
        ),
        ("strict/**/*.lean", "strict/OmegaInit/Prelude.md", false),
        ("strict/**", "strict/OmegaInit/Prelude.olean", false),
        ("strict/tool.py", "strict/tool.py", false),
        ("other/**/*.lean", "other/OmegaInit.lean", false),
    ] {
        row!(
            out,
            StrictSourcePathTests,
            OnlyRegisteredLeanSourcesAreAdmitted,
            [
                ("pattern", pattern),
                ("value", value),
                ("admitted", admitted)
            ],
            move |ctx| fixture::strict(
                ctx,
                pattern,
                value,
                admitted,
                "truth",
                "content",
                "lean-build"
            )
        );
    }
    for (kind, plane, verifier) in [
        ("program", "content", "lean-build"),
        ("truth", "judge", "lean-build"),
        ("truth", "content", "developer"),
    ] {
        row!(
            out,
            StrictSourcePathTests,
            TheRegistrationMustDescribeLeanVerifiedTruth,
            [("kind", kind), ("plane", plane), ("verifier", verifier)],
            move |ctx| fixture::strict(
                ctx,
                "strict/**/*.lean",
                "strict/OmegaInit.lean",
                false,
                kind,
                plane,
                verifier
            )
        );
    }
}
fn types(out: &mut Vec<Case>) {
    for value in [
        "Blueprint/Trureturing.Content.csproj",
        "Blueprint/Another.Content.csproj",
        "Blueprint/trureturing.content.csproj",
        "Blueprint/Program.cs",
        "Blueprint/packages.lock.json",
    ] {
        row!(
            out,
            TypeModelTests,
            BlueprintContentCompositionBuildFilesAreClosedWorldRegistered,
            [("value", value)],
            move |ctx| model::content(ctx, value)
        );
    }
    for value in [
        "Blueprint/D5/Foo.csproj",
        "Blueprint/random.txt",
        "Blueprint/sub/x.csproj",
        "Blueprint/Trureturing.Content.sln",
        "Blueprint/Trureturing.Content.slnx",
        "Blueprint/D5/Trureturing.Content.csproj",
        "Blueprint/FOO.CSPROJ",
        "Blueprint/Foo.csproj.bak",
        "Blueprint/.csproj",
        "Blueprint/Directory.Build.props",
        "Blueprint/Directory.Build.targets",
        "Blueprint/NuGet.Config",
        "Blueprint/.editorconfig",
        "Blueprint/Main.cs",
    ] {
        row!(
            out,
            TypeModelTests,
            BlueprintContentCompositionBuildFileNeighborsRemainSl000Blocked,
            [("value", value)],
            move |ctx| model::blocked(ctx, value)
        );
    }
    row!(
        out,
        TypeModelTests,
        BlueprintCompositionRootAllowsOnlyOneDirectProject,
        [],
        model::composition
    );
    row!(
        out,
        TypeModelTests,
        BlueprintCompositionRootUsesOrdinalExtensionAndRejectsDirectoryShape,
        [],
        model::ordinal
    );
    row!(
        out,
        TypeModelTests,
        ProblemPoolCandidateIsClosedWorldRegisteredButNotASemanticTarget,
        [],
        move |ctx| model::content(ctx, "Problems/wall-sun-sun-golden-unit-lift.md")
    );
    for value in [
        "Problems/sub/x.md",
        "Problems/index.json",
        "Problems/Foo.md",
        "Problems/wall-sun-sun.md.bak",
        "Problems/.md",
        "ProblemsX/a.md",
    ] {
        row!(
            out,
            TypeModelTests,
            ProblemPoolPathGrammarRejectsNoncanonicalNeighbors,
            [("value", value)],
            move |ctx| model::blocked(ctx, value)
        );
    }
    row!(
        out,
        TypeModelTests,
        RetiredDigestionProjectionPathIsRejected,
        [],
        move |ctx| model::blocked(ctx, "Generated/echo-residuals/source-a.md")
    );
    row!(
        out,
        TypeModelTests,
        RetiredFormalizationReceiptResidenceIsRejected,
        [],
        move |ctx| model::blocked(
            ctx,
            "Meta/Digestion/formalizations/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.v1.json"
        )
    );
    for relative in [
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/extra",
    ] {
        row!(
            out,
            TypeModelTests,
            DigestionCasPathGrammarRejectsNoncanonicalNeighbors,
            [("relative", relative)],
            move |ctx| model::invalid_path(ctx, &format!("Meta/Digestion/atoms/sha256/{relative}"))
        );
    }
    row!(
        out,
        TypeModelTests,
        GidRejectsUnsafeMachineCharacters,
        [],
        move |_| model::invalid_gid("D5/S0/Carrier/Ring@bad")
    );
    row!(
        out,
        TypeModelTests,
        RepoPathRejectsTraversalAndBackslashes,
        [],
        model::paths
    );
    row!(
        out,
        TypeModelTests,
        RuleAndCaseIdsAreClosedByGrammar,
        [],
        model::codes
    );
    for (number, expected) in [
        (5, false),
        (23, true),
        (24, false),
        (25, true),
        (26, true),
        (27, false),
        (28, true),
        (29, true),
        (30, true),
        (31, true),
        (32, true),
        (33, true),
        (34, true),
    ] {
        row!(
            out,
            TypeModelTests,
            RuleIdKnownDomainPreservesIntentionalGapsAndUpperBoundary,
            [("number", number), ("expected", expected)],
            move |_| model::known(number, expected)
        );
    }
    row!(
        out,
        TypeModelTests,
        ValidationProfilesAreAClosedUnion,
        [],
        model::profiles
    );
    for (text, path) in [
        ("D5/S0/Carrier/Ring", "D5/S0/Carrier/Ring.lean"),
        (
            "D5/S0/Carrier/Algebra/Ring",
            "D5/S0/Carrier/Algebra/Ring.lean",
        ),
        (
            "D5/S0/Carrier/Algebra/Graded/Ring",
            "D5/S0/Carrier/Algebra/Graded/Ring.lean",
        ),
        (
            "D5/S0/Carrier/Algebra/Graded/Filtered/Ring",
            "D5/S0/Carrier/Algebra/Graded/Filtered/Ring.lean",
        ),
        (
            "D5/S0/Carrier/Algebra/Carrier/Ring",
            "D5/S0/Carrier/Algebra/Carrier/Ring.lean",
        ),
        (
            "D5/S0/Carrier/Algebra/Algebra",
            "D5/S0/Carrier/Algebra/Algebra.lean",
        ),
        (
            "D5/S0/Carrier/Algebra/Graded/Ring.norm_mul",
            "D5/S0/Carrier/Algebra/Graded/Ring.lean",
        ),
        (
            "D5/B/S0/Carrier/Algebra/Graded/Ring",
            "Blueprint/D5/S0/Carrier/Algebra/Graded/Ring.md",
        ),
        (
            "D5/E/S0/Carrier/Algebra/Graded/Ring.result--json",
            "Evidence/D5/S0/Carrier/Algebra/Graded/Ring.result.json",
        ),
        ("D5/S0/Carrier/Ring.norm_mul", "D5/S0/Carrier/Ring.lean"),
        (
            "D5/S1/Dynamics/TridiagonalSweeps/TokenDampedSweepContraction.Bα",
            "D5/S1/Dynamics/TridiagonalSweeps/TokenDampedSweepContraction.lean",
        ),
        (
            "D5/S1/Dynamics/TridiagonalSweeps/TokenDampedSweepContraction.Mα",
            "D5/S1/Dynamics/TridiagonalSweeps/TokenDampedSweepContraction.lean",
        ),
        ("D5/S0/Carrier/Ring.αmap_2", "D5/S0/Carrier/Ring.lean"),
        ("D5/B/S0/Carrier/Ring", "Blueprint/D5/S0/Carrier/Ring.md"),
        (
            "D5/E/S0/Carrier/Ring.result--json",
            "Evidence/D5/S0/Carrier/Ring.result.json",
        ),
        (
            "D5/E/experiments/D5-X0001.spec--yaml",
            "Evidence/D5/experiments/D5-X0001.spec.yaml",
        ),
        ("D5/C/2026-07-11/r168", "Chronicle/2026/07/11-r168.md"),
        (
            "D5/L/bellissard1992gap",
            "Library/notes/bellissard1992gap.md",
        ),
        (
            "D5/L/Weil/sample2026paper",
            "Library/Weil/sample2026paper.md",
        ),
        ("D5/P/D5-P001", "Papers/recipes/D5-P001.yaml"),
        (
            "D5/P/D5-P001--frozen",
            "Papers/frozen/D5-P001/manifest.sha256",
        ),
    ] {
        row!(
            out,
            TypeModelTests,
            GidAndTargetAreCanonicalTwoWayMappings,
            [("text", text), ("path", path)],
            move |_| model::mapping(text, path)
        );
    }
    row!(
        out,
        TypeModelTests,
        ThreeSegmentFormalGidRetainsItsExactBytes,
        [],
        move |_| model::mapping("D5/S0/Carrier/Probe", "D5/S0/Carrier/Probe.lean")
    );
    for text in [
        "D5/E/../Ring.result--json",
        "D5/E/./Ring.result--json",
        "D5/E/foo//Ring.result--json",
        "D5/E/S0/Carrier/Ring--json",
        "D5/B/S0/Carrier/Ring.declaration",
        "D5/L/NOTES/sample2026paper",
        "D5/L/Notes/sample2026paper",
        "D5/L/zeros/sample2026paper",
        "D5/L/Weil/sample2026paper/extra",
        "D8/S0/Carrier/Ring",
        "D5/S0/Carrier/Carrier/Ring",
        "D5/S0/Carrier/Algebra/Algebra/Ring",
        "D5/S0/Carrier/Algebra/Graded/Graded/Ring",
        "D5/S0/Carrier/algebra/Graded/Ring",
        "Dα/S0/Carrier/Ring.Bα",
        "D5/Sα/Carrier/Ring.Bα",
        "D5/S0/Cαrrier/Ring.Bα",
        "D5/S0/Carrier/Algebrα/Ring.Bα",
        "D5/S0/Carrier/Ringα.Bα",
        "D5/B/S0/Carrier/Ring.Bα",
        "D5/B/S0/Carrier/Ringα",
        "D5/E/S0/Carrier/Ring.Bα--json",
        "D5/E/S0/Carrier/Ring.result--α",
        "D5/E/values--json",
        "D5/E/values.result--json",
        "D5/E/kernels/Ring.Bα--json",
        "D5/E/experiments/D5-X0001.Bα--json",
        "D5/C/2026-07-11/rα",
        "D5/L/bibα",
        "D5/L/Weil/bibα",
        "D5/P/D5-P001--α",
        "D5/S0/Carrier/Ring.Bα--json",
        "D5/S0/Carrier/Ring.Bα.extra",
        "D5/S0/Carrier/Ring.Bα/extra",
        "D5/S0/Carrier/Ring..Bα",
        "D5/S0/Carrier/Ring.",
        "D5/S0/Carrier/Ring.2α",
        "D5/S0/Carrier/Ring.Bα-2",
        "D5/S0/Carrier/Ring.Bα'",
        "D5/S0/Carrier/Ring.Bα@",
        "D5/S0/Carrier/Ring.Bα#",
        "D5/S0/Carrier/Ring.Bα:",
        "D5/S0/Carrier/Ring.Bα ",
        "D5/S0/Carrier/Ring.Bα\n",
        "D5/S0/Carrier/Ring.Bα\u{200b}",
        "D5/S0/Carrier/Ring.Bα\u{202e}",
        "D5/S0/Carrier/Ring.Bα\u{301}",
        "D5/S0/Carrier/Ring.Bα١",
        "D5/S0/Carrier/Ring.B😀",
        "D5/S0/Carrier/../Ring.Bα",
        "D5/S0/Carrier//Ring.Bα",
        "D5/S0/Carrier/Carrier/Ring.Bα",
    ] {
        row!(
            out,
            TypeModelTests,
            GidRejectsUnsafeOrNoncanonicalNeighbors,
            [("text", text)],
            move |_| model::invalid_gid(text)
        );
    }
    for (value, expected_gid) in [
        (
            "D5/S0/Carrier/Algebra/Ring.lean",
            "D5/S0/Carrier/Algebra/Ring",
        ),
        (
            "Evidence/D5/S0/Carrier/Algebra/Ring.result.json",
            "D5/E/S0/Carrier/Algebra/Ring.result--json",
        ),
    ] {
        row!(
            out,
            TypeModelTests,
            RepositoryPathPolicyAdmitsFourCoordinateFormalScopeRoundTrips,
            [("value", value), ("expectedGid", expected_gid)],
            move |ctx| model::formal(ctx, value, expected_gid)
        );
    }
    row!(
        out,
        TypeModelTests,
        RepositoryPathPolicyAdmitsFourCoordinateBlueprintDefinitionSource,
        [],
        move |ctx| model::content(ctx, "Blueprint/D5/S0/Carrier/Algebra/Ring.scribe.cs")
    );
    row!(
        out,
        TypeModelTests,
        RepositoryPathPolicyAcceptsFiveCoordinateFormalPathAsAddressShape,
        [],
        move |ctx| model::formal(
            ctx,
            "D5/S0/Carrier/Algebra/Graded/Ring.lean",
            "D5/S0/Carrier/Algebra/Graded/Ring"
        )
    );
    row!(
        out,
        TypeModelTests,
        RepositoryPathPolicyAcceptsFiveCoordinateEvidenceProjection,
        [],
        move |ctx| model::formal(
            ctx,
            "Evidence/D5/S0/Carrier/Algebra/Graded/Ring.result.json",
            "D5/E/S0/Carrier/Algebra/Graded/Ring.result--json"
        )
    );
    row!(
        out,
        TypeModelTests,
        RepositoryPathPolicyRejectsRepeatedAdjacentBucketAtAnyDepth,
        [],
        move |ctx| model::blocked(ctx, "D5/S0/Carrier/Algebra/Algebra/Ring.lean")
    );
    row!(
        out,
        TypeModelTests,
        RepositoryPathPolicyRejectsUncontrolledLibrarySplitBucket,
        [],
        move |ctx| model::invalid_path(ctx, "Library/Unknown/sample2026paper.md")
    );
    row!(
        out,
        TypeModelTests,
        BlueprintDefinitionSourceIsContentButNotASecondSemanticTarget,
        [],
        move |ctx| model::content(ctx, "Blueprint/D5/S1/Digit/Raw.scribe.cs")
    );
    row!(
        out,
        TypeModelTests,
        BlueprintDefinitionSourceStillObeysCanonicalAddressGrammar,
        [],
        move |ctx| model::invalid_path(ctx, "Blueprint/D5/S1/Digit/raw.scribe.cs")
    );
    for value in [
        "tools/TestSupport/StrataLint.ConfigurationTestSupport/TestFileMap.cs",
        "Golden/Projection/x.json",
        "Golden/Frozen/state/D5/S0/Carrier/Ring.lean.json",
    ] {
        row!(
            out,
            TypeModelTests,
            CanonicalGoldenDataResidencesAreClosedWorldRegistered,
            [("value", value)],
            move |ctx| model::content(ctx, value)
        );
    }
    for value in [
        "Golden/other.toml",
        "Golden/values-kernels.toml",
        "Golden/Other/x.json",
        "Golden/Projection/nested/x.json",
        "Golden/Projection/x.toml",
        "Golden/Projection/.json",
        "Golden/Projection/bad.name.json",
        "Golden/Projection/bad+name.json",
        "Golden/Projection/café.json",
        "Golden/Frozen/other/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.json",
        "Golden/Frozen/state/D5/S0/Carrier/Ring.json",
    ] {
        row!(
            out,
            TypeModelTests,
            CanonicalGoldenDataResidencesRejectNoncanonicalNeighbors,
            [("value", value)],
            move |ctx| model::blocked(ctx, value)
        );
    }
    row!(
        out,
        TypeModelTests,
        HarnessGateScriptIsClosedWorldRegisteredAndBootstrapProtected,
        [],
        move |ctx| model::protected(ctx, "tools/scripts/local-harness-gate.sh")
    );
    row!(
        out,
        TypeModelTests,
        MakefileIsClosedWorldRegisteredAndBootstrapProtected,
        [],
        move |ctx| model::protected(ctx, "Makefile")
    );
    row!(
        out,
        TypeModelTests,
        FileMapPolicyIsRegisteredAndBootstrapProtected,
        [],
        move |ctx| model::protected(ctx, "Meta/FILEMAP.toml")
    );
}
