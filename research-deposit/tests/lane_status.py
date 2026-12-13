"""Compare the original operator's status display in isolated repositories."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

binary = Path(sys.argv[1]).resolve()
original = os.environ.get("RESEARCH_LANE_ORIGINAL")

def git(tree, *args):
    return subprocess.check_output(["git", "-C", tree, *args], stderr=subprocess.PIPE).decode().strip()

with tempfile.TemporaryDirectory() as temporary:
    top = Path(temporary)
    host = top / "host"
    host.mkdir()
    tree = top / "research tree"
    tree.mkdir()
    git(host, "init", "-q")
    git(tree, "init", "-q", "-b", "topic")
    git(tree, "-c", "user.email=operator@example.org", "-c", "user.name=Operator",
        "commit", "-q", "--allow-empty", "-m", "Record research")
    sha = git(tree, "rev-parse", "HEAD")
    git(host, "remote", "add", "origin", str(tree))
    executable_dir = top / "commands"
    executable_dir.mkdir()
    for prog in ["bash", "git", "cut", "dirname", "sed"]:
        (executable_dir/prog).symlink_to(shutil.which(prog))
    old = host / "tools/scripts/agent/openproblem/lane.sh"
    if original:
        old.parent.mkdir(parents=True)
        shutil.copyfile(original, old)
        dispatch = host / "tools/scripts/agent/seat/dispatch.sh"
        dispatch.parent.mkdir(parents=True)
        dispatch.touch()
    gh = executable_dir / "gh"
    arguments = top / "arguments.json"
    gh.write_text("#!"+sys.executable+"\n"+"""import json,os,sys
from pathlib import Path
Path(os.environ["STATUS_ARGUMENTS"]).write_text(json.dumps(sys.argv[1:]))
sys.stdout.write(os.environ.get("STATUS_OUTPUT", ""))
sys.exit(int(os.environ.get("STATUS_QUERY_CODE", "0")))
""")
    gh.chmod(0o755)
    env = os.environ | dict(PATH=str(executable_dir), LANE_FLIGHT_PREFIX="test", LANE_SCRATCH=str(top),
                            LANE_BRANCH="topic", LANE_WORKTREE=str(tree), STATUS_ARGUMENTS=str(arguments))
    def compare(path, branch, reading, clean=None, remote="", query=True, code=0):
        context = env | dict(LANE_BRANCH=branch, LANE_WORKTREE=str(path), STATUS_QUERY_CODE=str(code))
        preamble = f"lane           sample\nbranch         {branch}\nworktree       {path}\n"
        if clean is None:
            preamble += "head           (no worktree)\n"
        else:
            preamble += f"head           {sha}\nclean          {clean}\n"
        context["STATUS_OUTPUT"] = reading
        expected = (preamble + "remote         " + remote + "\n" + reading
                    + ("pr             (gh query unavailable)\n" if code and query else ""))
        commands = [[binary, "--lane-status", host, "sample"]]
        if original:
            commands.append(["bash", old, "status", "sample"])
        invocations = []
        for command in commands:
            arguments.unlink(missing_ok=True)
            result=subprocess.run(command, cwd=host, env=context, capture_output=True)
            assert (result.returncode,result.stdout,result.stderr)==(0,expected.encode(),b""),(command,result,expected)
            assert arguments.exists()==query
            if query:
                invocations.append(json.loads(arguments.read_bytes()))
                assert invocations[-1][:6]==["pr","list","--head",branch,"--json","number,isDraft,state,statusCheckRollup"]
        assert all(argv==invocations[0] for argv in invocations)
    compare(tree,"topic","pr             #42 draft=true OPEN\nchecks         [SUCCESS,,SKIPPED]\n", "yes", sha)
    (tree/"reading").write_text("uncommitted")
    compare(tree,"topic","", "no", sha)
    compare(top/"removed","deleted","")
    compare(top/"removed","topic","partial\n",remote=sha,code=1)
    gh.unlink()
    compare(top/"removed","deleted","",query=False)
