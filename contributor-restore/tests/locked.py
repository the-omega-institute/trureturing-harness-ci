"""Compare the real released solution and provider at the same physical paths."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

binary, owner = (Path(arg).resolve() for arg in sys.argv[1:])
archive = "stratalint-restore-inputs.tar.gz"
digest = "515aa4969110b311615b46a545911fb70b09dd1e2034b6fec2590dd4276f8be7"
release = "stratalint-restore-v0.1.0-alpha.1.pr.223"
with tempfile.TemporaryDirectory() as folder:
    target = Path(folder).resolve()
    env = dict(os.environ, MISE_TRUSTED_CONFIG_PATHS=str(target), MISE_CEILING_PATHS=str(target))
    def run(args, **kwargs):
        return subprocess.run(args, cwd=target, env=env, **kwargs)
    def assets():
        return {str(p.relative_to(target)): hashlib.sha256(p.read_bytes()).hexdigest()
                for p in (target/"tools").rglob("obj/project.assets.json")}
    profile = target / "Meta/worktree-allocator/restore/mise.toml"
    profile.parent.mkdir(parents=True)
    profile.write_text(f'[tools."http:trureturing-restore-archive"]\nversion = "0.1.0-alpha.1.pr.223"\n'
                       f'url = "https://github.com/the-omega-institute/trureturing-tools/releases/download/{release}/{archive}"\n'
                       f'checksum = "sha256:{digest}"\nformat = "raw"\nbin = "{archive}"\n')
    for name in ("Directory.Build.props", "Directory.Packages.props", "global.json"):
        shutil.copyfile(owner/name, target/name)
    (target/".gitignore").write_text(".caller-review-prompt.md\n.echo-review.md\n.sshx-*\n")
    (target/"lake-manifest.json").write_text(json.dumps({"packages":[{"name":"mathlib","rev":"a"*40}]}))
    run(["git","init","-qb","dev"],check=True)
    run(["git","add","."],check=True)
    run(["git","-c","user.name=Fixture","-c","user.email=test@example.org","commit","-qm","Locked host"],check=True)
    shutil.copytree(owner/"tools", target/"tools")
    run(["dotnet","restore","tools/StrataLint.sln","--locked-mode","--disable-build-servers"],check=True)
    previous = assets()
    assert len(previous)==52
    shutil.rmtree(target/"tools")
    inputs = [str(target), str(target), "HEAD", "refs/heads/dev"]
    facts=json.loads(run([binary,"check",*inputs],check=True,capture_output=True).stdout)
    assert facts["donor_cache_pin"]=="absent" and facts["donor_behind_base"]==0
    props=target/"Directory.Build.props"
    original=props.read_bytes()
    props.write_text("<Project><bad")
    assert run([binary,"prepare",*inputs]).returncode==1
    user=target/"contributor.txt"
    user.write_text("preserve this")
    props.write_bytes(original)
    assert json.loads(run([binary,"prepare",*inputs],check=True,capture_output=True).stdout)=={"dotnet_restore":"restored"}
    assert assets()==previous and user.read_text()=="preserve this"
    lock=next((target/"tools").rglob("packages.lock.json"))
    lock.write_text("contributor lock changes")
    assert run([binary,"prepare",*inputs]).returncode==1 and lock.read_text()=="contributor lock changes"
    envelope={"event":"worktree_init","validation":facts,"preparation":{"dotnet_restore":"restored"},"base_revision":"HEAD"}
    view=run([binary,"present"],input=json.dumps(envelope),text=True,capture_output=True,check=True)
    assert json.loads(view.stdout)["halfbuilt_recovered"] is False and view.stderr==facts["warning"]
    previous_head = run(["git","rev-parse","HEAD"],check=True,capture_output=True,text=True).stdout.strip()
    claimed = {"event":"worktree_init","status":"claimed","branch":"lane/governance/selected",
               "path":str(target),"base_revision":previous_head,"previous_branch":"lane/governance/old",
               "previous_head":previous_head,"reuse_reason":"stale","removed_worktrees":[],
               "candidate_refusals":[],"maintenance":{"status":"queued","service_installed":False}}
    for validation in ({}, {"validation":{}}, {"validation":facts}):
        payload = {**claimed, **validation, "preparation":{"dotnet_restore":"restored"}}
        view=run([binary,"present"],input=json.dumps(payload),text=True,capture_output=True,check=True)
        assert json.loads(view.stdout) == {**claimed,"dotnet_restore":"restored"} and view.stderr==""
    print("Claimed receipt preserves Git identity and restore with optional donor validation",flush=True)
    print("52 original assets match after a refused preparation and retry",flush=True)
