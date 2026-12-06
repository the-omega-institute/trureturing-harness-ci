"""Exercise the packaged shutdown command with the process table and SDK as controlled inputs."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def run(binary, root, label, sdk_status, survivor):
    invoked = root / "shutdown"
    invoked.unlink(missing_ok=True)
    env = os.environ | {
        "PATH": str(root) + os.pathsep + os.environ["PATH"],
        "RUNNER_TEMP": str(root), "GITHUB_SHA": "controller", "CANDIDATE_SHA": "candidate",
        "SDK_STATUS": str(sdk_status), "SERVER_PID": str(os.getpid()), "SURVIVES": str(int(survivor)),
    }
    trial = subprocess.run([binary, "shutdown-build-servers", label], env=env, capture_output=True, text=True)
    assert trial.returncode == (sdk_status or int(survivor)), trial
    assert invoked.read_text() == "build-server shutdown\n"
    value = json.loads(trial.stdout)
    assert value == json.loads((root / "bench" / f"build-server-{label}.json").read_bytes())
    servers = {str(os.getpid()): "MSBuild"}
    assert value.pop("before") == servers
    assert value.pop("after") == (servers if survivor else {})
    command = value.pop("command_seconds")
    elapsed = value.pop("elapsed_seconds")
    assert 0 <= command <= elapsed and (not survivor or elapsed - command >= 9.9)
    assert value == dict(command=["dotnet", "build-server", "shutdown"], exit_code=sdk_status,
                         candidate="candidate", controller="controller", release=label)


binary = Path(sys.argv[1]).resolve()
with tempfile.TemporaryDirectory() as name:
    root = Path(name)
    (root / "bench").mkdir()
    (root / "dotnet").write_text('#!/bin/sh\necho "$*" > "$RUNNER_TEMP/shutdown"\nexit "$SDK_STATUS"\n')
    (root / "ps").write_text("""#!/bin/sh
test "$#" = 4 && test "$1" = -u && test "$3" = -o && test "$4" = 'pid=,comm=,args=' || exit 90
if [ ! -f "$RUNNER_TEMP/shutdown" ] || [ "$SURVIVES" = 1 ]; then
  echo "$SERVER_PID MSBuild dotnet /sdk/MSBuild.dll /nodeMode:1"
fi
echo '53 dotnet dotnet restore'
""")
    for cmd in ("ps", "dotnet"):
        (root / cmd).chmod(0o755)
    run(binary, root, "candidate", 0, False)
    run(binary, root, "historical", 23, False)
    run(binary, root, "candidate", 0, True)
print("Validated build-server shutdown, surviving processes and SDK exit propagation")
