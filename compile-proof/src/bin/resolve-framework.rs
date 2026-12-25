//! Ask the installed .NET host to resolve the SDK-generated framework
//! requirement. No application assembly or runtime is loaded. Keep the
//! host's native libraries and error streams isolated from the proof CLI.
use std::{
    env,
    ffi::{CStr, CString, c_char, c_void},
    mem::{size_of, transmute},
    os::unix::ffi::OsStrExt,
    path::Path,
    ptr,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

// Unix ABIs from the SDK's nethost.h and hostfxr.h.
#[repr(C)]
struct Locate {
    size: usize,
    assembly_path: *const c_char,
    dotnet_root: *const c_char,
}

#[repr(C)]
struct Initialize {
    size: usize,
    host_path: *const c_char,
    dotnet_root: *const c_char,
}

type Find = unsafe extern "C" fn(*mut c_char, *mut usize, *const Locate) -> i32;
type HostMain = unsafe extern "C" fn(
    i32,
    *const *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
) -> i32;
type Init = unsafe extern "C" fn(*const c_char, *const Initialize, *mut *mut c_void) -> i32;
type Close = unsafe extern "C" fn(*mut c_void) -> i32;

fn path(p: &Path) -> Result<CString> {
    Ok(CString::new(p.as_os_str().as_bytes())?)
}

fn library(file: &CStr) -> Result<*mut c_void> {
    // SAFETY: paths are terminated. Both libraries remain loaded for the
    // lifetime of this single-use child, including all calls to their symbols.
    let handle = unsafe { libc::dlopen(file.as_ptr(), libc::RTLD_LOCAL | libc::RTLD_NOW) };
    if handle.is_null() {
        return Err(format!("cannot load {}", file.to_string_lossy()).into());
    }
    Ok(handle)
}

fn symbol(handle: *mut c_void, name: &CStr) -> Result<*mut c_void> {
    // SAFETY: callers pass a live dlopen handle and a terminated SDK export.
    let address = unsafe { libc::dlsym(handle, name.as_ptr()) };
    if address.is_null() {
        return Err(format!("cannot resolve {}", name.to_string_lossy()).into());
    }
    Ok(address)
}

fn resolve() -> Result<i32> {
    let root = env::args_os().nth(1).ok_or("missing dotnet root")?;
    let dir = Path::new(&root);
    let root = path(&dir.join(""))?;
    let exe = env::current_exe()?;
    let native = exe.parent().ok_or("missing native tools")?;
    let installation = native.parent().ok_or("missing installation")?;
    let host = path(&installation.join("trureturing-admission"))?;
    let config = path(&installation.join("managed/StrataLint.Engine.runtimeconfig.json"))?;
    let library_name = format!("libnethost{}", env::consts::DLL_SUFFIX);
    let resolver = library(&path(&native.join(library_name))?)?;
    let locate = Locate {
        size: size_of::<Locate>(),
        assembly_path: ptr::null(),
        dotnet_root: root.as_ptr(),
    };
    // SAFETY: get_hostfxr_path has the Find ABI. The SDK accepts a null
    // buffer to return the required size including its terminating NUL.
    let find: Find = unsafe { transmute(symbol(resolver, c"get_hostfxr_path")?) };
    let mut len = 0;
    let query = unsafe { find(ptr::null_mut(), &mut len, &locate) };
    if len == 0 {
        return Ok(query);
    }
    let mut buffer = vec![0u8; len];
    // SAFETY: len is the allocated capacity in Unix char_t units. root and
    // locate remain live until the call returns.
    let status = unsafe { find(buffer.as_mut_ptr().cast(), &mut len, &locate) };
    if status != 0 {
        return Ok(status);
    }
    let fxr = library(CStr::from_bytes_until_nul(&buffer)?)?;
    if env::args_os().nth(2).as_deref() == Some(std::ffi::OsStr::new("--list-runtimes")) {
        // Ask this installation's hostfxr for one complete inventory. It
        // chooses the versions and ordering. No SDK or application runs.
        let muxer = path(&dir.join("dotnet"))?;
        let app = path(&dir.join("dotnet.dll"))?;
        let argv = [muxer.as_ptr(), c"--list-runtimes".as_ptr(), ptr::null()];
        // SAFETY: this is the Unix hostfxr_main_startupinfo ABI. All paths
        // and argv are NUL-terminated and remain live for the call.
        unsafe {
            let main: HostMain = transmute(symbol(fxr, c"hostfxr_main_startupinfo")?);
            return Ok(main(
                2,
                argv.as_ptr(),
                muxer.as_ptr(),
                root.as_ptr(),
                app.as_ptr(),
            ));
        }
    }
    let parameters = Initialize {
        size: size_of::<Initialize>(),
        host_path: host.as_ptr(),
        dotnet_root: root.as_ptr(),
    };
    let mut context = ptr::null_mut();
    // SAFETY: these are the hostfxr.h ABIs. All arguments live through
    // initialization. Close only the non-null context supplied by this host.
    unsafe {
        let init: Init = transmute(symbol(fxr, c"hostfxr_initialize_for_runtime_config")?);
        let close: Close = transmute(symbol(fxr, c"hostfxr_close")?);
        let result = init(config.as_ptr(), &parameters, &mut context);
        if !context.is_null() {
            close(context);
        }
        Ok(result)
    }
}

fn main() {
    match resolve() {
        Ok(status) => std::process::exit(status),
        Err(error) => {
            eprintln!("INFRASTRUCTURE_FAILURE compile-proof: {error}");
            std::process::exit(2);
        }
    }
}
