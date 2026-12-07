"""Exercise the installed request entry against process-level workspace and restore fixtures."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import zipfile


def executable(path, body):
    path.write_text("#!" + sys.executable + "\n" + body)
    path.chmod(0o755)


def run(binary, root, scenario, env, *, success=True):
    destination = Path(tempfile.mkdtemp(dir=root))
    result = subprocess.run(
        [binary, "request", "--area", root / "area", "--output", destination, "--scenario", scenario],
        cwd=root, env=env, capture_output=True, text=True,
    )
    assert (result.returncode == 0) == success, result.stderr
    return destination


def exercise(binary, root):
    area = root / "area"
    area.mkdir()
    (area / "targets").write_text("D5.First Reg.Second\n")
    (area / "reference.json").write_text("{}")
    for scenario in ("remote", "partial"):
        (area / f"{scenario}.sha256").write_text("anchor")
    (root / "managed").mkdir()
    (root / "managed/StrataLint.Lean.dll").touch()
    workspace = root / "workspace"
    executable(workspace, """
import os, sys
from pathlib import Path
assert sys.argv[1:] == ['--host-root', str(Path.cwd()), 'report', 'D5.First Reg.Second']
assert Path(os.environ['STRATALINT_LEAN_PRODUCER_DLL']).is_file()
assert os.environ['PATH'].split(os.pathsep)[0] == str(Path.cwd())
if os.environ.get('FAIL_WORKSPACE'):
    sys.exit(7)
Path(os.environ['LEAN_REPORT']).write_text('workspace was called')
""")
    (root / "zip").mkdir()
    downloaded = root / "zip/download.zip"
    with zipfile.ZipFile(downloaded, "w") as archive:
        archive.writestr("report.tar.gz", b"fixture report archive")
        archive.writestr("index.json", b"fixture index")
    executable(root / "gh", """
import os, sys, shutil
from pathlib import Path
assert sys.argv[1:] == ['api', 'repos/owner/repo/actions/artifacts/19/zip']
with open(Path.cwd() / 'zip/download.zip', 'rb') as stream:
    shutil.copyfileobj(stream, sys.stdout.buffer)
""")
    restore = root / "restore"
    executable(restore, """
import json, sys
from pathlib import Path
op, repository, workspace, reference, directory, anchor, scenario, driver = sys.argv[1:]
root = Path.cwd()
assert (op, repository, workspace, reference, anchor, driver) == (
    'restore', str(root), str(root / 'workspace'), str(root / 'area/reference.json'),
    str(root / f'area/{scenario}.sha256'), 'direct')
stage = Path(directory)
assert (stage / 'index.json').read_bytes() == b'fixture index'
assert (stage / 'report.tar.gz').read_bytes() == b'fixture report archive'
assert scenario in ('remote', 'partial')
print(json.dumps(['D5.First'] if scenario == 'partial' else ['D5.First', 'Reg.Second']))
""")
    env = dict(
        os.environ,
        PATH=str(root) + os.pathsep + os.environ["PATH"],
        BENCH_ROUND_WORKSPACE=str(workspace),
        BENCH_ROUND_INSPECTOR=str(workspace),
        BENCH_ROUND_RESTORE=str(restore),
        STRATALINT_SCOPED_REPORT_DRIVER="direct",
        STRATALINT_NATIVE_REPORT_WORKERS="2",
        GITHUB_REPOSITORY="owner/repo",
    )
    config = root / "tools/lean-inspector-reg/.lake/config"
    config.mkdir(parents=True)
    (config / "lakefile.olean").touch()
    for scenario in ("local", "remote", "partial", "cold"):
        remote = scenario in ("remote", "partial")
        dest = run(binary, root, scenario, dict(env, BENCH_ARTIFACT="19" if remote else ""))
        assert (dest / "scoped-lean-report.json").read_text() == "workspace was called"
        receipt = json.loads((dest / "restored.json").read_bytes())
        names = ["D5.First", "Reg.Second"] if scenario == "remote" else ["D5.First"] if remote else []
        assert receipt == {"bytes": downloaded.stat().st_size if remote else 0, "hits": names}
    run(binary, root, "remote", dict(env, BENCH_ARTIFACT="019"), success=False)
    run(binary, root, "cold", dict(env, BENCH_ARTIFACT="19"), success=False)
    run(binary, root, "local", dict(env, BENCH_ARTIFACT="", STRATALINT_SCOPED_REPORT_DRIVER="lake"), success=False)
    run(binary, root, "local", dict(env, BENCH_ARTIFACT="", FAIL_WORKSPACE="1"), success=False)
    with zipfile.ZipFile(downloaded, "a") as archive:
        archive.writestr("../foreign", "")
    run(binary, root, "remote", dict(env, BENCH_ARTIFACT="19"), success=False)
    aggregate = root / "tools/benchmarks/scoped_report.py"
    aggregate.parent.mkdir()
    aggregate.touch()
    run(binary, root, "local", dict(env, BENCH_ARTIFACT=""), success=False)
    aggregate.unlink()
    run(binary, root, "local", dict(env, BENCH_ARTIFACT=""))
    (root / "Meta").mkdir()
    (root / "Meta/tools-release.json").symlink_to(root / "missing")
    run(binary, root, "cold", dict(env, BENCH_ARTIFACT=""), success=False)


def reviewed(binary, root):
    area = root / "area"
    area.mkdir()
    (area / "targets").write_text("D5.First Reg.Second\n")
    (area / "reference.json").write_text("{}")
    (root / "Meta").mkdir()
    (root / "tools").mkdir()
    marker = root / "tools/.release-sha256"
    pin = {"source_sha": "a" * 40, "sha256": "b" * 64}
    (root / "Meta/tools-release.json").write_text(json.dumps(pin))
    (root / "Makefile").write_text(
        "lean-report-scoped:\n"
        "\t@test \"$(LEAN_TARGETS)\" = \"D5.First Reg.Second\"\n"
        "\t@echo selected-report > \"$(LEAN_REPORT)\"\n"
    )
    env = dict(os.environ, STRATALINT_SCOPED_REPORT_DRIVER="direct",
               STRATALINT_NATIVE_REPORT_WORKERS="2", BENCH_ARTIFACT="")
    def request(scenario, command="reviewed-local-request"):
        destination = Path(tempfile.mkdtemp(dir=root))
        result = subprocess.run([binary, command, "--area", area,
            "--output", destination, "--scenario", scenario], cwd=root, env=env, capture_output=True)
        return result, destination

    marker.write_text("c" * 64)
    result, dest = request("local")
    assert result.returncode == 2 and b"installed tools differ from reviewed pin" in result.stderr
    assert list(dest.iterdir()) == []
    marker.write_text(pin["sha256"] + "\n")
    result, dest = request("partial")
    assert result.returncode == 2 and list(dest.iterdir()) == []
    result, dest = request("local")
    assert result.returncode == 0, result.stderr
    assert json.loads((dest / "restored.json").read_bytes()) == {"hits": [], "bytes": 0}
    assert (dest / "scoped-lean-report.json").read_text() == "selected-report\n"

    contents = root / "stored.zip"
    with zipfile.ZipFile(contents, "w") as outer:
        outer.writestr("index.json", "{}")
        outer.writestr("report.tar.gz", "release archive")
    for scenario in ("remote", "partial"):
        (area / (scenario + ".sha256")).write_text("anchor")
    executable(root / "gh", "import sys\nfrom pathlib import Path\nsys.stdout.buffer.write(Path('stored.zip').read_bytes())\n")
    restore = root / "restore"
    executable(restore, """import sys
from pathlib import Path
assert len(sys.argv) == 8 and sys.argv[1] == 'reviewed-restore'
assert Path(sys.argv[2]) == Path.cwd()
assert Path(sys.argv[3]).name == 'reference.json'
assert (Path(sys.argv[4]) / 'report.tar.gz').read_bytes() == b'release archive'
assert Path(sys.argv[5]).read_text() == 'anchor' and sys.argv[7] == 'direct'
print('["D5.First"]' if sys.argv[6] == 'partial' else '["D5.First","Reg.Second"]')
""")
    env.update(PATH=str(root) + os.pathsep + env["PATH"], BENCH_ROUND_RESTORE=str(restore), GITHUB_REPOSITORY="owner/project")
    for scenario in ("local","remote","partial","cold"):
        network = scenario in ("remote", "partial")
        env["BENCH_ARTIFACT"] = "19" if network else ""
        result, dest = request(scenario,"reviewed-request")
        assert result.returncode == 0, result.stderr
        names = ["D5.First","Reg.Second"] if scenario == "remote" else ["D5.First"] if scenario == "partial" else []
        assert json.loads((dest / "restored.json").read_bytes()) == {"hits": names, "bytes": contents.stat().st_size if network else 0}


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        exercise(Path(sys.argv[1]).resolve(strict=True), Path(tmp).resolve())
    with tempfile.TemporaryDirectory() as tmp:
        reviewed(Path(sys.argv[1]).resolve(strict=True), Path(tmp).resolve())
    print("four request scenarios, activation, aggregate withdrawal and refusal cases passed")
