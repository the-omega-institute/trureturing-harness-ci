"""Qualify the selected projects through the installed Admission HTTP tool."""
from concurrent.futures import ThreadPoolExecutor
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
CONFIGURATION = "StrataLint.Configuration.Tests"
ENGINE = "StrataLint.Engine.Tests"
ENGINE_FILTER = "FullyQualifiedName~CapacityExcludesOnlyCanonicalProblemPoolPaths"
REPOSITORY_CONTRACT = "StrataLint.RepositoryContract.Tests"
RESOURCE_OBSERVATION = "StrataLint.ResourceObservation.Tests"
REPOSITORY_TOPOLOGY = "StrataLint.RepositoryTopology.Tests"
REPORT_SUPERVISOR = "StrataLint.ReportSupervisor.Tests"
RULES = "StrataLint.Rules.Tests"
RULES_FILTER = "FullyQualifiedName~Sl017AddedModuleWithUnreachableAnchorIsReported"
RUNTIME = "StrataLint.Runtime.Tests"
FILEMAP = "StrataLint.FileMap.Tests"
REPOSITORY_FILEMAP = "StrataLint.RepositoryFileMap.Tests"
REPOSITORY_CONFIGURATION = "StrataLint.RepositoryConfiguration.Tests"
REPOSITORY_CONFIGURATION_FILTER = "FullyQualifiedName~RealRepositoryPolicyHasCanonicalSnapshotFixedPoint"
FILEMAP_FILTER = "FullyQualifiedName~ExactProtectedResidenceCountIsAccepted"
RUNTIME_FILTER = "FullyQualifiedName~SuccessfulProcessOutputIsReturnedWithoutReplacement"
CONFIGURATION_FILTER = "FullyQualifiedName~RouteSkeletonEmitsEditMe"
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
        if assemblies is not None:
            assert assembly == assemblies / assembly.name, method.attrib
        assert Path(entry.attrib["storage"]).name.casefold() == assembly.name.casefold(), entry.attrib
        definitions[entry.attrib["id"]] = assembly.name
    return sorted([definitions[row.attrib["testId"]], row.attrib["testName"], row.attrib["outcome"]]
                  for row in doc.findall(".//{*}UnitTestResult"))


def verify_repository_filemap(driver, prepared, historical_host, work, expected):
    assembly = REPOSITORY_FILEMAP + ".dll"
    project_path = project(REPOSITORY_FILEMAP)
    passing = REPOSITORY_FILEMAP + ".FileMapPolicyTests.CommittedDataFixturesRespectTheProgramResidenceBoundary"
    results = work / "repository-filemap"
    results.mkdir()

    def run(label, args, assembly_dir):
        output = results / label
        trial = subprocess.run([driver, "project-test", *args], cwd=historical_host, capture_output=True, text=True,
                               env=os.environ | {"TEST_RESULTS_DIRECTORY": str(output),
                                                 "TRURETURING_FILEMAP_TEST_CHECKOUT": str(work/"wrong-root")})
        trx, = output.glob("invocation.*/*.trx")
        return trial, trx, trx_rows(trx, assembly_dir)

    installed = driver.parent / "project-tests/assemblies"
    for label, args, source in (("installed", [project_path], installed),
                                ("producer", ["--built-assembly", prepared/assembly], prepared)):
        trial, trx, rows = run(label, args, source)
        assert trial.returncode == 1 and not evidence_lines(trial), (trial.stdout, trial.stderr)
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert (len(rows), digest) == (expected["rows"], expected["rows_sha256"]), rows
        failure, = [r for r in ET.parse(trx).findall(".//{*}UnitTestResult") if r.attrib["outcome"]=="Failed"]
        message = failure.findtext(".//{*}Message")
        assert failure.attrib["testName"] == expected["failure"] and hashlib.sha256(message.encode()).hexdigest() == expected["message_sha256"]
    trial, _, rows = run("filtered", [project_path, "--filter", "FullyQualifiedName="+passing], installed)
    assert trial.returncode == 0 and rows == [[assembly, passing, "Passed"]], (trial.stdout, trial.stderr)
    trial, _, rows = run("empty", [project_path, "--filter", NO_MATCH], installed)
    assert trial.returncode == 2 and rows == [] and evidence_lines(trial)==["TEST_EVIDENCE_FAILED dotnet test executed zero tests"]
    print("Installed RepositoryFileMap matched 50 historical outcomes and the original FILEMAP diagnostic", flush=True)


def verify_repository_contract(driver, prepared, historical_host, work, cases):
    host = work / "repository contract consumer"
    host.mkdir()
    for relative in ("Makefile", ".config/mise/conf.d/reg-interface.toml", ".config/mise/conf.d/scribe.toml",
                     "Meta/lean-deposit-standalone/mise.toml", "Meta/scribe-emit/mise.toml",
                     "Meta/report-prepare-workspace/mise.toml", "Meta/report-prepare/mise.toml",
                     "Meta/scoped-report-workspace/mise.toml", "Meta/frozen-membership/mise.toml"):
        destination = host / relative
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(historical_host / relative, destination)

    def run(label, args, assemblies):
        output = work / ("contract-" + label)
        result = subprocess.run([driver, "project-test", *args], cwd=host, text=True, capture_output=True,
                                env=os.environ | {"TEST_RESULTS_DIRECTORY": str(output),
                                    "TRURETURING_REPOSITORY_CONTRACT_CHECKOUT": str(work / "unselected checkout")})
        trx, = output.glob("invocation.*/*.trx")
        return result, trx_rows(trx, assemblies)

    def compare(label, args, assemblies, expected):
        result, rows = run(label, args, assemblies)
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert result.returncode == expected["exit"], (result.stdout, result.stderr)
        assert (len(rows), digest) == (expected["rows"], expected["rows_sha256"]), rows
        assert evidence_lines(result) == expected["evidence"], result

    project_path = project(REPOSITORY_CONTRACT)
    installed = driver.parent / "project-tests/assemblies"
    assembly = REPOSITORY_CONTRACT + ".dll"
    compare("installed", [project_path], installed, cases[REPOSITORY_CONTRACT])
    compare("prepared", ["--built-assembly", prepared / assembly], prepared, cases[REPOSITORY_CONTRACT])
    compare("filtered", [project_path, "--filter", "FullyQualifiedName~DepositWorkflowInvokesRegisteredFreezeCommands"],
            installed, cases["repository-contract-filtered"])
    compare("empty", [project_path, "--filter", NO_MATCH], installed, cases["no-match"])
    profile = host / "Meta/scribe-emit/mise.toml"
    issuer = profile.read_bytes()
    profile.unlink()
    try:
        method = REPOSITORY_CONTRACT + ".CliVerbLinkageTests.ScribeEmissionRemainsVisibleToTheExtractor"
        result, rows = run("missing-profile", [project_path, "--filter", "FullyQualifiedName=" + method], installed)
        assert result.returncode == 1 and rows == [[assembly, method, "Failed"]], result
    finally:
        profile.write_bytes(issuer)
    compare("restored", [project_path], installed, cases[REPOSITORY_CONTRACT])
    print("Installed RepositoryContract matched four historical cases and detected the missing consumer emit profile", flush=True)


def verify_resource_observation(driver, prepared, historical_host, work, cases):
    host = work / "resource observation consumer"
    library = Path("tools/scripts/lib/resource-observation-lib.sh")
    profile = Path("Meta/scoped-report-workspace/mise.toml")
    for path in (library, profile, Path("global.json"), Path("tools/Makefile"), Path("Meta/tools-release.json")):
        destination = host / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(historical_host / path, destination)
    assembly = RESOURCE_OBSERVATION + ".dll"
    logical = project(RESOURCE_OBSERVATION)
    installed = driver.parent / "project-tests/assemblies"
    method = RESOURCE_OBSERVATION + ".ResourceObservationLibraryTests.UnreadableSourcesEmitUnavailableForEveryField"
    filtered = [logical, "--filter", "FullyQualifiedName=" + method]
    env = os.environ | {"MISE_TRUSTED_CONFIG_PATHS": str(host), "MISE_YES": "1",
                        "TRURETURING_RESOURCE_OBSERVATION_LIBRARY": str(work / "unselected")}

    def execute(label, args, assemblies):
        output = work / ("resource-" + label)
        result = subprocess.run([driver, "project-test", *args], cwd=host, text=True, capture_output=True,
                                env=env | {"TEST_RESULTS_DIRECTORY": str(output)})
        reports = list(output.glob("invocation.*/*.trx"))
        if len(reports) != 1:
            raise RuntimeError(f"ResourceObservation {label} returned {result.returncode} and wrote {len(reports)} TRX files\n"
                               f"{result.stdout}\n{result.stderr}")
        return result, trx_rows(reports[0], assemblies)

    def compare(label, args, assemblies, expected):
        result, rows = execute(label, args, assemblies)
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert result.returncode == expected["exit"], (result.stdout, result.stderr)
        assert (len(rows), digest) == (expected["rows"], expected["rows_sha256"]), rows
        assert evidence_lines(result) == expected["evidence"], result

    compare("historical", [logical], installed, cases[RESOURCE_OBSERVATION])
    (host / library).unlink()
    result, rows = execute("missing-library", filtered, installed)
    assert result.returncode == 1 and rows == [[assembly, method, "Failed"]], result
    (host / "tools/Makefile").unlink()
    compare("before-install", [logical], installed, cases[RESOURCE_OBSERVATION])
    (host / "Meta/tools-release.json").unlink()
    compare("installed", [logical], installed, cases[RESOURCE_OBSERVATION])
    compare("prepared", ["--built-assembly", prepared / assembly], prepared, cases[RESOURCE_OBSERVATION])
    compare("filtered", filtered, installed, cases["resource-observation-filtered"])
    compare("empty", [logical, "--filter", NO_MATCH], installed, cases["no-match"])
    (host / profile).unlink()
    result = subprocess.run([driver, "project-test", *filtered], cwd=host, text=True, capture_output=True, env=env)
    assert result.returncode != 0 and str(profile) in result.stderr, result
    shutil.copyfile(historical_host / profile, host / "mise.toml")
    (host / profile).write_text('[vars]\nlocal_marker = "1"\n')
    result = subprocess.run([driver, "project-test", *filtered], cwd=host, text=True, capture_output=True, env=env)
    assert result.returncode != 0 and "missing http:trureturing-compiled-judge-runtime version" in result.stderr, result
    shutil.copyfile(historical_host / profile, host / profile)
    compare("restored", [logical], installed, cases[RESOURCE_OBSERVATION])
    print("Installed ResourceObservation matched the original suite with both library owners", flush=True)


def verify_repository_topology(driver, prepared, historical_host, work, cases):
    host = work / "repository topology consumer"
    host.mkdir()
    subprocess.run(["git", "init", "-q", host], check=True)
    materials = ["global.json", "Directory.Packages.props", "Meta/domains.yaml", "Meta/engineering-projects.json",
                 "Meta/admission-selftest/source.json"]
    materials.extend(p.relative_to(historical_host) for p in (historical_host / "Meta").glob("FILEMAP*.toml"))
    for path in materials:
        destination = host / path
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(historical_host / path, destination)
    subprocess.run(["git", "-C", host, "add", "."], check=True)
    installed = driver.parent / "project-tests/assemblies"
    assembly = REPOSITORY_TOPOLOGY + ".dll"
    logical = project(REPOSITORY_TOPOLOGY)
    registration = REPOSITORY_TOPOLOGY + ".EngineeringProjectRegistrationTests.CurrentRepositoryCompileInputsExpandOnlyExplicitExistingMaterials"
    filtered = [logical, "--filter", "FullyQualifiedName=" + registration]
    env = os.environ | {"TRURETURING_REPOSITORY_TOPOLOGY_CHECKOUT": str(work / "unselected checkout"),
                        "TRURETURING_REPOSITORY_TOPOLOGY_ADMISSION": str(work / "unselected admission")}

    def run(label, args, assemblies=installed):
        output = work / ("topology-" + label)
        result = subprocess.run([driver, "project-test", *args], cwd=host, capture_output=True, text=True,
                                env=env | {"TEST_RESULTS_DIRECTORY": str(output)})
        trx, = output.glob("invocation.*/*.trx")
        return result, trx_rows(trx, assemblies)

    def compare(label, args, expected, assemblies=installed):
        result, rows = run(label, args, assemblies)
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert result.returncode == expected["exit"], (result.stdout, result.stderr)
        assert (len(rows), digest) == (expected["rows"], expected["rows_sha256"]), rows
        assert evidence_lines(result) == expected["evidence"], result

    compare("installed", [logical], cases[REPOSITORY_TOPOLOGY])
    compare("prepared", ["--built-assembly", prepared / assembly], cases[REPOSITORY_TOPOLOGY], prepared)
    compare("filtered", filtered, cases["repository-topology-filtered"])
    compare("empty", [logical, "--filter", NO_MATCH], cases["no-match"])
    manifest = host / "Meta/engineering-projects.json"
    saved = manifest.read_bytes()
    altered = json.loads(saved)
    altered["projects"][0]["include"].append("tools/StrataLint.Cli/AbsentExpectedInput.cs")
    manifest.write_text(json.dumps(altered))
    result, rows = run("damaged-registration", filtered)
    assert result.returncode == 1 and rows == [[assembly, registration, "Failed"]], result
    assert "AbsentExpectedInput.cs" in result.stdout + result.stderr, result
    manifest.write_bytes(saved)
    domain = host / "Meta/domains.yaml"
    saved = domain.read_bytes()
    domain.unlink()
    selftest = REPOSITORY_TOPOLOGY + ".ProductionEnvironmentTests.SelfTestIsByteStableAcrossTwoPasses"
    result, rows = run("missing-domain", [logical, "--filter", "FullyQualifiedName=" + selftest])
    assert result.returncode == 1 and rows == [[assembly, selftest, "Failed"]], result
    domain.write_bytes(saved)
    compare("restored", [logical], cases[REPOSITORY_TOPOLOGY])
    print("Installed RepositoryTopology matched 19 historical cases and detected missing compile and selftest inputs", flush=True)


def verify_report_supervisor(driver, prepared, historical_host, work, cases):
    host = work / "report supervisor consumer"
    host.mkdir()
    profile = Path("Meta/scoped-report-workspace/mise.toml")
    for name in (profile, Path("global.json")):
        (host / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(historical_host / name, host / name)
    logical = project(REPORT_SUPERVISOR)
    assembly = REPORT_SUPERVISOR + ".dll"
    installed = driver.parent / "project-tests/assemblies"
    inputs = driver.parent / "project-tests/report-supervisor/inputs"
    env = os.environ | {"MISE_TRUSTED_CONFIG_PATHS": str(host), "MISE_YES": "1"}
    for key in ("TRURETURING_REPORT_SUPERVISOR_WORKSPACE", "TRURETURING_REPORT_RUNNER_CONTRACTS", "TRURETURING_REPORT_RUNNER_INPUTS"):
        env[key] = str(work / "unselected")

    def run(label, args, assemblies=installed):
        folder = work / ("supervisor-" + label)
        result = subprocess.run([driver, "project-test", *args], cwd=host, capture_output=True, text=True,
                                env=env | {"TEST_RESULTS_DIRECTORY": str(folder)})
        trx, = folder.glob("invocation.*/*.trx")
        return result, trx_rows(trx, assemblies)

    def check(label, args, name, assemblies=installed):
        result, rows = run(label, args, assemblies)
        expected = cases[name]
        assert result.returncode == expected["exit"], (result.stdout, result.stderr)
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert len(rows) == expected["rows"] and digest == expected["rows_sha256"], rows
        assert evidence_lines(result) == expected["evidence"], result

    filtered = [logical, "--filter", "FullyQualifiedName~MissingScopeFailsClosed"]
    diagnostics = [logical, "--filter", "FullyQualifiedName~OptInObservationPreservesBusinessAndReapsObservers"]
    check("installed", [logical], REPORT_SUPERVISOR)
    check("prepared", ["--built-assembly", prepared / assembly], REPORT_SUPERVISOR, prepared)
    check("filtered", filtered, "report-supervisor-filtered")
    check("empty", [logical, "--filter", NO_MATCH], "no-match")

    # An installed historical checkout supplies its real observer and dispatch modules.
    for path in (Path("Meta/tools-release.json"), Path("tools/Makefile")):
        (host / path).parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(historical_host / path, host / path)
    scripts = [path.relative_to(inputs) for path in sorted(inputs.rglob("*.py"))]
    scripts.extend(Path("tools/scripts") / path for path in ("report/report-supervisor.sh", "report/report-consumer.sh",
                                                            "lib/resource-observation-lib.sh"))
    for path in scripts:
        (host / path).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(historical_host / path, host / path)
    check("original-inputs", [logical], REPORT_SUPERVISOR)
    (host / "tools/scripts/report/runner-diagnostics.py").unlink()
    result, rows = run("missing-observer", diagnostics)
    assert result.returncode == 1 and len(rows) == 13 and any(row[2] == "Failed" for row in rows), result
    (host / "tools/Makefile").unlink()
    dispatch = inputs / "tools/scripts/worktree/lean_pr_cache.py"
    saved = dispatch.read_bytes()
    try:
        dispatch.unlink()
        result, rows = run("missing-dispatch", diagnostics)
        failed = [row[1] for row in rows if row[2] == "Failed"]
        assert result.returncode == 1 and len(failed) == 1 and "test_dispatch_adds_diagnostics" in failed[0], result
        assert "No module named 'lean_pr_cache'" in result.stdout + result.stderr, result
    finally:
        dispatch.write_bytes(saved)
    (host / "Meta/tools-release.json").unlink()
    check("restored", [logical], REPORT_SUPERVISOR)
    print("Installed ReportSupervisor matched 89 original cases and detected missing observer and PR dispatch inputs", flush=True)


def verify_header_script(driver, prepared, historical_host, work, cases):
    owner = "StrataLint.HeaderScript.Tests"
    logical = project(owner)
    assembly = owner + ".dll"
    binaries = driver.parent / "project-tests/assemblies"
    script = Path("tools/scripts/agent/header-check.sh")
    capacity = Path("tools/StrataLint.Engine/Rules/RepositoryRules.Structure.cs")
    sample = Path("D5/S3/Arith/Congruence/SchulteHalfFactorialPrimeCriterion.lean")
    host = work / "header check consumer"
    for path in (script, capacity, sample, Path("tools/Makefile"), Path("Meta/tools-release.json")):
        dest = host / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(historical_host / path, dest)
    subprocess.run(["git", "init", "--quiet", host], check=True)
    env = os.environ | {"TRURETURING_HEADER_CHECK_ROOT": str(work / "unselected installation")}

    def project_trial(label, args, source, expected):
        folder = work / ("header-" + label)
        proc = subprocess.run([driver, "project-test", *args], cwd=host, env=env | {"TEST_RESULTS_DIRECTORY": str(folder)},
                              text=True, capture_output=True)
        trx, = folder.glob("invocation.*/*.trx")
        rows = trx_rows(trx, source)
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert proc.returncode == expected["exit"], (proc.stdout, proc.stderr)
        assert (len(rows), digest) == (expected["rows"], expected["rows_sha256"]), rows
        assert evidence_lines(proc) == expected["evidence"]

    original = subprocess.run(["/bin/bash", host / script, sample], cwd=host, capture_output=True)
    assert original.returncode == 0 and "全部合规".encode() in original.stdout
    project_trial("archive", [logical], binaries, cases[owner])
    # The HeaderScript test assembly has a historical shell fixture. Withhold it
    # while exercising the released user's command so delegation cannot pass.
    fixture = driver.parent / "header-check" / script
    candidate = host / sample
    historical = candidate.read_bytes()
    invalid = historical.replace(b"   utility: none", b"   utility:none")
    six = historical.replace(b"   utility: none\n", b"")
    assert len({historical, invalid, six}) == 3
    cases_to_compare = [
        ([sample], historical, 0),
        ([sample], invalid, 1),
        ([sample], six, 0),
        ([sample, "absent.lean"], historical, 1),
        (["--dirs", sample.parent, "unused bucket"], historical, 0),
        ([], historical, 2),
        (["--dirs"], historical, 2),
    ]
    saved_fixture = fixture.with_name("withheld-header-fixture")
    fixture.rename(saved_fixture)
    try:
        for options, content, expected in cases_to_compare:
            candidate.write_bytes(content)
            before = subprocess.run(["/bin/bash", host / script, *options], cwd=host, capture_output=True)
            after = subprocess.run([driver, "header-check", *options], cwd=host, capture_output=True)
            assert before.returncode == after.returncode == expected
            assert (before.stdout, before.stderr) == (after.stdout, after.stderr)
    finally:
        saved_fixture.rename(fixture)
        candidate.write_bytes(historical)
    shutil.rmtree(host / "tools")
    (host / "Meta/tools-release.json").unlink()
    def check_file():
        observed = subprocess.run([driver, "header-check", sample], cwd=host, capture_output=True)
        return observed.returncode, observed.stdout, observed.stderr
    baseline = original.returncode, original.stdout, original.stderr
    assert check_file() == baseline
    directory_test = subprocess.run([driver, "header-check", "--selftest"], cwd=host, capture_output=True)
    assert directory_test.returncode == 0 and "全部通过".encode() in directory_test.stdout and not directory_test.stderr
    project_trial("installed", [logical], binaries, cases[owner])
    project_trial("prepared", ["--built-assembly", prepared / assembly], prepared, cases[owner])
    project_trial("filtered", [logical, "--filter", "FullyQualifiedName~HeaderCheckScriptRejectsUtilityWithoutSpaceAfterColon"],
                  binaries, cases["header-script-filtered"])
    project_trial("empty", [logical, "--filter", NO_MATCH], binaries, cases["no-match"])
    authority = driver.parent / "header-check" / capacity
    saved = authority.read_bytes()
    try:
        authority.unlink()
        exit_code, stdout, _ = check_file()
        assert exit_code == 1 and b"ArtifactHardLineLimit" in stdout
    finally:
        authority.write_bytes(saved)
    assert check_file() == baseline
    project_trial("restored", [logical], binaries, cases[owner])
    print("Installed HeaderScript matched the historical project and ran the public checker with its capacity source", flush=True)


def verify_instruction_contract(driver, prepared, historical_host, work, cases):
    owner = "StrataLint.InstructionContract.Tests"
    logical = project(owner)
    assembly = owner + ".dll"
    installed = driver.parent / "project-tests/assemblies"
    host = work / "instruction consumer"
    subprocess.run(["git", "init", "--quiet", host], check=True)
    # Use the declarations actually named in this historical skill to exercise Git index membership.
    skill = Path("skills/formal-thinking-and-answer/SKILL.md")
    anchors = [line.split("`")[-2] for line in (historical_host / skill).read_text().splitlines()
               if line.startswith("- `") and "` - `D5/" in line and line.endswith(".lean`")]
    assert anchors
    materials = {skill, Path("CLAUDE.md"), Path("skills/codex-formalize/SKILL.md"), Path("agents/CONTEXT.md"),
                 Path("docs/CONTRIBUTING.md"), Path("docs/develop/spec/golden-ledger-repo-spec.md"), *map(Path, anchors)}
    for relative in materials:
        destination = host / relative
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(historical_host / relative, destination)
    subprocess.run(["git", "add", "--", *sorted(materials)], cwd=host, check=True)

    def run(label, checkout, args, binaries):
        folder = work / ("instructions-" + label)
        env = os.environ | {"TEST_RESULTS_DIRECTORY": str(folder),
                            "TRURETURING_INSTRUCTION_CHECKOUT": str(work / "unused checkout"),
                            "TRURETURING_INSTRUCTION_TOOLS": str(work / "unused tools")}
        result = subprocess.run([driver, "project-test", *args], cwd=checkout, env=env, capture_output=True, text=True)
        trx, = folder.glob("invocation.*/*.trx")
        return result, trx_rows(trx, binaries)

    def compare(label, checkout, args, binaries, expected):
        result, rows = run(label, checkout, args, binaries)
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert result.returncode == expected["exit"], (result.stdout, result.stderr)
        assert (len(rows), digest) == (expected["rows"], expected["rows_sha256"]), rows
        assert evidence_lines(result) == expected["evidence"]

    compare("archive", historical_host, [logical], installed, cases[owner])
    compare("installed", host, [logical], installed, cases[owner])
    compare("prepared", host, ["--built-assembly", prepared / assembly], prepared, cases[owner])
    compare("filtered", host, [logical, "--filter", "FullyQualifiedName~WorktreeDisciplineDoesNotRequireCommittedBlobBeforeDeposit"],
            installed, cases["instruction-contract-filtered"])
    compare("empty", host, [logical, "--filter", NO_MATCH], installed, cases["no-match"])
    method = owner + ".WorktreeRoutingInstructionTests.ReviewSeatsUsePinnedReadsAndAskCallerForAnotherWorktree"
    review = driver.parent / "project-tests/instruction-tools/scripts/agent/openproblem/templates/blocks/review-readonly-block.md"
    saved = review.read_bytes()
    try:
        review.write_text("Removed the pinned-read contract for this comparison.\n")
        result, rows = run("changed-review", host, [logical, "--filter", "FullyQualifiedName=" + method], installed)
        assert result.returncode == 1 and rows == [[assembly, method, "Failed"]]
        compare("checkout-review", historical_host, [logical], installed, cases[owner])
    finally:
        review.write_bytes(saved)
    anchor = anchors[0]
    subprocess.run(["git", "rm", "--cached", "--", anchor], cwd=host, check=True)
    assert (host / anchor).is_file()
    method = owner + ".CodexFormalAnswerSkillTests.CodexFormalAnswerAnchorsResolveToTrackedTheorems"
    result, rows = run("untracked-anchor", host, [logical, "--filter", "FullyQualifiedName=" + method], installed)
    assert result.returncode == 1 and rows == [[assembly, method, "Failed"]]
    subprocess.run(["git", "add", "--", anchor], cwd=host, check=True)
    compare("restored", host, [logical], installed, cases[owner])
    print("Installed InstructionContract matched the historical suite, both Tools owners and the consumer Git index", flush=True)


def verify_cache_project(driver, prepared, historical_host, work, cases):
    owner = "StrataLint.Cache.Tests"
    logical = project(owner)
    assembly = owner + ".dll"
    installed = driver.parent / "project-tests/assemblies"
    clean = work / "cache project consumer"
    manifest = Path("Meta/ci-cache-paths.json")
    (clean / manifest.parent).mkdir(parents=True)
    shutil.copyfile(historical_host / manifest, clean / manifest)

    def compare(label, checkout, args, binaries, expected):
        folder = work / ("cache-project-" + label)
        env = os.environ | {"TEST_RESULTS_DIRECTORY": str(folder)}
        run = subprocess.run([driver, "project-test", *args], cwd=checkout, env=env, capture_output=True, text=True)
        trx, = folder.glob("invocation.*/*.trx")
        rows = trx_rows(trx, binaries)
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert run.returncode == expected["exit"], (label, run.stdout, run.stderr)
        assert (len(rows), digest) == (expected["rows"], expected["rows_sha256"]), (label, rows)
        assert evidence_lines(run) == expected["evidence"], (label, evidence_lines(run))

    compare("archive", historical_host, [logical], installed, cases[owner])
    compare("installed", clean, [logical], installed, cases[owner])
    compare("prepared", clean, ["--built-assembly", prepared / assembly], prepared, cases[owner])
    match = "FullyQualifiedName~NativeArchivePathsComeOnlyFromTheRegisteredLayer"
    compare("filtered", clean, [logical, "--filter", match], installed, cases["cache-project-filtered"])
    compare("empty", clean, [logical, "--filter", NO_MATCH], installed, cases["no-match"])
    selected = clean / manifest
    original = selected.read_bytes()
    try:
        registration = json.loads(original)
        registration["layers"]["project"] = [".lake/packages"]
        selected.write_text(json.dumps(registration))
        folder = work / "cache-project-invalid-registration"
        method = owner + ".LeanCachePublishTests.ActionsInputPartitionUsesPinnedGenerationAndElanKey"
        result = subprocess.run([driver, "project-test", logical, "--filter", "FullyQualifiedName=" + method],
                                cwd=clean, env=os.environ | {"TEST_RESULTS_DIRECTORY": str(folder)}, capture_output=True)
        trx, = folder.glob("invocation.*/*.trx")
        assert result.returncode == 1 and trx_rows(trx, installed) == [[assembly, method, "Failed"]]
    finally:
        selected.write_bytes(original)
    compare("restored", clean, [logical], installed, cases[owner])
    print("Installed Cache matched 27 historical cases, the project-only key selection and the consuming cache registration", flush=True)


def verify_native_cache(driver, prepared, historical_host, work, cases):
    owner = "StrataLint.Cache.Native.Tests"
    assembly = owner + ".dll"
    logical = project(owner)
    installed = driver.parent / "project-tests/assemblies"
    checkout = work / "native cache consumer"
    checkout.mkdir()
    pin = checkout / "lean-toolchain"
    source_pin = historical_host / "lean-toolchain"
    shutil.copyfile(source_pin, pin)
    case = owner + ".NativeCacheReuseTests.MissingTransientSetupFilesDoNotInvalidateCompiledModules"

    def invoke(label, args, assemblies):
        output = work / ("native-cache-" + label)
        env = os.environ | {"TEST_RESULTS_DIRECTORY": str(output)}
        result = subprocess.run([driver, "project-test", *args], cwd=checkout, env=env, text=True, capture_output=True)
        trx, = output.glob("invocation.*/*.trx")
        return result, trx, trx_rows(trx, assemblies)

    def verify(label, args, assemblies, historical):
        result, _, rows = invoke(label, args, assemblies)
        expected = cases[historical]
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert (result.returncode, len(rows), digest) == (expected["exit"], expected["rows"], expected["rows_sha256"]), (label, rows)
        assert evidence_lines(result) == expected["evidence"], result.stdout

    verify("installed", [logical], installed, owner)
    verify("prepared", ["--built-assembly", prepared / assembly], prepared, owner)
    verify("filtered", [logical, "--filter", "FullyQualifiedName=" + case], installed, owner)
    verify("empty", [logical, "--filter", NO_MATCH], installed, "no-match")
    pin.unlink()
    try:
        result, trx, rows = invoke("missing", [logical], installed)
        assert result.returncode == 1 and rows == [[assembly, case, "Failed"]]
        failure, = ET.parse(trx).findall(".//{*}UnitTestResult")
        assert str(pin) in failure.findtext(".//{*}Message", "")
    finally:
        shutil.copyfile(source_pin, pin)
    verify("restored", [logical], installed, owner)
    print("Installed native Cache reproduced the historical Lake no-build test and detected the missing consumer pin", flush=True)


def verify_cache_release(driver, prepared, historical_host, work, cases):
    owner = "StrataLint.Cache.Release.Tests"
    assembly = owner + ".dll"
    logical = project(owner)
    installed = driver.parent / "project-tests/assemblies"
    checkout = work / "cache release consumer"
    for name in ("Makefile", ".config/mise/conf.d/reg-interface.toml", "Meta/ci-cache-paths.json"):
        path = checkout / name
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(historical_host / name, path)

    def run(label, args, binaries, consumer=checkout):
        folder = work / ("cache-release-" + label)
        result = subprocess.run([driver, "project-test", *args], cwd=consumer, text=True, capture_output=True,
                                env=os.environ | {"TEST_RESULTS_DIRECTORY": str(folder), "MISE_TRUSTED_CONFIG_PATHS": str(checkout)})
        trx, = folder.glob("invocation.*/*.trx")
        return result, trx_rows(trx, binaries)

    def compare(label, args, binaries, historical):
        result, rows = run(label, args, binaries)
        expected = cases[historical]
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert (result.returncode, len(rows), digest) == (expected["exit"], expected["rows"], expected["rows_sha256"]), (label, rows)
        assert evidence_lines(result) == expected["evidence"], (label, evidence_lines(result))

    if platform.machine().lower() in ("aarch64", "arm64"):
        family = platform.system().lower()
        historical = cases[owner + "-history-" + family]
        replay, rows = run("archive", [logical], installed, historical_host)
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert historical["exit"] == 2 and replay.returncode == 1, (replay.stdout, replay.stderr)
        assert (len(rows), digest) == (historical["rows"], historical["rows_sha256"]), (
            digest, [row for row in rows if row[2] != "Passed"], replay.stdout, replay.stderr
        )
        assert evidence_lines(replay) == historical["evidence"], evidence_lines(replay)
    compare("installed", [logical], installed, owner)
    compare("prepared", ["--built-assembly", prepared / assembly], prepared, owner)
    filtered = [logical, "--filter", "DisplayName~test_local_assets_still_validate"]
    compare("filtered", filtered, installed, "cache-release-filtered")
    compare("empty", [logical, "--filter", NO_MATCH], installed, "no-match")
    makefile = checkout / "Makefile"
    original = makefile.read_bytes()
    try:
        makefile.write_bytes(b"all:\n\t@false\n")
        result, rows = run("damaged-makefile", [logical, "--filter", "DisplayName~test_candidate_make_publish_only_an"], installed)
        assert result.returncode == 1 and len(rows) == 1 and rows[0][2] == "Failed", (result, rows)
    finally:
        makefile.write_bytes(original)
    compare("restored", [logical], installed, owner)
    print("Installed Cache.Release reproduced the 135 transport cases and detected the damaged consumer Makefile", flush=True)


def verify_playbook_script(driver, prepared, historical_host, work, cases):
    owner = "StrataLint.PlaybookScript.Tests"
    assembly = owner + ".dll"
    logical = project(owner)
    installed = driver.parent / "project-tests/assemblies"
    checkout = work / "playbook consumer"
    for name in ("Makefile", "Meta/lean-deposit/mise.toml", ".config/mise/conf.d/reg-interface.toml"):
        path = checkout / name
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(historical_host / name, path)

    def run(label, args, binaries, consumer=checkout):
        folder = work / ("playbook-" + label)
        result = subprocess.run([driver, "project-test", *args], cwd=consumer, capture_output=True, text=True,
                                env=os.environ | {"TEST_RESULTS_DIRECTORY": str(folder),
                                                  "MISE_TRUSTED_CONFIG_PATHS": str(consumer)}, timeout=300)
        trx, = folder.glob("invocation.*/*.trx")
        return result, trx_rows(trx, binaries)

    def compare(label, args, binaries, key, consumer=checkout):
        result, rows = run(label, args, binaries, consumer)
        expected = cases[key]
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        # Make reports 2 when its historical vstest subprocess reports a failed test.
        status = 1 if key == owner + "-history" and expected["exit"] == 2 else expected["exit"]
        assert (result.returncode, len(rows), digest) == (status, expected["rows"], expected["rows_sha256"]), (label, result.stderr, rows)
        assert evidence_lines(result) == expected["evidence"], (label, evidence_lines(result))

    compare("archive", [logical], installed, owner + "-history", historical_host)
    compare("installed", [logical], installed, owner)
    compare("prepared", ["--built-assembly", prepared / assembly], prepared, owner)
    compare("filtered", [logical, "--filter", "FullyQualifiedName~ExplicitCliEntryRejectsMissingApphostBeforeWorkflow"],
            installed, "playbook-filtered")
    compare("empty", [logical, "--filter", NO_MATCH], installed, "no-match")
    deposit = driver.parent / "project-tests/playbook/trureturing-lean-deposit"
    original = deposit.read_bytes()
    method = owner + ".DepositCoverWorkflowScriptTests.DepositForUnregisteredModuleWritesItsState"
    try:
        deposit.write_bytes(b"#!/bin/sh\nexit 81\n")
        result, rows = run("damaged", [logical, "--filter", "FullyQualifiedName=" + method], installed)
        assert result.returncode == 1 and rows == [[assembly, method, "Failed"]], (result, rows)
    finally:
        deposit.write_bytes(original)
    compare("restored", [logical], installed, owner)
    print("Installed PlaybookScript reproduced the historical cases and passed 32 with the issued deposit command", flush=True)


def verify_declared_template(driver, prepared, historical_host, work, cases):
    owner = "StrataLint.DeclaredTemplate.Tests"
    logical = project(owner)
    assembly = owner + ".dll"
    installed = driver.parent / "project-tests/assemblies"
    checkout = work / "declared template consumer"
    checkout.mkdir()
    for name in ("D5", "Reg", "Golden", "lean-report-inputs.json", "global.json"):
        (checkout / name).symlink_to(historical_host / name)
    absent = checkout / "unavailable reports"
    passing = owner + ".SourceFamilyEvidenceTests.original_torus_compiled_wire_passes_strict_join"

    def run(label, argv, base, binaries):
        folder = work / ("declared-" + label)
        invocation = subprocess.run([driver, "project-test", *argv], cwd=base, capture_output=True, text=True,
                                    env=os.environ | {"TEST_RESULTS_DIRECTORY": str(folder),
                                                      "FOURIER_BRIDGE_SOURCE_ARTIFACTS": str(absent)}, timeout=120)
        trx, = folder.glob("invocation.*/*.trx")
        rows = trx_rows(trx, binaries)
        identities = sorted([result.attrib["testId"], result.attrib["testName"], result.attrib["outcome"]]
                            for result in ET.parse(trx).findall(".//{*}UnitTestResult"))
        return invocation, rows, identities

    for label, args, base, binaries in (
            ("archive", [logical], historical_host, installed), ("installed", [logical], checkout, installed),
            ("prepared", ["--built-assembly", prepared / assembly], checkout, prepared)):
        proc, rows, ids = run(label, args, base, binaries)
        digest = hashlib.sha256(json.dumps(ids, separators=(",", ":")).encode()).hexdigest()
        assert proc.returncode == 1 and not evidence_lines(proc), (label, proc.stdout, proc.stderr)
        assert len(rows) == len(ids) == cases["declared-project-history"]["rows"]
        assert digest == cases["declared-project-history"]["test_ids_sha256"], (label, rows)
    exact = [logical, "--filter", "FullyQualifiedName=" + passing]
    proc, rows, _ = run("selected", exact, checkout, installed)
    assert proc.returncode == 0 and rows == [[assembly, passing, "Passed"]], (proc, rows)
    assert evidence_lines(proc) == [f"TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly={owner} evidence=trx executed=1"]
    proc, rows, _ = run("empty", [logical, "--filter", NO_MATCH], checkout, installed)
    assert proc.returncode == 2 and rows == [] and evidence_lines(proc) == ["TEST_EVIDENCE_FAILED dotnet test executed zero tests"]
    selected = checkout / "lean-report-inputs.json"
    selected.unlink()
    try:
        proc, rows, _ = run("missing-input", exact, checkout, installed)
        assert proc.returncode == 1 and rows == [[assembly, passing, "Failed"]], (proc, rows)
    finally:
        selected.symlink_to(historical_host / selected.name)
    proc, rows, _ = run("restored", exact, checkout, installed)
    assert proc.returncode == 0 and rows == [[assembly, passing, "Passed"]], (proc, rows)
    print("Installed DeclaredTemplate verified 278 historical IDs with missing reports, the selected input refusal and restoration", flush=True)


def verify_cli_integration(driver, prepared, historical_host, work, cases):
    owner = "StrataLint.CliIntegration.Tests"
    assembly = owner + ".dll"
    logical = project(owner)
    installed = driver.parent / "project-tests/assemblies"
    expected = cases["cli-integration-project"]
    checkout = work / "cli integration consumer"
    checkout.mkdir()
    for name in ("global.json", ".editorconfig", "Directory.Build.props", "Directory.Packages.props"):
        shutil.copyfile(historical_host / name, checkout / name)

    def run(label, args, binaries):
        folder = work / ("cli-integration-" + label)
        trial = subprocess.run([driver, "project-test", *args], cwd=checkout, text=True, capture_output=True,
                               env=os.environ | {"TEST_RESULTS_DIRECTORY": str(folder)}, timeout=300)
        trx, = folder.glob("invocation.*/*.trx")
        rows = trx_rows(trx, binaries)
        return trial, rows, ET.parse(trx).findall(".//{*}UnitTestResult")

    for label, args, binaries in (("installed", [logical], installed),
                                  ("prepared", ["--built-assembly", prepared / assembly], prepared)):
        trial, rows, results = run(label, args, binaries)
        assert trial.returncode == 0, (trial.stdout, trial.stderr)
        ids = sorted([r.attrib["testId"], r.attrib["testName"], r.attrib["outcome"]] for r in results)
        assert len(rows) == expected["rows"] and all(row[0] == assembly for row in rows)
        assert hashlib.sha256(json.dumps(ids, separators=(",", ":")).encode()).hexdigest() == expected["test_ids_sha256"]
        marker = f"TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly={owner} evidence=trx executed={expected['evidence_methods']}"
        assert evidence_lines(trial) == [marker], (label, evidence_lines(trial), marker)

    case = owner + ".ScribeSdkAdmissionVerifierTests.MaterializedCandidateReportsSdkDiagnosticBeforeExecutingDefinitions"
    exact = [logical, "--filter", "FullyQualifiedName=" + case]
    trial, rows, _ = run("filtered", exact, installed)
    assert trial.returncode == 0 and rows == [[assembly, case, "Passed"]], (trial, rows)
    trial, rows, _ = run("empty", [logical, "--filter", NO_MATCH], installed)
    assert trial.returncode == 2 and rows == [] and evidence_lines(trial) == ["TEST_EVIDENCE_FAILED dotnet test executed zero tests"]

    config = checkout / ".editorconfig"
    config.unlink()
    trial, rows, results = run("missing", exact, installed)
    assert trial.returncode == 1 and rows == [[assembly, case, "Failed"]], (trial, rows)
    assert str(config) in results[0].findtext(".//{*}Message", "")
    shutil.copyfile(historical_host / config.name, config)
    trial, rows, _ = run("restored", exact, installed)
    assert trial.returncode == 0 and rows == [[assembly, case, "Passed"]], (trial, rows)
    print("Installed CliIntegration passed 83 bound cases, exact selection, missing SDK configuration and restoration", flush=True)


def verify_lean_report_script(driver, prepared, work, cases):
    owner = "StrataLint.LeanReportScript.Tests"
    logical = project(owner)
    assembly = owner + ".dll"
    installed = driver.parent / "project-tests/assemblies"
    expected = cases["lean-report-script-project"]
    checkout = work / "lean report script consumer"
    checkout.mkdir()

    def run(label, args, binaries=installed):
        folder = work / ("lean-report-script-" + label)
        trial = subprocess.run([driver, "project-test", *args], cwd=checkout, text=True, capture_output=True,
                               env=os.environ | {"TEST_RESULTS_DIRECTORY": str(folder)}, timeout=300)
        trx, = folder.glob("invocation.*/*.trx")
        rows = trx_rows(trx, binaries)
        return trial, rows, ET.parse(trx).findall(".//{*}UnitTestResult")

    for label, args, binaries in (("installed", [logical], installed),
                                  ("prepared", ["--built-assembly", prepared / assembly], prepared)):
        trial, rows, results = run(label, args, binaries)
        assert trial.returncode == 0, (trial.stdout, trial.stderr)
        ids = sorted([r.attrib["testId"], r.attrib["testName"], r.attrib["outcome"]] for r in results)
        assert len(rows) == expected["rows"] and all(row[0] == assembly for row in rows)
        assert hashlib.sha256(json.dumps(ids, separators=(",", ":")).encode()).hexdigest() == expected["test_ids_sha256"]
        marker = f"TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly={owner} evidence=trx executed={expected['evidence_methods']}"
        assert evidence_lines(trial) == [marker], (label, evidence_lines(trial), marker)

    for method, relative in (("RecordsInvocationLocalBuildWork", "tools/lean-inspector/build_work.py"),
                             ("JudgeProducerReuseRequiresARunnableBundleAndPreservesFallback",
                              "tools/scripts/workflow/judge-lean-producer.sh")):
        case = owner + ".LeanInspectorScriptTests." + method
        exact = [logical, "--filter", "FullyQualifiedName=" + case]
        trial, rows, _ = run(method + "-selected", exact)
        assert trial.returncode == 0 and rows == [[assembly, case, "Passed"]], (trial, rows)
        selected = driver.parent / "project-tests/cache" / relative
        withheld = selected.with_suffix(".withheld")
        selected.rename(withheld)
        try:
            trial, rows, _ = run(method + "-missing", exact)
            assert trial.returncode == 1 and rows == [[assembly, case, "Failed"]], (trial, rows)
        finally:
            withheld.rename(selected)
        trial, rows, _ = run(method + "-restored", exact)
        assert trial.returncode == 0 and rows == [[assembly, case, "Passed"]], (trial, rows)
    trial, rows, _ = run("empty", [logical, "--filter", NO_MATCH])
    assert trial.returncode == 2 and rows == [] and evidence_lines(trial) == ["TEST_EVIDENCE_FAILED dotnet test executed zero tests"]
    print("Installed LeanReportScript passed 39 historical cases, both inspector refusals and restorations", flush=True)


def verify_worktree_contract(driver, prepared, historical_host, work, cases):
    owner = "StrataLint.WorktreeContract.Tests"
    assembly = owner + ".dll"
    installed = driver.parent / "project-tests/assemblies"
    logical = project(owner)
    reference = cases["worktree-contract-project"]
    expected = reference["platforms"]["macos" if platform.system() == "Darwin" else "linux"]
    checkout = work / "worktree contract consumer"
    checkout.mkdir()
    for name in ("Makefile", "lean-toolchain", "lake-manifest.json", "Reg/lakefile.toml",
                 "Reg/lake-manifest.json", "lean-report-inputs.json"):
        dest = checkout / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(historical_host / name, dest)

    def run(label, args, binaries):
        folder = work / ("worktree-contract-" + label)
        command = subprocess.run([driver, "project-test", *args], cwd=checkout, capture_output=True, text=True,
                                 env=os.environ | {"TEST_RESULTS_DIRECTORY": str(folder)}, timeout=900)
        trx, = folder.glob("invocation.*/*.trx")
        rows = trx_rows(trx, binaries)
        assert all(row[0] == assembly for row in rows)
        results = ET.parse(trx).findall(".//{*}UnitTestResult")
        ids = sorted([r.attrib["testId"], r.attrib["testName"], r.attrib["outcome"]] for r in results)
        assert len(rows) == len(ids)
        return command, ids, results

    for label, args, binaries in (("installed", [logical], installed),
                                  ("prepared", ["--built-assembly", prepared / assembly], prepared)):
        command, ids, _ = run(label, args, binaries)
        assert command.returncode == 1 and len(ids) == expected["rows"], (label, command, ids)
        assert sum(outcome == "Passed" for _, _, outcome in ids) == expected["passed"], (label, ids)
        assert hashlib.sha256(json.dumps(ids, separators=(",", ":")).encode()).hexdigest() == expected["sha256"], ids

    args = [logical, "--filter", "DisplayName~test_stale_reuse_is_immediate"]
    command, selected, _ = run("selected", args, installed)
    assert command.returncode == 0 and len(selected) == 1
    assert selected[0][0] == reference["selected"] and selected[0][2] == "Passed"
    command, empty, _ = run("empty", [logical, "--filter", NO_MATCH], installed)
    assert command.returncode == 2 and empty == [] and evidence_lines(command) == ["TEST_EVIDENCE_FAILED dotnet test executed zero tests"]
    toolchain = checkout / "lean-toolchain"
    original = toolchain.read_bytes()
    try:
        toolchain.unlink()
        command, broken, results = run("missing", args, installed)
        assert command.returncode == 1 and broken == [[*selected[0][:2], "Failed"]], (command, broken)
        assert "lean-toolchain" in results[0].findtext(".//{*}Message", "")
    finally:
        toolchain.write_bytes(original)
    command, restored, _ = run("restored", args, installed)
    assert command.returncode == 0 and restored == selected
    print("Installed WorktreeContract reproduced 47 platform-specific results, the original selection and the missing toolchain", flush=True)


def verify_lean_cache_script(driver, prepared, historical_host, work, cases):
    owner = "StrataLint.LeanCacheScript.Tests"
    assembly = owner + ".dll"
    installed = driver.parent / "project-tests/assemblies"
    reference = cases["lean-cache-script-project"]
    checkout = work / "lean cache script consumer"
    interface = Path(".config/mise/conf.d/reg-interface.toml")
    (checkout / interface).parent.mkdir(parents=True)
    shutil.copy2(historical_host / "Makefile", checkout / "Makefile")

    def run(label, args, binaries=installed):
        folder = work / ("lean-cache-script-" + label)
        result = subprocess.run([driver, "project-test", *args], cwd=checkout, capture_output=True, text=True,
                                env=os.environ | {"TEST_RESULTS_DIRECTORY": str(folder)})
        trx, = folder.glob("invocation.*/*.trx")
        rows = trx_rows(trx, binaries)
        assert all(row[0] == assembly for row in rows)
        ids = sorted((r.attrib["testId"], r.attrib["testName"], r.attrib["outcome"])
                     for r in ET.parse(trx).findall(".//{*}UnitTestResult"))
        return result, ids

    def verify_full(label, args, binaries, expected_exit, expected_hash):
        result, ids = run(label, args, binaries)
        assert result.returncode == expected_exit and len(ids) == 13, (label, result, ids)
        digest = hashlib.sha256(json.dumps(ids, separators=(",", ":")).encode()).hexdigest()
        assert digest == reference[expected_hash], (label, ids)
        return ids

    logical = [project(owner)]
    verify_full("original", logical, installed, 1, "historical_sha256")
    shutil.copy2(historical_host / interface, checkout / interface)
    registered = verify_full("registered", logical, installed, 0, "registered_sha256")
    verify_full("prepared", ["--built-assembly", prepared / assembly], prepared, 0, "registered_sha256")
    selected, = [r for r in registered if r[0] == reference["selected"]]
    result, ids = run("selected", [*logical, "--filter", "FullyQualifiedName=" + selected[1]])
    assert result.returncode == 0 and ids == [selected], (result, ids)
    result, ids = run("empty", [*logical, "--filter", NO_MATCH])
    assert result.returncode == 2 and ids == [] and evidence_lines(result) == [
        "TEST_EVIDENCE_FAILED dotnet test executed zero tests"
    ]
    (checkout / interface).unlink()
    verify_full("rollback", logical, installed, 1, "historical_sha256")
    shutil.copy2(historical_host / interface, checkout / interface)
    verify_full("restored", logical, installed, 0, "registered_sha256")
    print("Installed LeanCacheScript reproduced 13 historical outcomes, the registered interface and its rollback", flush=True)


def verify_scribe_project(driver, historical_host, work, env):
    owner = "StrataLint.Scribe.Tests"
    consumer = work / "scribe consumer"
    subprocess.run(["git", "clone", "--quiet", "--shared", "--no-checkout", historical_host, consumer], check=True)
    revision = subprocess.check_output(["git", "-C", historical_host, "rev-parse", "HEAD"], text=True).strip()
    paths = ["/.editorconfig", "/Directory.Build.props", "/Directory.Packages.props", "/CLAUDE.md", "/lakefile.toml", "/global.json", "/Meta/", "/Golden/Projection/",
             "/Blueprint/**/*.scribe.cs", "/D5/S1/Solenoid/HiddenFiberCompact.lean"]
    subprocess.run(["git", "-C", consumer, "sparse-checkout", "set", "--no-cone", *paths], check=True)
    subprocess.run(["git", "-C", consumer, "checkout", "--quiet", "--detach", revision], check=True)
    (consumer / "Meta/tools-release.json").unlink()
    assert not (consumer / "tools").exists()
    profile = consumer / "Meta/scribe-test-project"
    profile.mkdir()
    manifest = profile / "mise.toml"
    declaration = Path(__file__).with_name("scribe-test-project.toml")
    shutil.copyfile(declaration, manifest)
    env = env | {"MISE_TRUSTED_CONFIG_PATHS": str(consumer),
                 "TRURETURING_SCRIBE_TEST_CHECKOUT": str(work / "wrong inherited checkout")}

    def run(phase, *args):
        folder = work / ("scribe-project-" + phase)
        result = subprocess.run([driver, "project-test", *args], cwd=consumer, capture_output=True, text=True,
                                env=env | {"TEST_RESULTS_DIRECTORY": str(folder)})
        return result, list(folder.glob("invocation.*/*.trx"))

    logical = [project(owner)]
    result, reports = run("full", *logical)
    assert result.returncode == 0, (result.stdout, result.stderr)
    full, = reports
    assert len(trx_rows(full, None)) == 1149
    doc = ET.parse(full)
    cases = sorted((r.attrib["testId"], r.attrib["testName"], r.attrib["outcome"])
                   for r in doc.findall(".//{*}UnitTestResult"))
    assert hashlib.sha256(json.dumps(cases, separators=(",", ":")).encode()).hexdigest() == "ed491b56fd76d6bc7a64c068f5fb76e6f116e01bf6341a0f605a683e6fbe18a7"
    dlls = {Path(method.attrib["codeBase"]) for method in doc.findall(".//{*}TestMethod")}
    dll, = dlls
    assert dll.name == owner + ".dll" and dll.resolve().is_relative_to(Path(env["MISE_DATA_DIR"]).resolve())
    selected = ["--filter", "FullyQualifiedName~ADeletedProjectionLeavesNothingToJudge"]
    for phase, choice in (("filtered", logical), ("prepared", ["--built-assembly", dll])):
        result, reports = run(phase, *choice, *selected)
        report, = reports
        row, = ET.parse(report).findall(".//{*}UnitTestResult")
        assert result.returncode == 0 and (row.attrib["testId"], row.attrib["outcome"]) == ("330e40a2-a813-374d-64c9-31d904d56702", "Passed")
    result, reports = run("empty", *logical, "--filter", NO_MATCH)
    empty, = reports
    assert result.returncode == 2 and not trx_rows(empty, None)
    manifest.unlink()
    result, reports = run("missing-pin", *logical, *selected)
    assert result.returncode != 0 and not reports and "scribe-test-project" in result.stderr
    shutil.copyfile(declaration, manifest)
    result, reports = run("restored", *logical, *selected)
    restored, = reports
    assert result.returncode == 0 and trx_rows(restored, dll.parent) == trx_rows(report, dll.parent)
    print("Installed Scribe project matched all 1149 cases, prepared assembly, filters and profile recovery", flush=True)


def verify_truth_project(driver, historical_host, work, env):
    owner = "Trureturing.Truth.Tests"
    consumer = work / "truth-consumer"
    profile = consumer / "Meta/truth-test-project"
    profile.mkdir(parents=True)
    shutil.copyfile(historical_host / "global.json", consumer / "global.json")
    source_pin = Path(__file__).with_name("truth-test-project.toml")
    manifest = profile / "mise.toml"
    shutil.copyfile(source_pin, manifest)
    env = env | {"MISE_TRUSTED_CONFIG_PATHS": str(consumer)}

    def run(label, *args):
        results = work / ("truth-" + label)
        cmd = subprocess.run([driver, "project-test", project(owner), *args], cwd=consumer,
                             env=env | {"TEST_RESULTS_DIRECTORY": str(results)}, text=True, capture_output=True)
        return cmd, list(results.glob("invocation.*/*.trx"))

    result, files = run("full")
    assert result.returncode == 0, (result.stdout, result.stderr)
    full, = files
    rows = trx_rows(full, None)
    assert len(rows) == 140 and all(row[0] == owner + ".dll" and row[2] == "Passed" for row in rows)
    identities = sorted((row.attrib["testId"], row.attrib["testName"], row.attrib["outcome"])
                        for row in ET.parse(full).findall(".//{*}UnitTestResult"))
    assert hashlib.sha256(json.dumps(identities, separators=(",", ":")).encode()).hexdigest() == (
        "84c1ddbeab0c65d5e7a17fe1e1aa070d5aed677e8e3a1616538e2ccd68903058"
    )
    selected = ["--filter", "FullyQualifiedName~HashHexMatchesKnownSha256Vectors"]
    result, files = run("selected", *selected)
    filtered, = files
    single, = ET.parse(filtered).findall(".//{*}UnitTestResult")
    assert result.returncode == 0 and single.attrib["testId"] == "88203b68-264f-0380-c283-7edc1684feae"
    result, files = run("empty", "--filter", NO_MATCH)
    empty, = files
    assert result.returncode == 2 and not trx_rows(empty, None)
    manifest.unlink()
    result, files = run("unconfigured", *selected)
    assert result.returncode != 0 and not files and "truth-test-project" in result.stderr
    shutil.copyfile(source_pin, manifest)
    result, files = run("restored", *selected)
    restored, = files
    assert result.returncode == 0 and trx_rows(restored, None) == trx_rows(filtered, None)
    print("Installed Scribe Truth assembly reproduced 140 historical tests, one exact match and the empty selection", flush=True)


def verify_script_project(driver, prepared, historical_host, work, reference, owner, directory, checkout_variable,
                          relative, case_filter=None):
    installed = driver.parent / "project-tests/assemblies"
    checkout = work / f"{owner} consumer"
    subprocess.run(["git", "clone", "--quiet", "--shared", "--no-checkout", historical_host, checkout], check=True)
    revision = subprocess.check_output(["git", "-C", historical_host, "rev-parse", "HEAD"], text=True).strip()
    subprocess.run(["git", "checkout", "--quiet", "--detach", revision], cwd=checkout, check=True)
    (checkout / "Meta/tools-release.json").unlink()
    assert not (checkout / "tools").exists()

    def run(label, args, binaries):
        folder = work / (owner + "-" + label)
        command = subprocess.run([driver, "project-test", *args], cwd=checkout, capture_output=True, text=True,
                                 env=os.environ | {"TEST_RESULTS_DIRECTORY": str(folder),
                                                   checkout_variable: str(work / "wrong checkout")})
        trx, = folder.glob("invocation.*/*.trx")
        assert all(r[0] == owner + ".dll" for r in trx_rows(trx, binaries))
        rows = sorted([r.attrib["testId"], r.attrib["testName"], r.attrib["outcome"]]
                      for r in ET.parse(trx).findall(".//{*}UnitTestResult"))
        return command.returncode, rows

    logical = [project(owner)]
    status, full = run("installed", logical, installed)
    assert status == 1, full
    if "rows" in reference:
        expected = {row[0]: row[1:] for row in reference["rows"]}
        actual = {row[0]: row[1:] for row in full}
        different = [(case, expected.get(case), actual.get(case)) for case in sorted(expected.keys() | actual.keys())
                     if expected.get(case) != actual.get(case)]
        assert not different, different
    assert hashlib.sha256(json.dumps(full, separators=(",", ":")).encode()).hexdigest() == reference["sha256"]
    selected, = [row for row in full if row[0] == reference["selected"]]
    condition = ["--filter", case_filter or "FullyQualifiedName=" + selected[1]]
    assert run("prepared", ["--built-assembly", prepared / (owner + ".dll"), *condition], prepared) == (0, [selected])
    assert run("empty", [*logical, "--filter", NO_MATCH], installed) == (2, [])
    candidate = checkout / relative
    candidate.parent.mkdir(parents=True)
    issued = (driver.parent / "project-tests" / directory / relative).read_bytes()
    candidate.write_bytes(issued)
    subprocess.run(["git", "add", "-f", "--", relative], cwd=checkout, check=True)
    assert run("live", [*logical, *condition], installed) == (0, [selected])
    candidate.unlink()
    assert run("missing", [*logical, *condition], installed) == (1, [[*selected[:2], "Failed"]])
    candidate.write_bytes(issued)
    assert run("restored", [*logical, *condition], installed) == (0, [selected])
    print(f"Installed {owner} matched {len(full)} historical cases, a tracked deletion and recovery", flush=True)


def source_project_reference(historical_host, managed, work, owner, count, selected):
    checkout = work / (owner + " source")
    host_revision = subprocess.check_output(["git", "-C", historical_host, "rev-parse", "HEAD"], text=True).strip()
    subprocess.run(["git", "clone", "--quiet", "--shared", "--no-checkout", historical_host, checkout], check=True)
    subprocess.run(["git", "checkout", "--quiet", "--detach", host_revision], cwd=checkout, check=True)
    (checkout / "Meta/tools-release.json").unlink()
    revision = subprocess.check_output(["git", "-C", managed, "rev-parse", "HEAD"], text=True).strip()
    declared = json.loads((Path(__file__).resolve().parents[1] / "admission-source.json").read_bytes())
    assert revision == declared["source"]
    subprocess.run(["git", "fetch", "--quiet", "--depth=1", str(managed), revision], cwd=checkout, check=True)
    subprocess.run(["git", "restore", "--source=" + revision, "--staged", "--worktree", "--", "tools"],
                   cwd=checkout, check=True)
    subprocess.run(["git", "diff", "--exit-code", "--cached", revision, "--", "tools"], cwd=checkout, check=True)
    results = work / (owner + " source results")
    command = ["make", "--no-print-directory", "-C", "tools", "test", "TEST_PROJECT=" + project(owner)]
    env = os.environ | {"TEST_RESULTS_DIRECTORY": str(results)}
    for name in ("TEST_FILTER", "CI_DOTNET_PREPARED", "CI_DOTNET_EVIDENCE_PREPARED", "TRURETURING_TEST_CHECKOUT"):
        env.pop(name, None)
    result = subprocess.run(command, cwd=checkout, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    traces = list(results.glob("invocation.*/*.trx"))
    assert len(traces) == 1, (result.returncode, result.stdout[-5000:])
    doc = ET.parse(traces[0])
    binary_dir = checkout / "tools/tests" / owner / "bin"
    for method in doc.findall(".//{*}TestMethod"):
        assembly = Path(method.attrib["codeBase"])
        assert assembly.name == owner + ".dll" and assembly.is_relative_to(binary_dir)
    rows = sorted([row.attrib["testId"], row.attrib["testName"], row.attrib["outcome"]]
                  for row in doc.findall(".//{*}UnitTestResult"))
    assert len({row[0] for row in rows}) == len(rows) == count
    assert result.returncode == 2 and any(row[2] == "Failed" for row in rows)
    return {"sha256": hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest(),
            "selected": selected, "rows": rows}


def verify_architecture(driver, prepared, historical_host, work, reference):
    owner = "StrataLint.ArchitectureTests"
    host = work / "architecture consumer"
    subprocess.run(["git", "clone", "--quiet", "--no-checkout", "--shared", historical_host, host], check=True)
    revision = subprocess.check_output(["git", "-C", historical_host, "rev-parse", "HEAD"], text=True).strip()
    subprocess.run(["git", "checkout", "--quiet", "--detach", revision], cwd=host, check=True)

    pin = host / "Meta/tools-release.json"
    source = json.loads(pin.read_bytes())["source_sha"]
    pin.unlink()
    assert not (host / "tools").exists()
    inputs = driver.parent / "selftest-sources" / source
    selection = {"source": source, "inventory_sha256": reference["inventory_sha256"]}
    assert hashlib.sha256((inputs / "inventory.json").read_bytes()).hexdigest() == selection["inventory_sha256"]
    profile = host / "Meta/admission-selftest/source.json"
    profile.parent.mkdir(exist_ok=True)
    profile.write_text(json.dumps(selection))
    installed = driver.parent / "project-tests/assemblies"

    def run(label, args, binaries=installed, checkout=host):
        folder = work / ("architecture-" + label)
        env = os.environ | {"TRURETURING_ARCHITECTURE_TEST_CHECKOUT": str(work / "wrong host"),
                            "TEST_RESULTS_DIRECTORY": str(folder)}
        result = subprocess.run([driver, "project-test", *args], cwd=checkout, env=env, capture_output=True, text=True)
        trx, = folder.glob("invocation.*/*.trx")
        rows = trx_rows(trx, binaries)
        assert all(row[0] == owner + ".dll" for row in rows), rows
        document = ET.parse(trx)
        cases = sorted((r.attrib["testId"], r.attrib["testName"], r.attrib["outcome"])
                       for r in document.findall(".//{*}UnitTestResult"))
        return result, cases

    logical = [project(owner)]
    result, cases = run("all", logical)
    assert result.returncode == 0 and len(cases) == reference["rows"], (result, cases)
    assert hashlib.sha256(json.dumps(cases, separators=(",", ":")).encode()).hexdigest() == reference["sha256"], cases
    assert (historical_host / "Meta/tools-release.json").is_file() and (historical_host / "tools/Makefile").is_file()
    with_archive, archive_cases = run("with-archive", logical, checkout=historical_host)
    assert with_archive.returncode == 0 and archive_cases == cases, (with_archive, archive_cases)
    print("Installed ArchitectureTests matched all 53 cases with the Tools archive present and withdrawn", flush=True)
    selected, = [case for case in cases if case[0] == reference["selected"]]
    condition = ["--filter", "FullyQualifiedName=" + selected[1]]
    result, cases = run("prepared", ["--built-assembly", prepared / (owner + ".dll"), *condition], prepared)
    assert result.returncode == 0 and cases == [selected], result
    result, cases = run("empty", [*logical, "--filter", NO_MATCH])
    assert result.returncode == 2 and cases == [], result
    solution = host / "tools/StrataLint.sln"
    assert not solution.parent.exists()
    solution.parent.mkdir()
    digest = json.loads((inputs / "architecture.json").read_bytes())["tools/StrataLint.sln"]
    contents = (driver.parent / "architecture-sources" / digest).read_bytes()
    solution.write_text("invalid candidate solution\n")
    subprocess.run(["git", "add", "-f", "--", "tools/StrataLint.sln"], cwd=host, check=True)
    result, cases = run("candidate-solution", [*logical, *condition])
    assert result.returncode == 1 and cases == [(*selected[:2], "Failed")], (result, cases)
    solution.unlink()
    result, cases = run("missing-solution", [*logical, *condition])
    assert result.returncode == 1 and cases == [(*selected[:2], "Failed")], (result, cases)
    solution.write_bytes(contents)
    result, cases = run("restored", [*logical, *condition])
    assert result.returncode == 0 and cases == [selected], result
    print("Installed ArchitectureTests matched 53 historical cases, checkout overrides and recovery", flush=True)


def qualify(archive, url, work, prepared, managed, historical_host):
    historical = Path(__file__).with_name("documented_project_tests.json")
    cases = json.loads(historical.read_bytes())["cases"]
    additions = json.loads(Path(__file__).with_name("independent_project_regressions.json").read_bytes())
    full_evidence = sorted(additions[EVIDENCE]["evidence"] + additions[ENGINEERING]["evidence"])
    current_platform = PLATFORMS[platform.system(), platform.machine()]
    with archive.open("rb") as contents:
        checksum = hashlib.file_digest(contents, "sha256").hexdigest()
    consumer = work / "consumer & tests"
    consumer.mkdir()
    manifest = consumer / "Meta/FILEMAP.toml"
    manifest.parent.mkdir()
    for path in (historical_host / "Meta").glob("FILEMAP*.toml"):
        shutil.copyfile(path, manifest.parent / path.name)
    domains = consumer / "Meta/domains.yaml"
    shutil.copyfile(historical_host / "Meta/domains.yaml", domains)
    original_manifest = manifest.read_bytes()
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
    verify_repository_filemap(driver, prepared, historical_host, work, cases[REPOSITORY_FILEMAP])
    verify_repository_contract(driver, prepared, historical_host, work, cases)
    verify_resource_observation(driver, prepared, historical_host, work, cases)
    verify_repository_topology(driver, prepared, historical_host, work, cases)
    verify_report_supervisor(driver, prepared, historical_host, work, cases)
    verify_header_script(driver, prepared, historical_host, work, cases)
    verify_instruction_contract(driver, prepared, historical_host, work, cases)
    verify_cache_project(driver, prepared, historical_host, work, cases)
    verify_native_cache(driver, prepared, historical_host, work, cases)
    verify_cache_release(driver, prepared, historical_host, work, cases)
    verify_playbook_script(driver, prepared, historical_host, work, cases)
    verify_declared_template(driver, prepared, historical_host, work, cases)
    verify_cli_integration(driver, prepared, historical_host, work, cases)
    verify_lean_report_script(driver, prepared, work, cases)
    verify_worktree_contract(driver, prepared, historical_host, work, cases)
    verify_lean_cache_script(driver, prepared, historical_host, work, cases)
    verify_architecture(driver, prepared, historical_host, work, cases["architecture-project"])
    verify_script_project(driver, prepared, historical_host, work, cases["workflow-script-project"],
                          "StrataLint.WorkflowScript.Tests", "workflow", "TRURETURING_WORKFLOW_SCRIPT_TEST_CHECKOUT",
                          "tools/scripts/agent/test_xi_quantization.py")
    verify_script_project(driver, prepared, historical_host, work, cases["script-tests-project"],
                          "StrataLint.ScriptTests", "script", "TRURETURING_TEST_CHECKOUT",
                          "tools/tests/StrataLint.ScriptTests/Fixtures/contribution_queue_contract.py")
    reference = source_project_reference(historical_host, managed, work, "StrataLint.Tests", 1737,
                                         "9a28e876-b49b-ce50-cc9b-5e5853f168c9")
    verify_script_project(driver, prepared, historical_host, work, reference, "StrataLint.Tests", "core",
                          "TRURETURING_TEST_CHECKOUT", "tools/scripts/host-cleanup.py")
    lean_reference = source_project_reference(historical_host, managed, work, "StrataLint.Lean.Tests", 111,
                                              "bcb7a7b8-22cf-d757-ac81-532823a282eb")
    verify_script_project(driver, prepared, historical_host, work, lean_reference, "StrataLint.Lean.Tests", "lean",
                          "TRURETURING_TEST_CHECKOUT", "tools/scripts/report/lean-report-selection.py",
                          case_filter="DisplayName~source_and_policy_identity")
    verify_truth_project(driver, historical_host, work, env)
    verify_scribe_project(driver, historical_host, work, env)

    # Bad host sources and a host-local assembly must have no effect.
    for owner in (EVIDENCE, ENGINEERING, CONFIGURATION, RUNTIME, FILEMAP, REPOSITORY_CONFIGURATION, RULES, ENGINE):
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
        expected_evidence = original["evidence"]
        if name in additions:
            extra = [[name + ".dll", method, "Passed"] for method in additions[name]["new_cases"]]
            for observed in extra:
                rows.remove(observed)
            expected_evidence = additions[name]["evidence"]
        digest = hashlib.sha256(json.dumps(rows, separators=(",", ":")).encode()).hexdigest()
        assert result.returncode == original["exit"], (name, result.returncode, result.stdout, result.stderr)
        assert (len(rows), digest) == (original["rows"], original["rows_sha256"]), (name, rows)
        assert evidence_lines(result) == expected_evidence, (name, result.stdout, result.stderr)
        return trx

    evidence_trx = compare(EVIDENCE, project(EVIDENCE))
    engineering_trx = compare(ENGINEERING, project(ENGINEERING))
    compare(FILEMAP, project(FILEMAP))
    compare("filemap-filtered", project(FILEMAP), "--filter", FILEMAP_FILTER)
    compare("no-match", project(FILEMAP), "--filter", NO_MATCH)
    method = FILEMAP + ".FileMapPolicyTests.AcceptedPathIsRejectedByCanonicalFileMapCoverage"
    manifest.write_bytes(b"include = [\n")
    failed, _, rows = invocation(project(FILEMAP), "--filter", "FullyQualifiedName=" + method)
    assert failed.returncode != 0 and rows == [[FILEMAP + ".dll", method, "Failed"]]
    manifest.write_bytes(original_manifest)
    recovered_policy, _, rows = invocation(project(FILEMAP), "--filter", "FullyQualifiedName=" + method)
    assert recovered_policy.returncode == 0 and rows == [[FILEMAP + ".dll", method, "Passed"]]
    print(f"{current_platform}: installed FileMap matched 154 historical cases and detected the damaged consumer manifest", flush=True)
    compare(REPOSITORY_CONFIGURATION, project(REPOSITORY_CONFIGURATION))
    compare("repository-configuration-filtered", project(REPOSITORY_CONFIGURATION), "--filter", REPOSITORY_CONFIGURATION_FILTER)
    compare("no-match", project(REPOSITORY_CONFIGURATION), "--filter", NO_MATCH)
    original_domains = domains.read_bytes()
    domains.write_bytes(b"[invalid YAML")
    rejected, _, rejected_rows = invocation(project(REPOSITORY_CONFIGURATION), "--filter", REPOSITORY_CONFIGURATION_FILTER)
    assert rejected.returncode == 1 and rejected_rows == [[REPOSITORY_CONFIGURATION + ".dll",
        REPOSITORY_CONFIGURATION + ".RepositoryPolicyTests.RealRepositoryPolicyHasCanonicalSnapshotFixedPoint", "Failed"]]
    domains.write_bytes(original_domains)
    compare(REPOSITORY_CONFIGURATION, project(REPOSITORY_CONFIGURATION))
    print(f"{current_platform}: installed RepositoryConfiguration matched four historical cases and detected the damaged domain policy", flush=True)
    rules_trx = compare(RULES, project(RULES))
    identities = sorted([case.attrib["testId"], case.attrib["testName"], case.attrib["outcome"]]
                        for case in ET.parse(rules_trx).findall(".//{*}UnitTestResult"))
    assert hashlib.sha256(json.dumps(identities, separators=(",", ":")).encode()).hexdigest() == additions[RULES]["identities_sha256"]
    compare("rules-filtered", project(RULES), "--filter", RULES_FILTER)
    compare("no-match", project(RULES), "--filter", NO_MATCH)
    print(f"{current_platform}: installed Rules preserved the historical cases, added producer cases and filter results", flush=True)
    engine_trx = compare(ENGINE, project(ENGINE))
    identities = sorted([row.attrib["testId"], row.attrib["testName"], row.attrib["outcome"]]
                        for row in ET.parse(engine_trx).findall(".//{*}UnitTestResult"))
    assert hashlib.sha256(json.dumps(identities, separators=(",", ":")).encode()).hexdigest() == additions[ENGINE]["identities_sha256"]
    compare("engine-filtered", project(ENGINE), "--filter", ENGINE_FILTER)
    compare("no-match", project(ENGINE), "--filter", NO_MATCH)
    manifest.unlink()
    governance = ENGINE + ".SelfTestGovernancePolicyTests.RegisteredDataSourceIsOutsideProgramNamespaceOwnership"
    failed, _, failed_rows = invocation(project(ENGINE), "--filter", "FullyQualifiedName=" + governance)
    assert failed.returncode == 1 and failed_rows == [[ENGINE + ".dll", governance, "Failed"]]
    manifest.write_bytes(original_manifest)
    compare(ENGINE, project(ENGINE))
    print(f"{current_platform}: installed Engine matched the historical case IDs and detected the missing consumer FILEMAP", flush=True)
    compare(RUNTIME, project(RUNTIME))
    compare("runtime-filtered", project(RUNTIME), "--filter", RUNTIME_FILTER)
    compare("no-match", project(RUNTIME), "--filter", NO_MATCH)
    print(f"{current_platform}: installed Runtime matched 35 historical cases, one filtered case and the empty selection", flush=True)
    compare(CONFIGURATION, project(CONFIGURATION))
    compare("configuration-filtered", project(CONFIGURATION), "--filter", CONFIGURATION_FILTER)
    compare("no-match", project(CONFIGURATION), "--filter", NO_MATCH)
    print(f"{current_platform}: installed Configuration matched 219 historical cases, one filtered case and the empty selection", flush=True)
    compare("filtered", project(EVIDENCE), "--filter", FILTER)
    compare("no-match", project(EVIDENCE), "--filter", NO_MATCH)
    compare("missing", MISSING)
    print(f"{current_platform}: mise HTTP project-test matched Tools #226 and #229 (45 TestEvidence, 13 Engineering, 1 filtered, 0 no-match)", flush=True)

    print(f"{current_platform}: the current producer added 1 TestEvidence and 9 Engineering registration cases to the two historical suites", flush=True)
    for owner in (EVIDENCE, ENGINEERING, CONFIGURATION, RUNTIME, FILEMAP, REPOSITORY_CONFIGURATION, RULES, ENGINE):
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
    checked(command("dotnet", "build", changed / ".github/standalone-projects" / ENGINEERING / (ENGINEERING + ".csproj"), "-c", "Release",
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

    combined = consumer / "full solution results"
    combined.mkdir()

    def solution(*args, directory=combined.name, **override):
        return mise("exec", "--", "trureturing-admission", "solution-project-tests",
                    "--results-directory", directory, *args, **override)

    def contribution(*args, exit_code=0, produces=True, assembly_dir=assemblies, **override):
        before = set(combined.iterdir())
        result = solution(*args, **override)
        assert result.returncode == exit_code, (result.args, result.returncode, result.stdout, result.stderr)
        fresh = set(combined.iterdir()) - before
        if not produces:
            assert not fresh, (result, fresh)
            return result, None, []
        trx, = fresh
        assert trx.name.startswith("admission-project-tests-") and trx.suffix == ".trx", trx
        return result, trx, trx_rows(trx, assembly_dir)

    # The contribution must validate its own output even when another
    # solution result in the destination cannot be parsed.
    unrelated = combined / "unrelated.trx"
    unrelated.write_text("unrelated result")
    result, all_trx, rows = contribution()
    assert rows == sorted(trx_rows(evidence_trx, assemblies) + trx_rows(engineering_trx, assemblies)), rows
    assert evidence_lines(result) == full_evidence, result
    assert unrelated.read_text() == "unrelated result"
    unrelated.unlink()

    compound = f"({FILTER} | {NO_MATCH}) & FullyQualifiedName!~Two Words"
    _, external_only, rows = contribution("--filter", compound, directory=combined)
    assert len(rows) == 1 and rows[0][0] == f"{EVIDENCE}.dll" and rows[0][2] == "Passed", rows
    external_only_dir = work / "external-only evidence"
    external_only_dir.mkdir()
    shutil.copyfile(external_only, external_only_dir / external_only.name)
    checked(command("dotnet", verifier, "verify-trx", "--results-directory", external_only_dir))

    _, empty, rows = contribution("--filter", NO_MATCH)
    assert not rows, rows
    empty_dir = work / "empty selection evidence"
    empty_dir.mkdir()
    shutil.copyfile(empty, empty_dir / empty.name)
    result = command("dotnet", verifier, "verify-trx", "--results-directory", empty_dir)
    assert result.returncode == 2 and evidence_lines(result) == ["TEST_EVIDENCE_FAILED dotnet test executed zero tests"], result
    shutil.copyfile(external_only, empty_dir / external_only.name)
    checked(command("dotnet", verifier, "verify-trx", "--results-directory", empty_dir))

    before = set(combined.iterdir())
    with ThreadPoolExecutor(max_workers=2) as executor:
        parallel = [executor.submit(solution, "--filter", compound) for _ in range(2)]
        for invocation_result in parallel:
            checked(invocation_result.result())
    concurrent = set(combined.iterdir()) - before
    assert len(concurrent) == 2, concurrent
    assert all(trx_rows(trx, assemblies) == trx_rows(external_only, assemblies) for trx in concurrent)
    print(f"{current_platform}: HTTP solution contribution matched both historical owners (45+13), validated external-only and zero matches, and published distinct concurrent TRXs", flush=True)

    candidate_products = work / "candidate products"
    candidate_products.mkdir()
    for product in ("StrataLint.Engineering.dll", "StrataLint.TestEvidence.dll", "StrataLint.Runtime.dll"):
        shutil.copyfile(prepared / product, candidate_products / product)
    (candidate_products / f"{ENGINEERING}.dll").write_text("invalid candidate test assembly")
    result, _, candidate_rows = contribution("--candidate-products", candidate_products, assembly_dir=None)
    assert candidate_rows == trx_rows(all_trx, assemblies), candidate_rows
    assert evidence_lines(result) == full_evidence, result
    _, _, rows = contribution("--candidate-products", candidate_products, "--filter", selector,
                              assembly_dir=None)
    assert rows == passing, rows
    shutil.copyfile(changed_output / "StrataLint.Engineering.dll", candidate_products / "StrataLint.Engineering.dll")
    result, failure_trx, rows = contribution("--candidate-products", candidate_products, "--filter", selector,
                                            exit_code=1, assembly_dir=None)
    assert rows == failing and not evidence_lines(result), (result, rows)
    method, = ET.parse(failure_trx).findall(".//{*}TestMethod")
    staged = Path(method.attrib["codeBase"])
    assert staged.is_relative_to(combined) and staged.name == f"{ENGINEERING}.dll", staged
    (candidate_products / "StrataLint.Runtime.dll").unlink()
    result, _, _ = contribution("--candidate-products", candidate_products, "--filter", selector,
                                exit_code=2, produces=False)
    assert "missing candidate product file:" in result.stderr, result
    print(f"{current_platform}: issued suite caught a compiled candidate Engineering regression and retained its failed TRX", flush=True)

    # Substitute only the result of the VSTest process for these controls.
    # The command still uses the checksum-installed, real verifier.
    mock_bin = work / "mock vstest"
    mock_bin.mkdir()
    mock_dotnet = mock_bin / "dotnet"
    mock_dotnet.write_text("""#!/usr/bin/env python3
import os
from pathlib import Path
import shutil
import sys

if sys.argv[1] != "vstest":
    os.execv(os.environ["REAL_DOTNET"], [os.environ["REAL_DOTNET"], *sys.argv[1:]])
result = os.environ["VSTEST_TRX"]
extra = os.environ.get("VSTEST_EXTRA_TRX")
if result or extra:
    directory, = (arg.split(":", 1)[1] for arg in sys.argv[1:] if arg.startswith("--ResultsDirectory:"))
    if result:
        shutil.copyfile(result, Path(directory) / "canonical.trx")
    if extra:
        shutil.copyfile(extra, Path(directory) / "unexpected.trx")
""")
    mock_dotnet.chmod(0o755)
    real_dotnet = shutil.which("dotnet")
    assert real_dotnet is not None
    mock_env = dict(PATH=os.pathsep.join((str(mock_bin), os.environ["PATH"])), REAL_DOTNET=real_dotnet)
    corrupt = work / "corrupt.trx"
    doc = ET.parse(all_trx)
    doc.find(".//{*}Counters").set("executed", "0")
    doc.write(corrupt)
    for result_input, message in (
        ("", "dotnet test produced no TRX evidence"),
        (str(corrupt), "TRX executed count disagrees"),
        (str(engineering_trx), f"TRX has no executed identity from required assembly {EVIDENCE}"),
        (str(empty), "dotnet test executed zero tests"),
    ):
        # The directory already holds both owners' good results.
        result, _, _ = contribution(exit_code=2, produces=False, VSTEST_TRX=result_input, **mock_env)
        assert any(message in line for line in evidence_lines(result)), result
    for result_input, message in (("", "produced no TRX"), (str(corrupt), "executed count disagrees")):
        result, _, _ = contribution("--filter", NO_MATCH, exit_code=2, produces=False,
                                    VSTEST_TRX=result_input, **mock_env)
        assert any(message in line for line in evidence_lines(result)), result
    result, _, _ = contribution(exit_code=2, produces=False, VSTEST_TRX=str(engineering_trx),
                                VSTEST_EXTRA_TRX=str(evidence_trx), **mock_env)
    assert "unexpected project-test result:" in result.stderr, result

    missing_directory = consumer / "missing solution results"
    result = solution(directory=missing_directory)
    assert result.returncode == 2 and not missing_directory.exists(), result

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
    before = set(combined.iterdir())
    solution_cwd_failure = solution("--filter", NO_MATCH)
    sdk_pin.unlink()
    assert cwd_failure.returncode != 0 and not evidence_lines(cwd_failure), cwd_failure
    assert str(sdk_pin) in cwd_failure.stdout + cwd_failure.stderr, cwd_failure
    assert solution_cwd_failure.returncode != 0 and set(combined.iterdir()) == before, solution_cwd_failure
    assert str(sdk_pin) in solution_cwd_failure.stdout + solution_cwd_failure.stderr, solution_cwd_failure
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
        result, _, _ = contribution("--filter", NO_MATCH, exit_code=2, produces=False)
        assert "missing installed project-test file:" in result.stderr, result
    finally:
        withheld.rename(binary)

    profile.unlink()
    assert mise("which", "trureturing-admission").returncode != 0
    before = set(combined.iterdir())
    assert solution().returncode != 0 and set(combined.iterdir()) == before
    profile.write_text(selected_profile("0.0.2", "partial.tar.gz"))
    failed = mise("install", "http:trureturing-admission")
    assert failed.returncode != 0 and "checksum" in failed.stderr.lower(), failed
    assert mise("which", "trureturing-admission").returncode != 0
    assert solution().returncode != 0 and set(combined.iterdir()) == before
    profile.write_text(selected)
    assert Path(checked(mise("which", "trureturing-admission"))).resolve() == driver
    compare("filtered", project(EVIDENCE), "--filter", FILTER)
    compare("configuration-filtered", project(CONFIGURATION), "--filter", CONFIGURATION_FILTER)
    compare("runtime-filtered", project(RUNTIME), "--filter", RUNTIME_FILTER)
    _, _, recovered = contribution()
    assert recovered == trx_rows(all_trx, assemblies), recovered
    print(f"{current_platform}: project-test verified consumer CWD, nested fixtures, off-owner rejection, partial installation, profile withdrawal and restoration", flush=True)
    print(f"{current_platform}: solution contribution refused corrupt, missing and off-owner evidence, missing installation and profiles, then recovered both owners", flush=True)


def serve_archive(archive, work, prepared, managed, historical_host):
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
            qualify(archive, f"http://127.0.0.1:{server.server_port}", work, prepared, managed, historical_host)
        finally:
            server.shutdown()
            thread.join()
    assert "/" + archive.name in requests and "/partial.tar.gz" in requests, requests


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as scratch:
        archive, prepared, managed, historical_host = (Path(arg).resolve() for arg in sys.argv[1:])
        serve_archive(archive, Path(scratch).resolve(), prepared, managed, historical_host)
