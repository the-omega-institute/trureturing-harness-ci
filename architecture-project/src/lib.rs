//! Installed native ArchitectureTests command and optional report export.
pub mod execution;
pub mod filter;
mod installed;
pub mod native;
pub mod platform;
pub mod policy;
mod sources;
pub use sources::{RegisteredSources, registered_sources};

use policy::{prepared_project_path, project_test_assembly};
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

// The executable is single-use. Library callers never install process
// handlers. Git owns its process group until the corresponding wait ends.
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
struct Signals {
    pending: Arc<AtomicUsize>,
    immediate: Arc<AtomicBool>,
}
thread_local! {
    static SIGNALS: std::cell::OnceCell<Signals> = const { std::cell::OnceCell::new() };
}

fn ignored(sig: libc::c_int) -> io::Result<bool> {
    let mut old = std::mem::MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: sigaction only reads the disposition when the second argument
    // is null. It initializes the output on success.
    unsafe {
        if libc::sigaction(sig, std::ptr::null(), old.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(old.assume_init().sa_sigaction == libc::SIG_IGN)
    }
}

/// Entry for the installed process. Call once on the main thread.
pub fn run_cli(options: &[OsString]) -> Result<i32> {
    use signal_hook::flag::{register_conditional_default, register_usize};
    let pending = Arc::new(AtomicUsize::new(0));
    let immediate = Arc::new(AtomicBool::new(true));
    for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        if !ignored(sig)? {
            register_usize(sig, Arc::clone(&pending), sig as usize)?;
            register_conditional_default(sig, Arc::clone(&immediate))?;
        }
    }
    SIGNALS
        .with(|cell| cell.set(Signals { pending, immediate }))
        .map_err(|_| "architecture command already initialized")?;
    run(options)
}

fn supervise<T>(operation: impl FnOnce(&AtomicUsize) -> T) -> T {
    SIGNALS.with(|cell| {
        let Some(signals) = cell.get() else {
            return operation(&AtomicUsize::new(0));
        };
        signals.immediate.store(false, Ordering::SeqCst);
        let result = operation(&signals.pending);
        // Resume ordinary signal delivery first, so there is no window in
        // which a late interruption could escape both delivery paths.
        signals.immediate.store(true, Ordering::SeqCst);
        match policy::resume_after_git(signals.pending.load(Ordering::SeqCst)) {
            Ok(()) => result,
            Err(0) => std::process::exit(2),
            Err(sig) => {
                let _ = signal_hook::low_level::emulate_default_handler(sig);
                std::process::exit(128 + sig);
            }
        }
    })
}

fn filter_value(value: &OsStr) -> Option<&str> {
    value.to_str().filter(|value| !value.trim().is_empty())
}

fn select<'a>(project: &[u8], options: &'a [OsString]) -> Result<(&'static str, Option<&'a str>)> {
    let filter = options.get(2).and_then(|value| filter_value(value));
    let assembly = project_test_assembly(
        project,
        options.len(),
        options.get(1).map_or(b"", |value| value.as_encoded_bytes()),
        filter.is_some(),
    )
    .ok_or("USAGE: trureturing-admission project-test PROJECT [--filter FILTER] (select a published canonical project)")?;
    Ok((assembly, filter))
}

fn verify_prepared(path: &Path) -> Result<()> {
    use rustix::fs::{Mode, OFlags, open, openat};

    // Pin the directory once. Never follow a substituted leaf, wait for
    // a pipe, load the file as code or consult an adjacent manifest for trust.
    let parent = open(
        path.parent().ok_or("missing assembly directory")?,
        native::directory_flags(),
        Mode::empty(),
    )?;
    let digest = |ext: &str, size: u64| -> Result<String> {
        let name = Path::new(policy::ARCHITECTURE_DLL).with_extension(ext);
        let file = fs::File::from(openat(
            &parent,
            &name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        let meta = file.metadata()?;
        if !meta.is_file() || meta.len() != size {
            return Err(format!("invalid prepared input {}", name.display()).into());
        }
        let mut bytes = Vec::new();
        if file.take(size + 1).read_to_end(&mut bytes)? as u64 != size {
            return Err("prepared input changed during read".into());
        }
        Ok(sources::digest(&bytes))
    };
    let dll = digest("dll", 122_880)?;
    let deps = digest("deps.json", 24_246)?;
    let config = digest("runtimeconfig.json", 377)?;
    if !policy::prepared_identity(dll.as_bytes(), deps.as_bytes(), config.as_bytes()) {
        return Err("unsupported prepared ArchitectureTests producer".into());
    }
    Ok(())
}

fn git_path(host: &Path) -> Result<PathBuf> {
    use rustix::fs::{Access, access};
    let path = env::var_os("PATH").ok_or("missing PATH for Git")?;
    env::split_paths(&path)
        .map(|dir| host.join(dir).join("git"))
        .find(|file| file.is_file() && access(file, Access::EXEC_OK).is_ok())
        .ok_or_else(|| "no executable Git on PATH".into())
}

// No cases ran. Publish the requested empty result without constructing
// a nonempty execution or accepting it as evidence of a successful run.
fn empty_report(output: &Path) -> io::Result<()> {
    fs::create_dir_all(output)?;
    let dir = tempfile::Builder::new()
        .prefix("invocation.")
        .tempdir_in(output)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir.path())?;
    writeln!(
        tmp,
        r#"<TestRun id="{}" xmlns="http://microsoft.com/schemas/VisualStudio/TeamTest/2010">
<ResultSummary outcome="Completed"><Counters total="0" executed="0" passed="0" failed="0" error="0" timeout="0" aborted="0" notExecuted="0"/></ResultSummary></TestRun>"#,
        uuid::Uuid::new_v4()
    )?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(dir.path().join("canonical.trx"))
        .map_err(|e| e.error)?;
    let _ = dir.keep();
    Ok(())
}

fn accept(methods: usize, cases: usize, exported: bool) -> io::Result<()> {
    let evidence = if exported { "trx" } else { "native" };
    let message = format!(
        "TEST_ASSEMBLY_EVIDENCE_ACCEPTED assembly=StrataLint.ArchitectureTests evidence={evidence} executed={methods} cases={cases}\n"
    );
    let out = io::stdout().lock();
    let mut remaining = message.as_bytes();
    while !remaining.is_empty() {
        match rustix::io::write(&out, remaining) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => remaining = &remaining[n..],
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

pub fn run(options: &[OsString]) -> Result<i32> {
    let (prepared, options) = match options.split_first() {
        Some((flag, rest)) if flag == "--built-assembly" => (true, rest),
        _ => (false, options),
    };
    let input = options
        .first()
        .ok_or("USAGE: trureturing-admission project-test PROJECT or --built-assembly DLL")?;
    let logical = if prepared {
        let filename = input
            .as_encoded_bytes()
            .rsplit(|&b| b == b'/')
            .next()
            .unwrap_or_default();
        prepared_project_path(filename)
            .ok_or("unsupported prepared project test assembly")?
            .as_bytes()
    } else {
        input.as_encoded_bytes()
    };
    let (_, filter) = select(logical, options)?;
    let plan = execution::Plan::from_filter(filter)?;
    let host = env::current_dir()?;
    if prepared {
        verify_prepared(&host.join(input))?;
    }
    let output = env::var_os("TEST_RESULTS_DIRECTORY")
        .filter(|p| !p.is_empty())
        .map(|p| host.join(p));
    let executable = env::current_exe()?;
    let install = executable
        .parent()
        .ok_or("missing admission installation")?;
    if plan.cases().is_empty() {
        if let Some(root) = &output {
            installed::guard_output(install, root)?;
            empty_report(root)?;
        }
        return Err("TEST_EVIDENCE_FAILED project-test executed zero tests".into());
    }
    let git = git_path(&host)?;
    let run = installed::run_plan(install, &host, &git, &plan, output.as_deref())?;
    let summary = &run.summary;
    let code = policy::command_status(
        plan.cases().len(),
        summary.executed,
        summary.methods,
        summary.exit,
        output.is_some(),
        run.directory.is_some(),
    );
    if code == 0 {
        accept(summary.methods, summary.executed, run.directory.is_some())?;
    } else {
        let mut err = io::stderr().lock();
        for (id, result) in plan.cases().iter().zip(&run.results) {
            if !matches!(result, policy::CaseResult::Passed) {
                let _ = writeln!(err, "{}: {result:?}", id.display_name);
            }
        }
        let _ = writeln!(
            err,
            "TEST_EVIDENCE_FAILED selected={} executed={} methods={} exit={code}",
            plan.cases().len(),
            summary.executed,
            summary.methods
        );
    }
    Ok(code)
}
