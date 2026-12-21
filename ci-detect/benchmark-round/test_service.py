"""Exercise an installed request issuer and its observer on the actual delegated ARM runner."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile

binary=Path(sys.argv[1]).resolve()
environment=os.environ | {"SCOPE":"218","REPEAT":"0"}
def service(*args, env=environment, check=True):
    return subprocess.run([binary,"service",*args],env=env,stdout=subprocess.PIPE,check=check,text=True)
def display(result):
    print(result.stdout,end="",flush=True)

with tempfile.TemporaryDirectory() as name:
    root=Path(name)
    result = lambda mode: subprocess.run([binary,"check-smoke",mode,root],capture_output=True)
    paths=[]
    for i,(driver,workers) in enumerate([("historical",1),("lake",1),("direct",1),("direct",2)]):
        row=dict(driver=driver,workers=workers,consumers=[0,0,3],verdicts=[0,0,3],snapshot="id",run=17,integration="same",
                 image="host",input_scope_hash="inputs",compiled_sha256="compiled",semantic_origins_sha256="origin",source_inputs_sha256="inputs",
                 outputs={"":"report",".sha256":"digest",".materials.zip":"archive",".input.attestation":"attested",
                          ".provenance.json":("original" if i==0 else "candidate")})
        path=root/f"{i}.json"
        path.write_text(json.dumps(row));paths.append(path)
        if i==0:
            assert result("original").returncode==0 and result("paired").returncode!=0
    assert result("paired").returncode==0 and result("original").returncode!=0
    row=json.loads(paths[0].read_bytes());row["source_inputs_sha256"]="other";paths[0].write_text(json.dumps(row))
    assert result("paired").returncode!=0
    if sys.platform=="linux" and os.environ.get("RUNNER_ARCH")=="ARM64":
        observations=json.loads(service("probe").stdout)
        assert observations["uid"]==os.getuid()!=0 and observations["arch"]=="aarch64"
        qualification=service("qualify");display(qualification)
        records=[json.loads(s) for s in qualification.stdout.splitlines() if s.startswith("{")]
        evidence,=[r for r in records if "leaves" in r]
        assert evidence["uid"]==os.getuid() and len({r["name"] for r in evidence["leaves"]})==4
        assert all(r["zero_swap"] and isinstance(r["name"],str) for r in evidence["leaves"])
        driver=root/"observe"
        driver.write_text("#!/usr/bin/python3\nimport json,os,sys\nprint(json.dumps(dict(argv=sys.argv[1:],uid=os.getuid(),group=open('/proc/self/cgroup').read().strip())))\nsys.exit(int(os.environ.get('EXIT_STATUS',0)))\n")
        driver.chmod(0o755)
        launcher_test = root / "test-launcher"
        subprocess.run(["rustc", "--edition=2024", Path(__file__).with_name("test_launcher.rs"), "-o", launcher_test], check=True)
        try:
            service("start")
            service("measure-native", launcher_test, binary.with_name("cgroup-launch"), env=environment | {"SMOKE":"false"})
            attachments=[json.loads(service("test-attachment").stdout) for _ in range(2)]
            assert attachments[0]["attachment"]==attachments[1]["attachment"]
            assert attachments[0]["workload"]["name"]!=attachments[1]["workload"]["name"]
            for smoke in ("false","true"):
                args=["round","--area",name,"--scope","218","--repeat","0","--evidence",name]
                selected=environment | {"SMOKE":smoke}
                for kind in ("measure-native","measure") if smoke=="false" else ("measure-native",):
                    row=json.loads(service(kind,driver,*args,env=selected).stdout)
                    parent=Path(attachments[0]["attachment"]).parent
                    assert row["uid"]==os.getuid() and row["group"]=="0::/"+str((parent/"observer").relative_to("/sys/fs/cgroup"))
                    assert row["argv"]==[*args,*(["--local-only"] if smoke=="true" else []),"--cgroup-parent",str(parent)]
                assert service("measure-native",driver,*args,env=selected|{"EXIT_STATUS":"23"},check=False).returncode==23
            assert service("measure-native",driver,env=environment|{"SMOKE":"true","SCOPE":"219"},check=False).returncode!=0
        finally:
            service("stop")
        assert not Path(evidence["observer"]).exists()
print("Validated the original and paired smoke paths",flush=True)
