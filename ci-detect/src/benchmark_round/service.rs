// The hosted compute agent and each transient service are siblings. Only systemd creates
// the delegated service. The driver, observer and request processes run as the runner.
use super::{Result, linux, policy, require, smoke};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env,
    ffi::OsString,
    fs,
    io::{Read, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        linux::net::SocketAddrExt,
        unix::{
            ffi::OsStrExt,
            fs::MetadataExt,
            net::{SocketAddr, UnixDatagram, UnixStream},
            process::{CommandExt, ExitStatusExt},
        },
    },
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

const MOUNT: &str = "/sys/fs/cgroup";
const ORIGINAL: &str = "/sys/fs/cgroup/system.slice/hosted-compute-agent.service";
const LIMITS: &[&str] = &[
    "memory.min",
    "memory.low",
    "memory.high",
    "memory.max",
    "memory.swap.high",
    "memory.swap.max",
    "pids.max",
    "cpu.max",
    "cpuset.cpus.effective",
    "cpuset.mems.effective",
];
type Controls = BTreeMap<String, String>;

fn success(status: ExitStatus) -> Result<()> {
    require(
        status.success(),
        format!("service command failed: {status}"),
    )
}
fn status_code(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}
fn contents(path: &Path) -> Result<String> {
    Ok(fs::read_to_string(path)?.trim().to_owned())
}
fn controls(group: &Path, names: &[&str]) -> Result<Controls> {
    let mut out = Controls::new();
    for &name in names {
        if !matches!(name, "cgroup.controllers" | "cgroup.type")
            && let Some(v) = linux::control(&group.join(name))?
        {
            out.insert(name.to_owned(), v);
        }
    }
    Ok(out)
}
fn settings(group: &Path) -> Result<Controls> {
    controls(group, linux::CONTROLS)
}

fn counts(path: &Path, keys: &[&str]) -> Result<BTreeMap<String, u64>> {
    Ok(linux::counters(&fs::read_to_string(path)?, keys)?)
}
fn sample(group: &Path) -> Result<Value> {
    let mut s = json!({});
    for name in ["memory.swap.peak", "memory.swap.current", "memory.peak"] {
        if let Some(text) = linux::control(&group.join(name))? {
            s[name] = json!(text.parse::<u64>()?);
        }
    }
    for (name, keys) in [
        ("memory.stat", ["pswpin", "pswpout"]),
        ("memory.events", ["oom", "oom_kill"]),
    ] {
        if group.join(name).try_exists()? {
            s[name] = json!(counts(&group.join(name), &keys)?);
        }
    }
    if let Some(pressure) = linux::control(&group.join("memory.pressure"))? {
        let mut totals = BTreeMap::new();
        for row in pressure.lines() {
            let mut columns = row.split_whitespace();
            let kind = columns.next().ok_or("missing pressure kind")?;
            let total = columns
                .find_map(|c| c.strip_prefix("total="))
                .ok_or("missing pressure total")?
                .parse::<u64>()?;
            require(
                totals.insert(kind, total).is_none(),
                "duplicate pressure kind",
            )?;
        }
        s["memory.pressure"] = json!(totals);
    }
    Ok(s)
}
fn zero(row: &Value, keys: &[&str]) -> bool {
    keys.iter().all(|k| row[*k].as_u64() == Some(0))
}
fn check_leaf(parent: &Path, observer: Option<&Path>) -> Result<Value> {
    let leaf = tempfile::Builder::new()
        .prefix("report-probe-")
        .tempdir_in(parent)?
        .keep();
    let inspect = || -> Result<Value> {
        if let Some(observer) = observer {
            require(
                settings(&leaf)? == settings(observer)?,
                "observer and request have different resource controls",
            )?;
        }
        require(
            contents(&leaf.join("cgroup.procs"))?.is_empty(),
            "new cgroup already contains a process",
        )?;
        let before = sample(&leaf)?;
        if before["memory.stat"].as_object().map(|o| o.len()) != Some(2)
            || before["memory.swap.peak"].as_u64().is_none()
            || before["memory.peak"].as_u64().is_none()
            || before["memory.pressure"].as_object().map(|o| o.len()) != Some(2)
        {
            return Ok(json!({"outcome":"counters-unavailable","before":before}));
        }
        require(
            before["memory.swap.peak"] == json!(0)
                && zero(&before["memory.stat"], &["pswpin", "pswpout"]),
            "new cgroup has recorded swap activity",
        )?;
        let mut cmd = Command::new(env::current_exe()?);
        cmd.args(["service", "allocate"]);
        let file = fs::OpenOptions::new()
            .write(true)
            .open(leaf.join("cgroup.procs"))?;
        // Linux accepts 0 to move the writing process. The child only calls write(2) before exec.
        unsafe {
            cmd.pre_exec(move || {
                if libc::write(file.as_raw_fd(), b"0".as_ptr().cast(), 1) == 1 {
                    Ok(())
                } else {
                    Err(std::io::Error::last_os_error())
                }
            });
        }
        let status = cmd.status()?;
        linux::empty(&leaf, false)?;
        if !status.success() {
            return Ok(
                json!({"outcome":"child-placement-or-execution-failed","exit":status_code(status)}),
            );
        }
        let after = sample(&leaf)?;
        require(
            after["memory.peak"].as_u64() > before["memory.peak"].as_u64(),
            "allocated pages were not charged",
        )?;
        Ok(
            json!({"outcome":"measured","name":leaf.file_name().and_then(|s|s.to_str()).ok_or("invalid probe leaf")?,"inode":fs::metadata(&leaf)?.ino(),"before":before,
                  "zero_swap":after["memory.swap.peak"]==json!(0) && zero(&after["memory.stat"],&["pswpin","pswpout"]),"after":after}),
        )
    };
    let result = inspect();
    linux::empty(&leaf, true)?;
    fs::remove_dir(&leaf)?;
    result
}
fn ancestry(parent: &Path) -> Result<BTreeMap<PathBuf, Controls>> {
    parent
        .ancestors()
        .take_while(|p| p.starts_with(MOUNT))
        .map(|p| Ok((p.to_owned(), settings(p)?)))
        .collect()
}
fn affinity() -> Result<Vec<usize>> {
    let status = fs::read_to_string("/proc/self/status")?;
    let list = status
        .lines()
        .find_map(|l| l.strip_prefix("Cpus_allowed_list:"))
        .ok_or("missing process affinity")?
        .trim();
    let mut out = Vec::new();
    for part in list.split(',') {
        let (a, b) = part.split_once('-').unwrap_or((part, part));
        let (a, b) = (a.parse::<usize>()?, b.parse::<usize>()?);
        require(a <= b && b < 1_048_576, "invalid affinity range")?;
        out.extend(a..=b);
    }
    Ok(out)
}
fn unit() -> Result<String> {
    let mut pieces = Vec::new();
    for key in ["GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT", "SCOPE", "REPEAT"] {
        let value = env::var(key)?;
        require(
            (1..=20).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit()),
            "invalid benchmark run identity",
        )?;
        pieces.push(value);
    }
    Ok(format!("report-bench-{}.service", pieces.join("-")))
}
fn users() -> Result<([u32; 3], [u32; 3])> {
    let mut uid = [0; 3];
    let mut gid = [0; 3];
    unsafe {
        if libc::getresuid(&mut uid[0], &mut uid[1], &mut uid[2]) != 0
            || libc::getresgid(&mut gid[0], &mut gid[1], &mut gid[2]) != 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    require(
        uid[0] != 0 && uid[1] == uid[0] && gid[0] == gid[1],
        "ordinary runner credentials required",
    )?;
    Ok((uid, gid))
}
fn start(original: &Path, persistent: bool) -> Result<()> {
    require(
        original == Path::new(ORIGINAL),
        "unsupported original runner service",
    )?;
    let (uid, gid) = users()?;
    let config = settings(original)?;
    let service = if persistent {
        unit()?
    } else {
        format!("report-qual-{}.service", std::process::id())
    };
    let cpus = affinity()?
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    let mut command = Command::new("/usr/bin/sudo");
    command.args([
        "-n",
        "/usr/bin/systemd-run",
        "--system",
        "--no-ask-password",
        "--quiet",
        "--collect",
        "--slice=system.slice",
        "--expand-environment=no",
    ]);
    if persistent {
        command.arg("--service-type=notify");
    } else {
        command.args(["--wait", "--pipe", "--service-type=exec"]);
    }
    let tasks = config
        .get("pids.max")
        .ok_or("missing pids.max")?
        .parse::<u64>()?;
    command.args([
        format!("--unit={service}"),
        format!("--uid={}", uid[0]),
        format!("--gid={}", gid[0]),
    ]);
    for property in [
        "Delegate=cpu cpuset io memory pids".into(),
        "DelegateSubgroup=observer".into(),
        format!("TasksMax={tasks}"),
        format!("AllowedCPUs={}", config["cpuset.cpus.effective"]),
        format!("AllowedMemoryNodes={}", config["cpuset.mems.effective"]),
        format!("CPUAffinity={}", cpus.join(" ")),
        format!(
            "OOMPolicy={}",
            if config.get("memory.oom.group").is_some_and(|v| v == "1") {
                "kill"
            } else {
                "continue"
            }
        ),
    ] {
        command.arg(format!("--property={property}"));
    }
    let before = counts(&original.join("memory.stat"), &["pswpin", "pswpout"])?;
    let global = linux::swap_pages()?;
    command
        .arg("--")
        .arg(env::current_exe()?)
        .args(["service", if persistent { "hold" } else { "inside" }])
        .arg(original)
        .args([
            uid[0].to_string(),
            gid[0].to_string(),
            cpus.join(","),
            service.clone(),
        ]);
    success(command.status()?)?;
    if !persistent {
        println!(
            "{}",
            json!({"original_before":before,"original_after":counts(&original.join("memory.stat"),&["pswpin","pswpout"])?,"global_before":global,"global_after":linux::swap_pages()?})
        );
    }
    Ok(())
}
fn inside(args: &[OsString], holder: bool, observer: &Path) -> Result<()> {
    let [original, uid, gid, affinity_arg, unit_name] = args else {
        return Err("invalid service environment".into());
    };
    let original = Path::new(original);
    require(original == Path::new(ORIGINAL), "unexpected runner service")?;
    let text = |s: &OsString| {
        s.to_str()
            .map(str::to_owned)
            .ok_or("invalid service argument")
    };
    let uid = text(uid)?.parse::<u32>()?;
    let gid = text(gid)?.parse::<u32>()?;
    let cpus = affinity()?;
    let expected = text(affinity_arg)?
        .split(',')
        .map(str::parse)
        .collect::<std::result::Result<Vec<usize>, _>>()?;
    let parent = observer.parent().ok_or("missing delegated parent")?;
    let (actual_uid, actual_gid) = users()?;
    require(
        policy::observer_admitted(
            uid != 0,
            actual_uid == [uid; 3] && actual_gid == [gid; 3],
            parent == original.parent().unwrap().join(unit_name)
                && observer.file_name().is_some_and(|s| s == "observer"),
            cpus == expected,
            settings(original)? == settings(parent)?,
        ),
        "service identity, affinity or controls differ",
    )?;
    fs::write(
        parent.join("cgroup.subtree_control"),
        "+cpuset +cpu +io +memory +pids",
    )?;
    if holder {
        let notify = env::var_os("NOTIFY_SOCKET").ok_or("systemd readiness socket missing")?;
        let addr = if let Some(name) = notify.as_bytes().strip_prefix(b"@") {
            SocketAddr::from_abstract_name(name)?
        } else {
            SocketAddr::from_pathname(Path::new(&notify))?
        };
        UnixDatagram::unbound()?.send_to_addr(b"READY=1", &addr)?;
        return Err(Command::new("/usr/bin/sleep").arg("6h").exec().into());
    }
    let ancestors = ancestry(parent)?;
    let mut rows = Vec::new();
    for _ in 0..4 {
        let row = check_leaf(parent, Some(observer))?;
        require(
            row["outcome"] == "measured"
                && row["zero_swap"] == true
                && zero(&row["after"]["memory.events"], &["oom", "oom_kill"]),
            "leaf qualification failed",
        )?;
        rows.push(row);
    }
    require(
        ancestry(parent)? == ancestors,
        "ancestor controls changed during qualification",
    )?;
    println!(
        "{}",
        json!({"original":original,"parent":parent,"observer":observer,"uid":uid,"gid":gid,"affinity":cpus,
        "boot":contents(Path::new("/proc/sys/kernel/random/boot_id"))?,"controls":settings(parent)?,"observer_controls":settings(observer)?,"ancestors":ancestors,"leaves":rows})
    );
    Ok(())
}

fn attach(original: &Path, args: &[OsString]) -> Result<()> {
    require(
        original == Path::new(ORIGINAL),
        "unsupported original runner service",
    )?;
    let unit = unit()?;
    let parent = original.parent().unwrap().join(&unit);
    require(
        settings(&parent)? == settings(original)?,
        "benchmark service controls differ from the runner",
    )?;
    let (mut sender, receiver) = UnixStream::pair()?;
    let fd = receiver.as_raw_fd();
    let mut command = Command::new(env::current_exe()?);
    command
        .args(["service", "attached"])
        .arg(fd.to_string())
        .arg(&parent)
        .args(args);
    unsafe {
        command.pre_exec(move || {
            if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        });
    }
    let mut child = command.spawn()?;
    drop(receiver);
    let handshake = || -> Result<()> {
        let pid = child.id().to_string();
        success(
            Command::new("/usr/bin/sudo")
                .args([
                    "-n",
                    "/usr/bin/busctl",
                    "--system",
                    "call",
                    "org.freedesktop.systemd1",
                    "/org/freedesktop/systemd1",
                    "org.freedesktop.systemd1.Manager",
                    "AttachProcessesToUnit",
                    "ssau",
                    &unit,
                    "/observer",
                    "1",
                    &pid,
                ])
                .status()?,
        )?;
        let expected = format!(
            "0::/{}",
            parent.join("observer").strip_prefix(MOUNT)?.display()
        );
        require(
            contents(Path::new(&format!("/proc/{pid}/cgroup")))? == expected,
            "ordinary observer entered a different cgroup",
        )?;
        Ok(())
    }()
    .and_then(|()| Ok(sender.write_all(b"y")?));
    drop(sender);
    let status = child.wait()?;
    handshake?;
    if !status.success() {
        std::process::exit(status_code(status));
    }
    Ok(())
}

const LEGACY_TRIAL: &str = r#"
import runpy, sys, subprocess, tempfile
from pathlib import Path
driver, area, evidence, parent, mode_file = map(Path,sys.argv[1:])
sys.path.insert(0,str(driver.parent))
bench=runpy.run_path(str(driver))
bench['pinned'](218)
evidence.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=area) as folder:
    launcher=Path(folder)/'cgroup-launch'
    subprocess.run(['cc','-O2','-Wall','-Werror',driver.with_name('cgroup_launch.c'),'-o',launcher],check=True)
    historical=bench['historical']()
    for name,workers in ([('historical',1)] if historical else bench['CONFIGS']):
        bench['trial'](area,218,0,'local',name,workers,evidence,parent,launcher)
if historical:
    import json,request_cgroup
    request_cgroup.validate_set([json.loads(path.read_bytes()) for path in evidence.glob('*.json')])
mode_file.write_text("historical" if historical else "candidate")
"#;

fn historical_smoke(driver: &Path, args: &[OsString], parent: &Path) -> Result<()> {
    require(
        env::consts::ARCH == "aarch64" && env::var("RUNNER_ARCH")? == "ARM64",
        "smoke requires the fixed ARM host",
    )?;
    let parameter = |flag: &str| -> Result<&Path> {
        let i = args
            .iter()
            .position(|a| a == flag)
            .ok_or("missing smoke parameter")?;
        Ok(Path::new(args.get(i + 1).ok_or("missing smoke value")?))
    };
    let area = parameter("--area")?;
    let evidence = parameter("--evidence")?;
    let original = Path::new(&env::var_os("RUNNER_TEMP").ok_or("missing RUNNER_TEMP")?)
        .join("original-results");
    // Preserve the driver's historical() selection. Only the final historical pass compares
    // report outputs, since the first candidate pass may have produced just three samples.
    let mut child = Command::new("/usr/bin/python3");
    let mode_file = tempfile::NamedTempFile::new_in(area)?;
    success(
        child
            .args(["-I", "-B", "-c", LEGACY_TRIAL])
            .arg(driver)
            .arg(area)
            .arg(evidence)
            .arg(parent)
            .arg(mode_file.path())
            .status()?,
    )?;
    match contents(mode_file.path())?.as_str() {
        "historical" => {
            smoke::check(evidence, evidence == original)?;
            if evidence != original {
                println!("Four local requests validated under the same delegated service");
            }
        }
        "candidate" => {}
        _ => return Err("historical driver did not record its execution mode".into()),
    }
    Ok(())
}
fn attached(args: &[OsString]) -> Result<()> {
    let [fd, parent, kind, rest @ ..] = args else {
        return Err("invalid attached observer request".into());
    };
    let fd = fd.to_str().ok_or("missing latch")?.parse::<i32>()?;
    require(fd >= 3, "invalid latch")?;
    let mut signal = [0u8; 1];
    unsafe { UnixStream::from_raw_fd(fd) }.read_exact(&mut signal)?;
    let parent = Path::new(parent);
    let group = linux::own_cgroup()?;
    let expected = Path::new(ORIGINAL).parent().unwrap().join(unit()?);
    require(
        signal == *b"y" && parent == expected && group == parent.join("observer"),
        "observer outside the prepared unit",
    )?;
    if kind == "test-attachment" {
        require(rest.is_empty(), "unexpected attachment arguments")?;
        let workload = check_leaf(parent, Some(&group))?;
        require(
            workload["outcome"] == "measured" && workload["zero_swap"] == true,
            "attachment request failed qualification",
        )?;
        println!(
            "{}",
            json!({"attachment":group,"uid":users()?.0[0],"workload":workload})
        );
        return Ok(());
    }
    let [driver, argv @ ..] = rest else {
        return Err("missing benchmark driver".into());
    };
    let driver = fs::canonicalize(driver)?;
    let native = kind == "measure-native";
    require(native || kind == "measure", "unknown observer operation")?;
    let local = env::var("SMOKE").as_deref() == Ok("true");
    if local {
        require(
            env::var("SCOPE").as_deref() == Ok("218") && env::var("REPEAT").as_deref() == Ok("0"),
            "unexpected historical snapshot or round for smoke",
        )?;
        if !native {
            return historical_smoke(&driver, argv, parent);
        }
    }
    let mut command = if native {
        Command::new(&driver)
    } else {
        let mut c = Command::new("/usr/bin/python3");
        c.arg("-B").arg(driver);
        c
    };
    command.args(argv);
    if local {
        command.arg("--local-only");
    }
    Err(command.arg("--cgroup-parent").arg(parent).exec().into())
}
fn probe(group: &Path) -> Result<()> {
    let mut ancestry = Vec::new();
    for path in group.ancestors().take_while(|p| p.starts_with(MOUNT)) {
        let write_access = |p: &Path, flags| -> bool {
            std::ffi::CString::new(p.as_os_str().as_bytes())
                .is_ok_and(|s| unsafe { libc::access(s.as_ptr(), flags) == 0 })
        };
        let words = |key: &str| -> Result<Vec<String>> {
            Ok(contents(&path.join(key))?
                .split_whitespace()
                .map(str::to_owned)
                .collect())
        };
        let rel = path.strip_prefix(MOUNT)?;
        let rel = if rel.as_os_str().is_empty() {
            Path::new(".")
        } else {
            rel
        };
        ancestry.push(json!({"path":rel,"subtree_control":words("cgroup.subtree_control")?,"controllers":words("cgroup.controllers")?,
            "mkdir_access":write_access(path,libc::W_OK|libc::X_OK),"procs_write_access":write_access(&path.join("cgroup.procs"),libc::W_OK),
            "subtree_write_access":write_access(&path.join("cgroup.subtree_control"),libc::W_OK),"limits":controls(path,LIMITS)?}));
    }
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    if unsafe { libc::statvfs(c"/sys/fs/cgroup".as_ptr(), stat.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let readonly = (unsafe { stat.assume_init() }.f_flag & libc::ST_RDONLY) != 0;
    let global = linux::swap_pages()?;
    let baseline = sample(group)?;
    let info = &ancestry[0];
    let observation = if readonly
        || info["mkdir_access"] != true
        || !info["subtree_control"]
            .as_array()
            .unwrap()
            .contains(&json!("memory"))
    {
        json!({"outcome":"no-delegated-memory-child-under-original"})
    } else {
        match check_leaf(group, None) {
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied) =>
            {
                json!({"outcome":"kernel-denied-delegation","error":e.to_string()})
            }
            other => other?,
        }
    };
    let version = Command::new("systemctl")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|s| s.lines().next().map(str::to_owned));
    let (uid, gid) = users()?;
    let orig_unit = group
        .ancestors()
        .filter_map(|p| p.file_name()?.to_str())
        .find(|s| s.ends_with(".scope") || s.ends_with(".service"));
    let machine = Command::new("uname").arg("-m").output()?;
    success(machine.status)?;
    println!(
        "{}",
        json!({"uid":uid[0],"gid":gid[0],"kernel":contents(Path::new("/proc/sys/kernel/osrelease"))?,
        "arch":std::str::from_utf8(&machine.stdout)?.trim(),"pid1":contents(Path::new("/proc/1/comm"))?,"systemd":version,
        "image_version":env::var("ImageVersion").ok(),"original":format!("/{}",group.strip_prefix(MOUNT)?.display()),"unit":orig_unit,
        "mount_readonly":readonly,"ancestry":ancestry,"global_before":global,"original_sample":baseline,"selftest":observation,
        "global_after":linux::swap_pages()?})
    );
    Ok(())
}
pub(super) fn run(args: Vec<OsString>) -> Result<()> {
    let (uid, _) = users()?;
    let (name, rest) = args.split_first().ok_or("missing service operation")?;
    let name = name.to_str().ok_or("invalid service operation")?;
    if name == "attached" {
        return attached(rest);
    }
    if name == "allocate" && rest.is_empty() {
        let mut pages = vec![0u8; 1024 * 1024];
        for page in pages.chunks_mut(4096) {
            std::hint::black_box(page)[0] = 1;
        }
        std::hint::black_box(pages);
        return Ok(());
    }
    if name == "probe"
        && rest.is_empty()
        && !fs::read_to_string("/proc/self/cgroup")?
            .lines()
            .any(|l| l.starts_with("0::"))
    {
        println!(
            "{}",
            json!({"uid":uid[0],"outcome":"unified-cgroup-unavailable"})
        );
        return Ok(());
    }
    let group = linux::own_cgroup()?;
    match (name, rest) {
        ("probe", []) => probe(&group),
        ("start", []) => start(&group, true),
        ("qualify", []) => start(&group, false),
        ("stop", []) => {
            require(
                group == Path::new(ORIGINAL),
                "unsupported original runner service",
            )?;
            let name = unit()?;
            if group.parent().unwrap().join(&name).try_exists()? {
                success(
                    Command::new("/usr/bin/sudo")
                        .args(["-n", "/usr/bin/systemctl", "stop", &name])
                        .status()?,
                )?;
            }
            Ok(())
        }
        ("test-attachment", []) | ("measure" | "measure-native", [_, ..]) => attach(&group, &args),
        ("inside" | "hold", _) => inside(rest, name == "hold", &group),
        _ => Err("unknown benchmark resource service command".into()),
    }
}
