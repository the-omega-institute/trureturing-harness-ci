"""Package the native admission command and its framework-dependent publish output."""
import argparse
import gzip
import hashlib
import io
from itertools import chain
import json
import subprocess
import tarfile
from pathlib import Path


PROJECT_TEST_OWNERS = (
    "StrataLint.Lean.Tests", "StrataLint.Tests", "StrataLint.ArchitectureTests", "StrataLint.WorkflowScript.Tests", "StrataLint.ScriptTests",
    "StrataLint.TestEvidence.Tests", "StrataLint.Engineering.Tests",
    "StrataLint.Configuration.Tests", "StrataLint.Runtime.Tests", "StrataLint.FileMap.Tests",
    "StrataLint.RepositoryFileMap.Tests",
    "StrataLint.RepositoryConfiguration.Tests", "StrataLint.Rules.Tests", "StrataLint.Engine.Tests",
    "StrataLint.RepositoryContract.Tests", "StrataLint.ResourceObservation.Tests", "StrataLint.RepositoryTopology.Tests",
    "StrataLint.ReportSupervisor.Tests", "StrataLint.HeaderScript.Tests", "StrataLint.InstructionContract.Tests",
    "StrataLint.Cache.Tests", "StrataLint.Cache.Native.Tests", "StrataLint.Cache.Release.Tests",
    "StrataLint.PlaybookScript.Tests", "StrataLint.DeclaredTemplate.Tests", "StrataLint.CliIntegration.Tests",
    "StrataLint.LeanReportScript.Tests", "StrataLint.WorktreeContract.Tests", "StrataLint.LeanCacheScript.Tests",
)


def selftest_materials(command, checkouts):
    architecture_blobs = set()
    for checkout in checkouts:
        inventory = subprocess.check_output([command, "selftest-source-inventory", checkout])
        data = json.loads(inventory)
        commit = subprocess.check_output(["git", "-C", checkout, "rev-parse", "HEAD"], text=True).strip()
        if data["source"] != commit:
            raise ValueError("selftest inventory belongs to another Git revision")
        prefix = "selftest-sources/" + commit + "/"
        yield prefix + "inventory.json", inventory
        for name, expected in data["policy"].items():
            contents = subprocess.check_output(["git", "-C", checkout, "cat-file", "blob", commit + ":" + name])
            if hashlib.sha256(contents).hexdigest() != expected:
                raise ValueError(f"selftest policy input differs from its inventory: {name}")
            yield prefix + name, contents
        # The architecture suite parses these sources and projects together with the live consumer.
        paths = [":(glob)tools/**/*.cs", ":(glob)tools/**/*.csproj", "tools/StrataLint.sln",
                 "tools/Architecture/BannedSymbols.Determinism.txt"]
        snapshot = subprocess.check_output(["git", "-C", checkout, "archive", commit, "--", *paths])
        materials = {}
        with tarfile.open(fileobj=io.BytesIO(snapshot)) as archive:
            for member in archive:
                if member.isdir():
                    continue
                if not member.isfile():
                    raise ValueError(f"expected regular architecture source: {member.name}")
                contents = archive.extractfile(member).read()
                digest = hashlib.sha256(contents).hexdigest()
                if member.name in data["sources"] and data["sources"][member.name]["sha256"] != digest:
                    raise ValueError(f"architecture source differs from its inventory: {member.name}")
                materials[member.name] = digest
                if digest not in architecture_blobs:
                    architecture_blobs.add(digest)
                    yield "architecture-sources/" + digest, contents
        if materials.keys() != set(data["sources"]) | set(data["projects"]) | set(paths[2:]):
            raise ValueError(f"incomplete architecture inputs at {commit}")
        yield prefix + "architecture.json", json.dumps(materials, sort_keys=True).encode()


def diagnostics_contract(archive):
    # Tools #291 supplies the driver and the suites used by ReportSupervisor and the Cache projects.
    expected = "690cd509b1abc839230cea1c466c5a404c4b8c2e6b84d57b88877a5fbf3b87a2"
    if hashlib.sha256(archive.read_bytes()).hexdigest() != expected:
        raise ValueError("wrong released cache diagnostics contract archive")
    with tarfile.open(archive) as contracts:
        for name in ("LICENSE", "bin/trureturing-cache-publish-contracts", "lib/runner_diagnostics_contract.py",
                     "lib/pr_cache_contract.py", "lib/cache_snapshot_contract.py", "lib/cache_fixture.py",
                     "lib/cache_publication_contract.py", "lib/lean_input_contract.py", "lib/lean_seed_support.py",
                     "lib/lean_seed_contract.py", "lib/lean_seed_transport.py", "lib/lean_seed_transport_fake.py",
                     "lib/lean_release_legacy.py", "lib/lean_release_verification.py",
                     "lib/judge_producer_contract.py", "lib/build_work_contract.py", "lib/lean_build_lock_contract.py"):
            entry = contracts.getmember(name)
            if not entry.isfile():
                raise ValueError(f"missing regular cache contract member: {name}")
            yield "project-tests/report-supervisor/contracts/" + name, contracts.extractfile(entry).read()


def cache_inputs(assets, source, runtime):
    catalog = json.loads(Path(__file__).with_name("cache-project-materials.json").read_bytes())
    pin = catalog["platforms"][runtime]
    platform = pin["platform"]
    program = "trureturing-dependency-cache"
    for name, digest in [(program, pin["keys"]), ("chrono-cache", pin["chrono_cache"])]:
        data = (assets / f"{name}-{platform}").read_bytes()
        if hashlib.sha256(data).hexdigest() != digest:
            raise ValueError(f"wrong Cache test executable: {name}")
        yield "project-tests/cache/bin/" + name, data
    runtime_archive = assets / f"trureturing-compiled-judge-runtime-{platform}.tar.gz"
    if hashlib.sha256(runtime_archive.read_bytes()).hexdigest() != pin["runtime"]:
        raise ValueError("wrong Lean runtime for the Cache test inputs")
    with tarfile.open(runtime_archive) as archive:
        entries = {m.name.removeprefix("./"): m for m in archive.getmembers()}
        for name in catalog["runtime_files"]:
            entry = entries[name]
            if not entry.isfile():
                raise ValueError(f"expected a regular Lean runtime input: {name}")
            yield "project-tests/cache/" + name, archive.extractfile(entry).read()
    for name in catalog["tools_files"]:
        yield "project-tests/cache/" + name, (source / name).read_bytes()


def package(command, managed, source, runtime, output, check_fast, project_tests, runner_contract, cache_assets, selftest_checkouts=()):
    files = {"trureturing-admission": command}
    for path in sorted(managed.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(managed)
        if relative.parts[0] == "runtimes" and relative.parts[1] != runtime:
            continue
        files["managed/" + relative.as_posix()] = path
    for name in ("tools-release-members", "StrataLint.dll", "StrataLint.deps.json", "StrataLint.runtimeconfig.json",
                 "StrataLint.Engine.dll", "StrataLint.Scribe.dll", "Microsoft.CodeAnalysis.CSharp.dll",
                 "StrataLint.TestEvidence.dll", "StrataLint.TestEvidence.runtimeconfig.json"):
        if "managed/" + name not in files:
            raise ValueError(f"missing published admission dependency: {name}")
    # Standalone release assets support the direct command exercised by the Playbook fixture.
    playbook_deposits = {
        "linux-x64": ("linux-x86_64", "b034d3c2633351b5d05c13b98f718e116ac661b9bde545185451365ca24f708f"),
        "linux-arm64": ("linux-aarch64", "cd87c383e0298a1e386146f1aa74ae31e04295b00841890dbdebeb233817a834"),
        "osx-arm64": ("macos-aarch64", "df41994dd4f5a2c2a63a3d83b3b904764592811a95c0df49a83acc10bc1d6644"),
    }
    platform, digest = playbook_deposits[runtime]
    deposit = cache_assets / ("trureturing-lean-deposit-" + platform)
    if hashlib.sha256(deposit.read_bytes()).hexdigest() != digest:
        raise ValueError("wrong issued deposit command for the PlaybookScript tests")
    files["project-tests/playbook/trureturing-lean-deposit"] = deposit
    for logical in ("tools/StrataLint.Engine/RepositoryIo/RegisteredCheckMaterials.cs",
                    "tools/Trureturing.Truth/YamlSubsetParser.cs"):
        files["sources/" + logical] = source / logical
    for logical in ("tools/scripts/agent/header-check.sh", "tools/StrataLint.Engine/Rules/RepositoryRules.Structure.cs"):
        files["header-check/" + logical] = source / logical
    for logical in ("scripts/agent/batch_pr.sh", "scripts/agent/openproblem/templates/blocks/review-readonly-block.md"):
        files["project-tests/instruction-tools/" + logical] = source / "tools" / logical
    for logical in ("global.json", "Directory.Build.props", "Directory.Packages.props",
                    "tools/tests/Directory.Build.props", "tools/Architecture/BannedSymbols.Determinism.txt",
                    "tools/Architecture/BannedSymbols.txt", "tools/Architecture/BannedSymbols.Guid.txt",
                    "tools/tests/CompileFailProof/CompileFailProof.csproj", "tools/tests/CompileFailProof/MissingCapability.cs",
                    "tools/tests/BannedApiCompileFailProof/BannedApiCompileFailProof.csproj",
                    "tools/tests/BannedApiCompileFailProof/BannedApiViolations.cs",
                    "tools/tests/BannedApiCompileFailProof/packages.lock.json"):
        files["compile-proof/" + logical] = source / logical
    prefix = "CHECK_FAST_FILTER :="
    selection, = [line.removeprefix(prefix).strip() for line in (source / "tools/Makefile").read_text().splitlines()
                  if line.startswith(prefix)]
    if not selection:
        raise ValueError("empty fast test selection")
    io_policy = "tools/TestSupport/StrataLint.TestSupport/TemporaryFileSystem.cs"
    files["check-fast/" + io_policy] = source / io_policy
    owners = ("StrataLint.Tests", "StrataLint.ArchitectureTests", "StrataLint.WorkflowScript.Tests")
    metadata = {a + ext for a in owners for ext in (".deps.json", ".runtimeconfig.json")}
    required = metadata | {a + ".dll" for a in owners} | {"testhost.dll", "xunit.runner.visualstudio.testadapter.dll"}
    for name in required:
        if not (check_fast / name).is_file():
            raise ValueError(f"missing fast test dependency: {name}")
    for path in sorted(check_fast.iterdir()):
        if path.suffix != ".dll" and path.name not in metadata:
            continue
        shared = files.get("managed/" + path.name)
        if shared is None or shared.read_bytes() != path.read_bytes():
            files["check-fast/assemblies/" + path.name] = path
    project_metadata = {owner + ext for owner in PROJECT_TEST_OWNERS for ext in (".deps.json", ".runtimeconfig.json")}
    # The CLI integration project executes the CLI apphost beside its test assembly.
    project_metadata.update(("StrataLint.deps.json", "StrataLint.runtimeconfig.json", "StrataLint"))
    project_required = project_metadata | {owner + ".dll" for owner in PROJECT_TEST_OWNERS} | {
        "testhost.dll", "xunit.runner.visualstudio.testadapter.dll",
    }
    for name in sorted(project_required):
        if not (project_tests / name).is_file():
            raise ValueError(f"missing published project-test dependency: {name}")
    for path in sorted(project_tests.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(project_tests)
        if relative.parts[0] == "runtimes" and relative.parts[1] != runtime:
            continue
        if path.suffix == ".dll" or relative.as_posix() in project_metadata:
            files["project-tests/assemblies/" + relative.as_posix()] = path
    # WorktreeContract replays these original CLI and Make fixtures in disposable Git repositories.
    worktree_materials = (
        "Makefile", "lean-inspector-reg/lakefile.toml", "lean-inspector-reg/lake-manifest.json",
        "scripts/agent/land.sh", "scripts/host-cleanup.py", "scripts/worktree-init.sh", "scripts/clean-lanes.sh",
        "scripts/worktree/worktree_agent_state.py", "scripts/worktree/worktree_maintenance.py",
        "scripts/worktree/worktree_pool.py", "scripts/worktree/worktree_preservation.py",
        "scripts/worktree/worktree_protocol.py", "scripts/worktree/worktree_publication.py",
        "tests/StrataLint.WorktreeContract.Tests/Fixtures/stale_lifecycle_cases.py",
        "tests/StrataLint.WorktreeContract.Tests/Fixtures/agent_state_cases.py",
        "tests/StrataLint.WorktreeContract.Tests/Fixtures/agent_state_entrance_cases.py",
    )
    for relative in worktree_materials:
        files["project-tests/worktree/" + relative] = source / "tools" / relative
    # Inputs imported by the historical runner diagnostics suite after Tools withdrawal.
    for path in ("report/runner-diagnostics.py", "worktree/lean_pr_cache.py", "worktree/lean_actions.py",
                 "worktree/cache_material.py", "worktree/lean_artifact_inventory.py", "worktree/lean_cache.py"):
        logical = "tools/scripts/" + path
        files["project-tests/report-supervisor/inputs/" + logical] = source / logical
    materials = {}
    for catalog in ("rule-build-materials.json", "historical-delta-sources.json"):
        materials.update(json.loads(Path(__file__).with_name(catalog).read_bytes()))
    for logical, material in materials.items():
        member = material["member"]
        original = source / logical
        published = files[member] if member.startswith("managed/Scripting/") else original
        for path in (original, published):
            if hashlib.sha256(path.read_bytes()).hexdigest() != material["sha256"]:
                raise ValueError(f"wrong registered rule build material: {path}")
        files[member] = published
        if member.startswith("managed/Scripting/"):
            files["project-tests/assemblies/" + member.removeprefix("managed/")] = published
    for name in ("StrataLint.Lean.runtimeconfig.json", "Scripting/ScribeScriptAllowlist.txt"):
        files["project-tests/assemblies/" + name] = managed / name
    for category, catalog in (("workflow", "workflow-project-inputs.txt"), ("script", "script-project-inputs.txt"),
                              ("core", "core-project-inputs.txt"), ("lean", "lean-project-inputs.txt")):
        for logical in Path(__file__).with_name(catalog).read_text().splitlines():
            if not logical.startswith("tools/") or any(part in ("", ".", "..") for part in logical.split("/")):
                raise ValueError(f"invalid {category} test input: {logical}")
            material = source / logical
            if not material.is_file() or material.is_symlink():
                raise ValueError(f"missing regular {category} test input: {logical}")
            files[f"project-tests/{category}/{logical}"] = material
    with output.open("wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as compressed:
        with tarfile.open(fileobj=compressed, mode="w") as archive:
            for name, path in files.items():
                member = tarfile.TarInfo(name)
                member.size = path.stat().st_size
                member.mode = 0o755 if name in ("trureturing-admission", "managed/tools-release-members",
                                               "project-tests/playbook/trureturing-lean-deposit",
                                               "project-tests/assemblies/StrataLint") or (
                    name.startswith("project-tests/worktree/scripts/") and name.endswith(".sh")) or (
                    name.startswith(("project-tests/workflow/", "project-tests/script/", "project-tests/core/", "project-tests/lean/")) and path.stat().st_mode & 0o111) else 0o644
                with path.open("rb") as contents:
                    archive.addfile(member, contents)
            for name, data in chain([("check-fast/filter", selection.encode())],
                                    selftest_materials(command.resolve(), selftest_checkouts), diagnostics_contract(runner_contract),
                                    cache_inputs(cache_assets, source, runtime)):
                member = tarfile.TarInfo(name)
                member.size = len(data)
                executable = (name == "project-tests/report-supervisor/contracts/bin/trureturing-cache-publish-contracts"
                              or name == "project-tests/cache/tools/scripts/worktree/lean-git/git"
                              or name.startswith("project-tests/cache/bin/") or name.startswith("project-tests/cache/") and name.endswith(".sh"))
                member.mode = 0o755 if executable else 0o644
                archive.addfile(member, io.BytesIO(data))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", type=Path)
    parser.add_argument("managed", type=Path)
    parser.add_argument("source", type=Path)
    parser.add_argument("runtime", choices=("linux-x64", "linux-arm64", "osx-arm64"))
    parser.add_argument("output", type=Path)
    parser.add_argument("--check-fast", type=Path, required=True)
    parser.add_argument("--project-tests", type=Path, required=True)
    parser.add_argument("--runner-contract", type=Path, required=True)
    parser.add_argument("--cache-assets", type=Path, required=True)
    parser.add_argument("--selftest-source", type=Path, action="append", default=[])
    args = parser.parse_args()
    package(args.command, args.managed, args.source, args.runtime, args.output,
            args.check_fast, args.project_tests, args.runner_contract, args.cache_assets, args.selftest_source)
