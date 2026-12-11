"""Select the exact installed aggregate and detached admission Engine in the ordinary host."""

from hashlib import sha256
from pathlib import Path
from tempfile import TemporaryDirectory
import json
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
from compare import check, result

binary, host = [Path(arg).resolve() for arg in sys.argv[1:]]
pin_file = host / "Meta/tools-release.json"
pin = json.loads(pin_file.read_bytes())
assert pin["source_sha"] == "9a1740e55c7f8d0419d8049aea47a6e05488db38"
url = f"https://github.com/the-omega-institute/trureturing-tools/releases/download/{pin['version']}/trureturing-tools.tar.gz"
with TemporaryDirectory() as name:
    work = Path(name)
    archive = work / "tools.tar.gz"
    subprocess.run(["curl","--fail","--silent","--show-error","--location","--retry","2","--output",archive,url],check=True)
    assert sha256(archive.read_bytes()).hexdigest() == pin["sha256"]
    subprocess.run([sys.executable,"-I","-B",host/".github/scripts/install-tools.py","--archive",archive],cwd=host,check=True)
    subprocess.run(["make","-C","tools","dotnet"],cwd=host,check=True)
    original = host / "tools/scripts/agent/sl030-real-surface.sh"
    check(binary,host,original)
    # After withdrawing the aggregate, choose the Engine shipped by the host's admission pin.
    subprocess.run(["mise","-C",host/"Meta/current-admission","install","http:trureturing-admission"],cwd=host,check=True)
    path = subprocess.check_output(["mise","-C",host/"Meta/current-admission","which","--tool","http:trureturing-admission","trureturing-admission"],cwd=host,text=True).strip()
    engine = Path(path).resolve().parent / "managed/StrataLint.Engine.dll"
    assert engine.is_file()
    script = work / "original.sh"
    shutil.copyfile(original,script)
    pin_file.rename(work / "aggregate.json")
    (host/"tools").rename(work / "aggregate")
    try:
        selected=result([binary,host,"--engine",engine],host)
        assert selected[0] in (0,1) and selected[1].splitlines()[-1].startswith(b"REAL_SURFACE_RESULT files="), selected
        # The original executable expects the candidate's managed directory under this checkout.
        cli=host/"tools/StrataLint.Cli/bin/Release"
        cli.mkdir(parents=True)
        (cli/"net10.0").symlink_to(engine.parent,target_is_directory=True)
        try:
            matched=result(["bash",script,host],host)
            assert selected==matched,(selected,matched)
        finally:
            shutil.rmtree(host/"tools")
    finally:
        (work/"aggregate").rename(host/"tools")
        (work/"aggregate.json").rename(pin_file)
    print("PASS ordinary installed inventory and detached admission Engine on the aggregate-free tree")
