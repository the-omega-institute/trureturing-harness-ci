use super::*;
use crate::git_release;

#[test]
fn clear_is_distinct_from_a_valid_nonempty_profile() {
    for changes in [Changes::new(), Changes::from([("README.md".into(), 1)])] {
        let profile = Profile::evaluate(&changes).unwrap();
        let delta = profile.view(&changes);
        assert!(delta.protected().is_none());
        assert!(!delta.bootstrap_affected().unwrap());
        assert!(delta.bootstrap_findings().unwrap().is_empty());
        assert!(!select(Selection::AllProtected, &paths(&changes)).unwrap().0);
    }
}

#[test]
fn each_registered_surface_keeps_its_boundaries_and_comparison() {
    let protected = [
        "tools/A",
        "Meta/FILEMAP.toml",
        "Meta/domains.yaml",
        "D5/Hearts.lean",
        "X/X_Assumptions/Y",
        "META/gOlDeN/A",
        "X/gOlDeN/y",
        "a.sln",
        "a.slnx",
        "a.csproj",
        "A.scribe.cs",
        "Makefile",
        "global.json",
        "Directory.Build.props",
        "Directory.Packages.targets",
        "otherpackages.lock.json",
        "aNUGET.config",
        "lean-toolchain",
        "lakefile.toml",
        "lake-manifest.json",
        ".github/CODEOWNERS",
        ".github/workflows/x",
        ".github/scripts/x",
    ];
    let ordinary = [
        "Tools/A",
        "Meta/filemap.toml",
        "x/Meta/domains.yaml",
        "Hearts.lean",
        "X_Assumptions/Y",
        "Meta/Golden",
        "Golden/X",
        "a.SLN",
        "a.slnxx",
        "a.Csproj",
        "A.scribe.csx",
        "X/Makefile",
        "Global.json",
        "x/Directory.Build.props",
        "Directory.Packages",
        "packages.lock.JSON",
        "NuGet.Confİg",
        "lean-toolchainx",
        "lakefile.tonl",
        "lake-manifest.jsonx",
        ".github/codeowners",
        ".github/workflows",
        "x/.github/scripts/x",
    ];
    assert_eq!(protected.len(), MATCHERS.len());
    assert!(select(Selection::AllProtected, &protected).unwrap().0);
    assert!(!select(Selection::Any, &ordinary).unwrap().0);
    assert_eq!(select(Selection::Collect, &protected).unwrap().1, protected);
}

#[test]
fn copy_provenance_and_pin_survive_only_in_their_original_views() {
    let mut changes = git_release::status(
        b"C100\0Makefile\0plain\0R090\0a.csproj\0b.csproj\0M\0Meta/tools-release.json\0D\0tools/old\0"
    ).unwrap();
    git_release::retire(&mut changes, ["tools/retired.csproj".into()]);
    let profile = Profile::evaluate(&changes).unwrap();
    let delta = profile.view(&changes);
    assert_eq!(delta.raw()[PIN], 1);
    assert_eq!(
        delta.rule_inputs().collect::<Vec<_>>(),
        [
            ("Makefile", 3),
            ("plain", 0),
            ("a.csproj", 2),
            ("b.csproj", 0),
            ("tools/retired.csproj", 2)
        ]
    );
    assert!(!git_release::changed_paths(delta.raw()).any(|path| path == "Makefile"));
    assert!(delta.bootstrap_affected().unwrap());
    assert!(!select(Selection::AllProtected, &paths(&changes)).unwrap().0);
    let expected = ["Makefile", "a.csproj", "b.csproj", "tools/retired.csproj"];
    assert_eq!(delta.protected().unwrap(), expected);
    assert_eq!(
        delta.bootstrap_findings().unwrap(),
        expected.map(|p| (p, "protected-surface change detected (SL-022)"))
    );
}
