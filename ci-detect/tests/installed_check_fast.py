"""Compare the published structural checks to the three original VSTest assemblies."""
from pathlib import Path
import collections
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

OWNERS = ("StrataLint.Tests", "StrataLint.ArchitectureTests", "StrataLint.WorkflowScript.Tests")
MUTATIONS = (
    ("tools/TestSupport/StrataLint.TestSupport/TemporaryFileSystem.cs", b"System.IO.File.Exists(EnsureTemporaryPath(path))",
     b"System.IO.File.Exists(path)", "TemporaryFileSystemEveryPathBearingApiRoutesThroughEnsureTemporaryPath"),
    ("tools/Architecture/BannedSymbols.Determinism.txt", b"T:System.Diagnostics.Stopwatch;", b"T:Removed.Stopwatch;",
     "DeterminismBanNamesEveryWallClockAndDelaySymbol"),
    ("tools/tests/BannedApiCompileFailProof/BannedApiViolations.cs", b"// banned-api-proof", b"// removed",
     "CompileFailProofMarksEveryExpectedDiagnosticLine"),
)


def results(directory):
    cases = []
    for path in sorted(directory.rglob("*.trx")):
        doc = ET.parse(path)
        definitions = {test.get("id"): test.find("{*}TestMethod") for test in doc.findall(".//{*}UnitTest")}
        for result in doc.findall(".//{*}UnitTestResult"):
            assembly = Path(definitions[result.attrib["testId"]].attrib["codeBase"]).stem
            cases.append((assembly, result.attrib["testName"], result.attrib["outcome"]))
    return sorted(cases)


def qualify(driver, source, binaries, archive, work):
    reference = work / "reference"
    reference.mkdir()
    makefile = (source / "tools/Makefile").read_text()
    declaration, = [line for line in makefile.splitlines() if line.startswith("CHECK_FAST_FILTER :=")]
    selected = declaration.partition(":=")[2].strip()
    with tempfile.TemporaryDirectory(dir=source / "tools/tests") as temp:
        folder = Path(temp)
        for path in binaries.iterdir():
            if path.is_file():
                try:
                    os.link(path, folder / path.name)
                except OSError:
                    shutil.copyfile(path, folder / path.name)
        subprocess.run(["dotnet", "vstest", *[folder / (a + ".dll") for a in OWNERS], "--TestCaseFilter:" + selected,
                        "--logger:trx;LogFileName=baseline.trx", "--ResultsDirectory:" + str(reference)],
                       cwd=source, check=True)
    expected = results(reference)
    assert collections.Counter(a for a, _, _ in expected) == dict(zip(OWNERS, [21, 4, 1]))
    assert all(outcome == "Passed" for _, _, outcome in expected)

    consumer = work / "consumer"
    consumer.mkdir()
    (consumer / "Makefile").write_text(declaration + "\n")
    def run(name):
        directory = work / name
        completed = subprocess.run([driver, "check-fast"], cwd=consumer, capture_output=True,
                                   env=os.environ | {"TEST_RESULTS_DIRECTORY": str(directory)})
        return completed, results(directory)
    def passing(name):
        command, cases = run(name)
        assert command.returncode == 0 and cases == expected, (command.stdout, command.stderr, cases)
        assert b"TEST_EVIDENCE_ACCEPTED evidence=trx executed=26" in command.stdout
    # The HTTP backend discovers executable directories from the real archive layout.
    workspace = work / "mise"
    workspace.mkdir()
    (workspace / "mise.toml").write_text(
        '[tools."http:trureturing-admission"]\nversion = "0.0.1"\n'
        f'url = "{archive.as_uri()}"\nchecksum = "sha256:{hashlib.sha256(archive.read_bytes()).hexdigest()}"\n')
    env = os.environ | {key: str(work / key) for key in ("MISE_DATA_DIR", "MISE_STATE_DIR", "MISE_CACHE_DIR")}
    env.update(MISE_TRUSTED_CONFIG_PATHS=str(workspace), MISE_YES="1", TEST_RESULTS_DIRECTORY=str(work / "mise-results"))
    invocation = ["mise", "--quiet", "-C", workspace]
    subprocess.run([*invocation, "install", "http:trureturing-admission"], env=env, check=True)
    subprocess.run([*invocation, "exec", "http:trureturing-admission", "--", "/usr/bin/env", "-C", consumer,
                    "trureturing-admission", "check-fast"], env=env, check=True)
    assert results(work / "mise-results") == expected
    print("Mise HTTP installation ran the public check-fast entry and matched every original test identity", flush=True)
    passing("installed")
    for name, before, after, failure in MUTATIONS:
        path = consumer / name
        original = (source / name).read_bytes()
        assert before in original
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(original.replace(before, after, 1))
        command, cases = run(failure)
        assert command.returncode == 1 and b"TEST_EVIDENCE_ACCEPTED" not in command.stdout, (failure, command.returncode, command.stdout[-1800:], command.stderr[-1200:], cases)
        assert [case.split(".")[-1] for _, case, outcome in cases if outcome == "Failed"] == [failure], cases
        path.unlink()
    (consumer / "Makefile").write_text(declaration.split("|", 1)[0] + "\n")
    command, cases = run("partial-filter")
    assert command.returncode == 2 and not cases and b"CHECK_FAST_FILTER" in command.stderr
    (consumer / "Makefile").write_text(declaration + "\n")
    passing("restored")
    print("Installed check-fast matched 26 original VSTest cases, three failing inputs, partial filter and recovery", flush=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as scratch:
        qualify(*[Path(arg).resolve() for arg in sys.argv[1:]], Path(scratch))
