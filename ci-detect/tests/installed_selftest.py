"""Compare the installed selftest with each historical host's published rules and source."""
from contextlib import contextmanager
import hashlib
import json
import os
import shutil
from pathlib import Path
import subprocess
import shlex
import sys
import tarfile
import tempfile


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


@contextmanager
def changed(path, data):
    original = path.read_bytes()
    assert data != original
    try:
        path.write_bytes(data)
        yield
    finally:
        path.write_bytes(original)


def exercise(host, driver, original, archive, temp):
    pin = json.loads((host / "Meta/tools-release.json").read_bytes())
    assert digest(archive) == pin["sha256"]
    tools = host / "tools"
    assert not tools.exists()
    with tarfile.open(archive) as package:
        assert all(Path(m.name).parts[0] == "tools" for m in package.getmembers())
        package.extractall(host, filter="data")
    cache = host / "build/tools-releases" / (pin["sha256"] + ".tar.gz")
    cache.parent.mkdir(parents=True)
    os.link(archive, cache)

    def run(*argv):
        proc = subprocess.run(argv, cwd=host, capture_output=True)
        return proc.returncode, proc.stdout, proc.stderr

    def changed_tower(raw):
        first = raw.index(b"  - id: csharp-architecture\n")
        last = raw.index(b"  - id:", first + 10)
        section = raw[first:last]
        assert section.count(b"verification: verified") == 1
        return raw[:first] + section.replace(b"verification: verified", b"verification: unverified") + raw[last:]

    def current():
        return run(driver, "selftest")

    def old():
        return run("dotnet", original, "selftest")

    baseline = old()
    assert baseline[0] == 0 and baseline[1].startswith(b"SELFTEST PASS\n") and not baseline[2], baseline
    facts = run("dotnet", original, "selftest", "--observations")
    assert facts[0] == 0 and json.loads(facts[1])["rules"] == json.loads(
        (Path(__file__).resolve().parents[1] / "selftest-rules.json").read_bytes()
    )
    selector = host / "Meta/admission-selftest/source.json"
    inventory = driver.parent / "selftest-sources" / pin["source_sha"] / "inventory.json"
    selector.parent.mkdir()
    selector.write_text(json.dumps(dict(source=pin["source_sha"], inventory_sha256=digest(inventory))) + "\n")
    installed = current()
    assert installed == baseline, installed
    git = shutil.which("git")
    assert git
    only_git = temp / "only-git"
    only_git.mkdir()
    (only_git / "git").symlink_to(git)
    clean = subprocess.run([driver, "selftest"], cwd=host, capture_output=True,
        env=os.environ | {"PATH": str(only_git)})
    assert (clean.returncode, clean.stdout, clean.stderr) == baseline
    for rel, change, wanted in (
        ("Meta/FILEMAP.toml", lambda b: b"# formatting only\n" + b, 0),
        ("Meta/domains.yaml", lambda b: b.replace(b"  Carrier:\n    stratum: S0", b"  Carrier:\n    stratum: S1"), 2),
        ("Meta/domains.yaml", lambda b: b.replace(b"The golden integer carrier,", b"A golden integer carrier,"), 0),
        ("tools/TOWER.yaml", changed_tower, 2),
        ("tools/StrataLint.Cli/Admission/ProductionCliEnvironment.cs",
         lambda b: b.replace(b"namespace StrataLint.Cli;", b"namespace Changed.Cli;"), 2),
        ("tools/Architecture/BannedSymbols.Guid.txt", lambda b: b + b"\nT:System.Decimal\n", 2),
        ("tools/StrataLint.Engine/StrataLint.Engine.csproj",
         lambda b: b.replace(b'PrivateAssets="all"', b'PrivateAssets="none"'), 2),
        ("tools/StrataLint.Engine/StrataLint.Engine.csproj",
         lambda b: b.replace(b'PrivateAssets="all"', b'xmlns:other="urn:other" other:PrivateAssets="all"'), 2),
    ):
        path = host / rel
        data = change(path.read_bytes())
        with changed(path, data):
            historical = old()
            assert historical[0] == wanted, historical
            installed = current()
            assert installed == historical, (rel, installed, historical)
            if rel == "Meta/domains.yaml" and wanted == 0:
                assert [a.split(b" ")[0] for a,b in zip(historical[1].splitlines(),baseline[1].splitlines(),strict=True)
                        if a != b] == [b"CANONICAL_DOMAINS"]
            if rel == "Meta/FILEMAP.toml":
                assert historical == baseline

    # Change a real policy input between the two invocations and require the
    # installed command to withhold its success transcript.
    domain = host / "Meta/domains.yaml"
    alternate = temp / "changed-domains"
    alternate.write_bytes(domain.read_bytes().replace(b"The golden integer carrier,", b"A golden integer carrier,"))
    # Governance reads the Git index after the policy is loaded. The second
    # observation must independently reload the changed domain vocabulary.
    shim = temp / "git"
    shim.write_text(
        "#!/bin/sh\nset -eu\n"
        + "cp " + shlex.quote(str(alternate)) + " " + shlex.quote(str(domain)) + "\n"
        + "exec " + shlex.quote(git) + ' "$@"\n'
    )
    shim.chmod(0o755)
    before = domain.read_bytes()
    try:
        divergent = subprocess.run([driver, "selftest"], cwd=host, capture_output=True,
            env=os.environ | {"PATH": str(temp) + os.pathsep + os.environ["PATH"]})
        assert (divergent.returncode, divergent.stdout, divergent.stderr) == (1, b"", b"SELFTEST FAIL repeated output differs\n")
    finally:
        domain.write_bytes(before)
    tools.rename(temp / "withdrawn-tools")
    cache.unlink()
    installed = current()
    assert installed == baseline, installed
    assert run(driver, "selftest", "--observations") == (2, b"", b"USAGE: StrataLint selftest\n")
    withdrawn = temp / "selftest-inventory"
    inventory.parent.rename(withdrawn)
    try:
        assert current()[0] == 2
    finally:
        withdrawn.rename(inventory.parent)
    with changed(selector, b'{"source":"missing"}\n'):
        assert current()[0] == 2
    with changed(inventory, inventory.read_bytes() + b" "):
        assert current()[0] == 2
    assert current() == baseline
    print("Installed selftest matched the historical source, changed inputs, withdrawal and recovery for " + pin["source_sha"], flush=True)


def main():
    driver, original, host, archive = (Path(p).resolve() for p in sys.argv[1:])
    with tempfile.TemporaryDirectory(dir=host.parent) as tmp:
        exercise(host, driver, original, archive, Path(tmp))


if __name__ == "__main__":
    main()
