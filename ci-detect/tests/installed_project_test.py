"""Qualify the selected projects through the installed Admission HTTP tool."""
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import threading
import xml.etree.ElementTree as ET


EVIDENCE = "StrataLint.TestEvidence.Tests"
ENGINEERING = "StrataLint.Engineering.Tests"
FILTER = "FullyQualifiedName~RequiredIdentityCannotBeReplacedByTrxSelfReporting"
NESTED_FIXTURE = "SingleTargetUsesRegisteredIdentityWithUnrelatedProjectsAndSourcesUnavailable"
NESTED_FILTER = f"({FILTER} | FullyQualifiedName~{NESTED_FIXTURE}) & FullyQualifiedName!~Two Words"
NO_MATCH = "FullyQualifiedName=Documented.Missing.Scenario"
MISSING = "tools/tests/UnknownProject/UnknownProject.csproj"
PLATFORMS = {
    ("Linux", "x86_64"): "linux-x64",
    ("Linux", "aarch64"): "linux-arm64",
    ("Darwin", "arm64"): "macos-arm64",
}


def project(owner):
    return f"tools/tests/{owner}/{owner}.csproj"


def evidence_lines(command):
    return sorted(line for text in (command.stdout, command.stderr) for line in text.splitlines()
                  if line.startswith(("TEST_ASSEMBLY_EVIDENCE_ACCEPTED ", "TEST_EVIDENCE_FAILED ")))


def trx_rows(trx, assemblies):
    doc = ET.parse(trx)
    definitions = {}
    for entry in doc.findall(".//{*}UnitTest"):
        method = entry.find("{*}TestMethod")
        assembly = Path(method.attrib["codeBase"])
        assert assembly == assemblies / assembly.name, method.attrib
        assert Path(entry.attrib["storage"]).name.casefold() == assembly.name.casefold(), entry.attrib
        definitions[entry.attrib["id"]] = assembly.name
    return sorted([definitions[row.attrib["testId"]], row.attrib["testName"], row.attrib["outcome"]]
                  for row in doc.findall(".//{*}UnitTestResult"))


def qualify(archive, url, work, prepared, managed):
    historical = Path(__file__).with_name("documented_project_tests.json")
    cases = json.loads(historical.read_bytes())["cases"]
    current_platform = PLATFORMS[platform.system(), platform.machine()]
    with archive.open("rb") as contents:
        checksum = hashlib.file_digest(contents, "sha256").hexdigest()
    consumer = work / "consumer & tests"
    consumer.mkdir()
    profile = consumer / "mise.toml"

    def selected_profile(version, asset):
        return ('[tools."http:trureturing-admission"]\n'
                f'version = "{version}"\n'
                f'[tools."http:trureturing-admission".platforms.{current_platform}]\n'
                f'url = "{url}/{asset}"\nchecksum = "sha256:{checksum}"\n')

    selected = selected_profile("0.0.1", archive.name)
    profile.write_text(selected)
    scratch = work / "scratch"
    scratch.mkdir()
    env = os.environ | {key: str(work / key) for key in
                        ("MISE_CONFIG_DIR", "MISE_DATA_DIR", "MISE_STATE_DIR", "MISE_CACHE_DIR")}
    env.update(MISE_TRUSTED_CONFIG_PATHS=str(consumer), MISE_YES="1",
               TEST_RESULTS_DIRECTORY="retained results", TMPDIR=str(scratch),
               CI_DOTNET_PREPARED="1", CI_DOTNET_EVIDENCE_PREPARED="1")

    def command(*args, **override):
        return subprocess.run(args, cwd=consumer, env=env | override,
                              capture_output=True, text=True, timeout=90)

    def checked(result):
        assert result.returncode == 0, (result.args, result.returncode, result.stdout, result.stderr)
        return result.stdout.strip()

    def mise(*args, **override):
        return command("mise", "--quiet", *args, **override)

    checked(mise("install", "http:trureturing-admission"))
    driver = Path(checked(mise("which", "trureturing-admission"))).resolve()
    assert driver.is_relative_to(Path(env["MISE_DATA_DIR"]).resolve()), driver
    assemblies = driver.parent / "project-tests/assemblies"
    verifier = driver.parent / "managed/StrataLint.TestEvidence.dll"

    # Bad host sources and a host-local assembly must have no effect.
    for owner in (EVIDENCE, ENGINEERING):
        declaration = consumer / project(owner)
        declaration.parent.mkdir(parents=True)
        declaration.write_text("invalid consumer project")
        (declaration.parent / f"{owner}.dll").write_text("invalid consumer assembly")

    def run(*args, directory="retained results"):
        return mise("exec", "--", "trureturing-admission", "project-test", *args,
                    TEST_RESULTS_DIRECTORY=str(directory))

    results = consumer / env["TEST_RESULTS_DIRECTORY"]

    def invocation(*args, directory=results, expects_trx=True, assembly_dir=assemblies):
        before = set(directory.glob("invocation.*"))
        result = run(*args, directory=directory if directory != results else directory.name)
        fresh = set(directory.glob("invocation.*")) - before
        if expects_trx:
            folder, = fresh
            trx, = folder.glob("*.trx")
            return result, trx, trx_rows(trx, assembly_dir)
        assert not fresh, (args, fresh)
        return result, None, []

    def compare(name, *args, assembly_dir=assemblies):
        original = cases[name]
        result, trx, rows = invocation(*args, expects_trx=name != "missing", assembly_dir=assembly_dir)
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert result.returncode == original["exit"], (name, result.returncode, result.stdout, result.stderr)
        assert (len(rows), digest) == (original["rows"], original["rows_sha256"]), (name, rows)
        assert evidence_lines(result) == original["evidence"], (name, result.stdout, result.stderr)
        return trx

    compare(EVIDENCE, project(EVIDENCE))
    engineering_trx = compare(ENGINEERING, project(ENGINEERING))
    compare("filtered", project(EVIDENCE), "--filter", FILTER)
    compare("no-match", project(EVIDENCE), "--filter", NO_MATCH)
    compare("missing", MISSING)
    print(f"{current_platform}: mise HTTP project-test matched Tools #226 and #229 (45 TestEvidence, 13 Engineering, 1 filtered, 0 no-match)", flush=True)

    for owner in (EVIDENCE, ENGINEERING):
        compare(owner, "--built-assembly", prepared / (owner + ".dll"), assembly_dir=prepared)
    compare("filtered", "--built-assembly", prepared / (EVIDENCE + ".dll"), "--filter", FILTER, assembly_dir=prepared)
    for invalid in (prepared / "Unknown.Tests.dll", consumer / EVIDENCE / (EVIDENCE + ".dll")):
        result, _, _ = invocation("--built-assembly", invalid, expects_trx=False)
        assert result.returncode == 2 and not evidence_lines(result), result

    # Introduce a real regression in a disposable copy of the implementation under test.
    changed = work / "candidate source"
    shutil.copytree(managed, changed, ignore=shutil.ignore_patterns(".git", "bin", "obj", "build"))
    schema = changed / "tools/StrataLint.Engineering/EngineeringProjectSchema.cs"
    original = schema.read_text()
    marker = "manifest.Version != 1 || manifest.Projects is null || manifest.HistoricalProjects is null"
    assert original.count(marker) == 1
    schema.write_text(original.replace(marker, marker.replace("!= 1", "!= 2")))
    changed_output = work / "candidate assemblies"
    checked(command("dotnet", "build", changed / project(ENGINEERING), "-c", "Release",
                    "-p:RestoreLockedMode=true", "-p:UseAppHost=false", f"-p:OutDir={changed_output}/", "-nr:false"))
    assert (changed_output / "StrataLint.Engineering.dll").read_bytes() != (prepared / "StrataLint.Engineering.dll").read_bytes()
    one = "StrataLint.Engineering.Tests.EngineeringProjectSchemaTests.IdentityDecodeRequiresNoSourceInventoryOrDependencyGraph"
    selector = "FullyQualifiedName=" + one
    result, _, failing = invocation("--built-assembly", changed_output / (ENGINEERING + ".dll"),
                                    "--filter", selector, assembly_dir=changed_output)
    assert result.returncode == 1 and failing == [[ENGINEERING + ".dll", one, "Failed"]], (result, failing)
    assert not evidence_lines(result)
    result, _, passing = invocation(project(ENGINEERING), "--filter", selector)
    checked(result)
    assert passing == [[ENGINEERING + ".dll", one, "Passed"]], passing
    print(f"{current_platform}: prepared project tests ran 45 and 13 original cases and caught the candidate schema regression", flush=True)

    result, _, rows = invocation(project(EVIDENCE), "--filter", NESTED_FILTER, directory=work / "absolute results")
    checked(result)
    assert len(rows) == 3 and sum(NESTED_FIXTURE in row[1] for row in rows) == 2, rows
    assert evidence_lines(result) == [f"TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly={EVIDENCE} evidence=trx executed=2"]
    engineering_filter = "FullyQualifiedName~DuplicateAndUnknownWirePropertiesReject"
    result, _, rows = invocation(project(ENGINEERING), "--filter", engineering_filter)
    checked(result)
    row, = rows
    assert row[0] == f"{ENGINEERING}.dll" and row[1].endswith("DuplicateAndUnknownWirePropertiesReject"), rows
    assert evidence_lines(result) == [f"TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly={ENGINEERING} evidence=trx executed=1"]

    # Running the real VSTest SDK command in this directory must see its SDK pin.
    sdk_pin = consumer / "global.json"
    sdk_pin.write_text('{"sdk":{"version":"999.0.100","rollForward":"disable"}}')
    cwd_failure = run(project(ENGINEERING), directory="")
    sdk_pin.unlink()
    assert cwd_failure.returncode != 0 and not evidence_lines(cwd_failure), cwd_failure
    assert str(sdk_pin) in cwd_failure.stdout + cwd_failure.stderr, cwd_failure
    checked(run(project(EVIDENCE), "--filter", FILTER, directory=""))
    assert not list(scratch.rglob("canonical.trx"))

    result = command("dotnet", verifier, "verify-trx", "--results-directory",
                     engineering_trx.parent, "--required-assembly", EVIDENCE)
    assert result.returncode == 2 and evidence_lines(result) == [
        f"TEST_EVIDENCE_FAILED TRX has no executed identity from required assembly {EVIDENCE}"], result
    malformed = work / "wrong total"
    malformed.mkdir()
    doc = ET.parse(engineering_trx)
    doc.find(".//{*}Counters").set("executed", "14")
    doc.write(malformed / "canonical.trx")
    result = command("dotnet", verifier, "verify-trx", "--results-directory", malformed, "--required-assembly", ENGINEERING)
    assert result.returncode == 2 and "TEST_EVIDENCE_FAILED TRX executed count disagrees" in result.stderr, result

    # Simulate an incomplete installation while the consumer still holds both decoys.
    binary = assemblies / f"{EVIDENCE}.dll"
    withheld = binary.with_suffix(".withheld")
    binary.rename(withheld)
    try:
        result, _, _ = invocation(project(EVIDENCE), expects_trx=False)
        assert result.returncode == 2 and "missing installed project-test file:" in result.stderr, result
        compare(ENGINEERING, project(ENGINEERING))
    finally:
        withheld.rename(binary)

    profile.unlink()
    assert mise("which", "trureturing-admission").returncode != 0
    profile.write_text(selected_profile("0.0.2", "partial.tar.gz"))
    failed = mise("install", "http:trureturing-admission")
    assert failed.returncode != 0 and "checksum" in failed.stderr.lower(), failed
    assert mise("which", "trureturing-admission").returncode != 0
    profile.write_text(selected)
    assert Path(checked(mise("which", "trureturing-admission"))).resolve() == driver
    compare("filtered", project(EVIDENCE), "--filter", FILTER)
    print(f"{current_platform}: project-test verified consumer CWD, nested fixtures, off-owner rejection, partial installation, profile withdrawal and restoration", flush=True)


def serve_archive(archive, work, prepared, managed):
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            path = self.path
            requests.append(path)
            with archive.open("rb") as download:
                self.send_response(200)
                if path == "/partial.tar.gz":
                    partial = download.read(65536)
                    self.send_header("Content-Length", str(len(partial)))
                    self.end_headers()
                    self.wfile.write(partial)
                else:
                    assert path == "/" + archive.name, path
                    self.send_header("Content-Length", str(archive.stat().st_size))
                    self.end_headers()
                    shutil.copyfileobj(download, self.wfile)

        def log_message(self, *_):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            qualify(archive, f"http://127.0.0.1:{server.server_port}", work, prepared, managed)
        finally:
            server.shutdown()
            thread.join()
    assert "/" + archive.name in requests and "/partial.tar.gz" in requests, requests


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as scratch:
        archive, prepared, managed = (Path(arg).resolve() for arg in sys.argv[1:])
        serve_archive(archive, Path(scratch).resolve(), prepared, managed)
