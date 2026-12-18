"""Compare the installed protected delta command with the registered historical tools archives."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile

ARCHIVE_SHA256 = "17d5c556b6ec4a855bf2fbe719dfafe044c1335a073d87f05dfb82f207640c83"
CATALOG = Path(__file__).resolve().parents[1] / "historical-delta-sources.json"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def check_inspector(binary, archive_digest, root, hashes):
    registration = {name: list((root / name).read_bytes()) for name in (
        ".config/mise/conf.d/compiled-judge-runtime.toml",
        "Meta/ReportProducers/lean-managed-project.json",
        "Meta/ReportProducers/inspector-planning-sources.json",
        "lean-report-inputs.json",
    )}
    assert len(hashes) == 143
    request = {"archive": archive_digest, "registration": registration, "hashes": hashes}
    with tempfile.TemporaryDirectory() as workspace:
        def unchanged(query):
            result = subprocess.run([binary, "retired-inspector"], cwd=workspace, check=True,
                                    input=json.dumps(query).encode(), capture_output=True)
            assert not result.stderr
            return json.loads(result.stdout)

        assert unchanged(request) is True, f"Inspector handoff rejected {archive_digest}"
        assert unchanged(request | {"archive": "0" * 64}) is False
        module = next(name for name in hashes if not name.endswith("/lakefile.lean"))
        partial = hashes.copy()
        del partial[module]
        assert unchanged(request | {"hashes": partial}) is False
        assert unchanged(request | {"hashes": hashes | {module: "0" * 64}}) is False
        altered = registration | {"lean-report-inputs.json": registration["lean-report-inputs.json"] + [10]}
        assert unchanged(request | {"registration": altered}) is False
        overlay = Path(workspace) / module
        overlay.parent.mkdir(parents=True)
        overlay.write_bytes(b"changed")
        assert unchanged(request) is False
    print(f"Verified {len(hashes)} Inspector sources and rejection cases for {archive_digest}.")


def compare(binary, archive, expected_sha256=ARCHIVE_SHA256, expected_count=1443,
            expected_projects=54, project_archive=None, published_tower=False, inspector_root=None):
    assert digest(archive.read_bytes()) == expected_sha256
    projects = {}
    sources = {}
    inspector = {}
    catalog = json.loads(CATALOG.read_bytes())
    with tarfile.open(archive) as original:
        members = sorted((member for member in original if member.isfile()), key=lambda member: member.name)
        paths = [member.name for member in members]
        for member in members:
            if (inspector_root is not None and member.name.endswith(".lean")
                    and member.name.startswith(("tools/lean-inspector/", "tools/lean-inspector-interface/"))):
                assert member.mode & 0o777 == 0o644
                inspector[member.name] = digest(original.extractfile(member).read())
            if member.name.endswith(".csproj"):
                assert member.mode & 0o777 == 0o644
                projects[member.name] = digest(original.extractfile(member).read())
            if member.name in catalog:
                raw = original.extractfile(member).read()
                assert digest(raw) == catalog[member.name]["sha256"]
                sources[member.name] = raw.decode()
    assert len(paths) == len(set(paths)) == expected_count and len(projects) == expected_projects and sources.keys() == catalog.keys()
    if inspector_root is not None:
        check_inspector(binary, expected_sha256, inspector_root, inspector)
    if published_tower:
        for tracked, observed in ((False, False), (True, False), (False, True)):
            query = {"pin": json.dumps({"sha256": expected_sha256}), "tracked": tracked, "observed": observed}
            result = subprocess.run([binary, "published-tower"], check=True,
                                    input=json.dumps(query).encode(), capture_output=True)
            assert not result.stderr
            assert json.loads(result.stdout) is (not tracked and not observed and "tools/TOWER.yaml" not in paths)
    request = {"digest": expected_sha256, "change_count": 1, "pin_deleted": True, "candidate_has_release_paths": False}
    with tempfile.TemporaryDirectory() as temporary:
        inventory = Path(temporary) / "engineering-project-files.txt"
        installed_projects = projects
        if project_archive is not None:
            with tarfile.open(project_archive) as original:
                installed_projects = {entry.name: digest(original.extractfile(entry).read()) for entry in original
                                      if entry.isfile() and entry.name.endswith(".csproj")}
        inventory.write_text("".join(f"100644\t{installed_projects[path]}\t{path}\n" for path in sorted(installed_projects)))
        env = os.environ | {"TRURETURING_ENGINEERING_PROJECT_FILES": str(inventory)}
        def select(query):
            result = subprocess.run([binary, "protected-delta-inputs"], env=env, check=True,
                                    input=json.dumps(query).encode(), capture_output=True)
            assert not result.stderr
            return json.loads(result.stdout)
        expected = {"paths": paths, "projects": projects, "sources": sources}
        assert select(request) == expected
        paired = request | {"change_count": 2, "registration_removed": True}
        assert select(paired) == expected
        assert select(paired | {"registration_removed": False}) is None
        assert select(paired | {"change_count": 3}) is None
        assert select(request | {"candidate_has_release_paths": True}) is None
    print(f"Matched {len(paths)} archived members, {len(projects)} project hashes and {len(sources)} interface sources.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("archive", type=Path)
    parser.add_argument("sha256", nargs="?", default=ARCHIVE_SHA256)
    parser.add_argument("--members", type=int, default=1443)
    parser.add_argument("--projects", type=int, default=54)
    parser.add_argument("--published-tower", action="store_true")
    parser.add_argument("--inspector-root", type=Path, help="pinned consumer registration checkout")
    parser.add_argument("--project-archive", type=Path,
                        help="source archive for the installed engineering catalog when a project was retired")
    args = parser.parse_args()
    compare(args.binary.resolve(), args.archive, args.sha256, args.members,
            args.projects, args.project_archive, args.published_tower, args.inspector_root)
