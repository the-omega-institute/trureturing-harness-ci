"""Compare both orchestration commands on real Git repos with deterministic component outputs."""
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory

original = Path(sys.argv[1]).resolve() if sys.argv[1] else None
binary = Path(sys.argv[2]).resolve()
scripts_to_copy = (original, original.with_name("op-require-base.sh")) if original else ()
expected = {"op-land.sh":"25da9b95efa81b6a6f0545d2c893044053245076353c0e08e8356966a2e61b4a",
            "op-require-base.sh":"f6e114d21abb81fbc0d634a7abb217ea76e6e9694d948832121a216e14f36808"}
for path in scripts_to_copy:
    assert hashlib.sha256(path.read_bytes()).hexdigest() == expected[path.name]

def git(path, *args):
    return subprocess.check_output(["git","-C",path,*args],text=True).strip()

def example(scratch, name, historical, mode):
    repo = scratch/name
    repo.mkdir()
    git(repo,"init","-q","-b","dev")
    git(repo,"config","user.name","Research qualification")
    git(repo,"config","user.email","research@example.invalid")
    git(repo,"config","commit.gpgsign","false")
    (repo/"Subject.lean").write_text("-- research fixture\n")
    (repo/"Makefile").write_text("""lean-report-prepare:
	@test "$$DEPOSIT_CASE" != report
lean-report-scoped:
	@mkdir -p .lake/build/stratalint
	@echo '{}' > .lake/build/stratalint/scoped-lean-report.json
research-ledger-add:
	@if test "$$DEPOSIT_CASE" != missing; then mkdir -p Golden/Frozen/state; echo '{"statement_id":"subject"}' > Golden/Frozen/state/Subject.lean.json; fi
emit:
	@test "$$DEPOSIT_CASE" != emit1
	@test "$$DEPOSIT_CASE" != emit2 || test ! -f .git/emitted
	@touch .git/emitted
	@cp prose.cs prose.md
""")
    for profile in ("research-worktree","research-header-check","research-renderer-corpus","frozen-membership","research-deposit-ledger"):
        folder = repo/"Meta"/profile
        folder.mkdir(parents=True)
        (folder/"mise.toml").write_text("[tools]\n")
    # The historical default anchor is the checkout that contains the shell entry.
    scripts = repo/"standalone caller"
    scripts.mkdir()
    for src in scripts_to_copy:
        shutil.copyfile(src,scripts/src.name)
    (repo/"prose.cs").write_text("old\n")
    (repo/"prose.md").write_text("old\n")
    git(repo,"add","-A")
    git(repo,"commit","-qm","Seed")
    remote = scratch/(name+".git")
    subprocess.run(["git","clone","-q","--bare",repo,remote],check=True)
    git(repo,"remote","add","origin",str(remote))
    git(repo,"switch","-qc","research")
    (repo/"prose.cs").write_text("new\n")
    shim=scratch/"mise"
    env=os.environ|dict(DEPOSIT_CASE=mode,DEPOSIT_PROVIDER=str(shim),BASH_ENV=str(scratch/"bashenv"),
                        PATH=str(scratch)+os.pathsep+os.environ["PATH"])
    trailer=scratch/"trailer"
    trailer.write_text("Research-Input: controlled\n")
    args=["bash",scripts/original.name] if historical else [binary]
    process=subprocess.run([*args,repo,"Subject","research","Deposit changes",trailer],cwd=repo,env=env,capture_output=True)
    out=process.stdout.decode()
    stages=dict((k,int(v)) for k,v in re.findall(r"^(\w+_EXIT)=(\d+)",out,re.M))
    end=git(repo,"rev-parse","HEAD")
    delivered=git(remote,"for-each-ref","--format=%(objectname)","refs/heads/research")
    if mode in ("success","corpus"):
        assert delivered==end and git(repo,"show","HEAD:prose.md")=="new" and git(repo,"log","-1","--format=%B")=="Deposit changes\n\nResearch-Input: controlled", (mode,out,process.stderr)
    else:
        assert not delivered and git(repo,"rev-parse","dev")==end,(mode,out,process.stderr)
    return process.returncode, stages, git(repo,"rev-parse","HEAD^{tree}")

with TemporaryDirectory(prefix="compare research deposit ") as tmp:
    root=Path(tmp).resolve()
    # The historical shell sets PATH internally. Supply the same three fixture
    # providers to Bash's function lookup and to the Rust process.
    (root/"bashenv").write_text("""mise() { "$DEPOSIT_PROVIDER" "$@"; }
command() {
  if [[ "$#" == 2 && "$1" == -v && "$2" == mise ]]; then echo "$DEPOSIT_PROVIDER"
  else builtin command "$@"; fi
}
""")
    shim=root/"mise"
    shim.write_text("""#!/usr/bin/env python3
import json,os,sys
case=os.environ["DEPOSIT_CASE"]
args=sys.argv[1:]
if "get" in args:
 print("1.0")
elif "require-common-dir" in args:
 print(json.dumps({"common_dir":"actual","expected_common_dir":"wanted" if case=="foreign" else "actual"}))
 sys.exit(int(case=="foreign"))
elif "renderer-corpus" in args:
 sys.exit(2 if case=="corpus" else 0)
elif "header-check" in args:
 sys.exit(1 if case=="header" else 0)
elif "membership" not in args:
 raise ValueError(args)
""")
    shim.chmod(0o755)
    for case, exitcode in (("foreign",7),("report",2),("missing",3),("emit1",5),("emit2",5),("header",6),("corpus",0),("success",0)):
        selected=example(root,"rust "+case,False,case)
        assert selected[0]==exitcode,(case,selected)
        if original:
            base=example(root,"historical "+case,True,case)
            assert base==selected,(case,base,selected)
        print(case,selected[0],json.dumps(selected[1],sort_keys=True),flush=True)
