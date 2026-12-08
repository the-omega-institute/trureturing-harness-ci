"""Compare named negative compilation proofs on installed binaries and real fixture mutations."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

CASES = {
    "capability-proof": ("CS7036","tools/tests/CompileFailProof/MissingCapability.cs"),
    "banned-api-proof": ("RS0030","tools/tests/BannedApiCompileFailProof/BannedApiViolations.cs"),
}


def run(argv, name, root):
    proc = subprocess.run([*argv,name],cwd=root,capture_output=True,timeout=360,
        env=os.environ | {"DOTNET_NOLOGO":"1","DOTNET_CLI_TELEMETRY_OPTOUT":"1"})
    errors = set()
    for code, filename in ((v[0],Path(v[1]).name) for v in CASES.values()):
        errors.update((code,int(line),int(column)) for line,column in re.findall(
            re.escape(filename) + r"\((\d+),(\d+)\): error "+code+":",proc.stdout.decode()))
    markers = [json.loads(row.removeprefix("EXPECTED_DIAGNOSTIC ")) for row in proc.stdout.decode().splitlines()
               if row.startswith("EXPECTED_DIAGNOSTIC ")]
    return proc.returncode,errors,markers,proc.stderr.decode()


def qualify(driver, old, original, scratch):
    native = [driver,"compile-proof"]
    historical = ["dotnet",old,"compile-proof"]
    cold = scratch/"consumer"
    cold.mkdir()
    for name,(code,rel) in CASES.items():
        baseline = run(historical,name,original)
        assert baseline[0]==0 and not baseline[3] and baseline[2]==[
            dict(proof=name,diagnostic=code,status="matched",raw_exit=1)], baseline
        assert run(native,name,cold)==baseline
        source = original/rel
        body = source.read_bytes()
        project = cold/rel
        project.parent.mkdir(parents=True)
        alternatives = ([body.replace(b"            changes);",b"            changes, null!);"),
                         body.replace(b"MissingCapability",b"MissingCapability")+b"\n#error unrelated diagnostic\n"]
                        if name=="capability-proof" else
                        [body.replace(b"// banned-api-proof", b"// unmarked",1),
                         body + b"\n#error unrelated diagnostic\n"])
        for new in alternatives:
            assert new!=body
            try:
                source.write_bytes(new)
                project.write_bytes(new)
                prior = run(historical,name,original)
                result = run(native,name,cold)
                assert prior[0]==result[0]==1 and not prior[2] and not result[2],(prior,result)
                assert prior[3]==result[3]=="COMPILATION_PROOF_FAILED "+name+"\n"
            finally:
                source.write_bytes(body)
                project.unlink(missing_ok=True)
        assert run(native,name,cold)==baseline
        print("Installed compile-proof matched "+name+" diagnostics, incorrect inputs and recovery",flush=True)


if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("driver",type=Path)
    parser.add_argument("old",type=Path)
    parser.add_argument("source",type=Path)
    args=parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        qualify(args.driver.resolve(),args.old.resolve(),args.source.resolve(),Path(tmp))
