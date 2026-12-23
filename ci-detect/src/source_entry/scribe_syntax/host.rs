//! Resolve the installed Scribe assembly in a single application context.
//! Signatures and constants follow hostfxr.h and coreclr_delegates.h (.NET 10).
mod locator;

use super::{Count, Methods, Scan};
use std::ffi::{CStr, CString, c_char, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;

type Handle = *mut c_void;
type Text = *const c_char;
type Initialize = unsafe extern "C" fn(i32, *const Text, Handle, *mut Handle) -> i32;
type Delegate = unsafe extern "C" fn(Handle, i32, *mut Handle) -> i32;
type Close = unsafe extern "C" fn(Handle) -> i32;
type GetPointer = unsafe extern "C" fn(Text, Text, Text, Handle, Handle, *mut Handle) -> i32;
const GET_FUNCTION_POINTER: i32 = 6;
const UNMANAGED_CALLERS_ONLY: Text = -1isize as Text;
const SYNTAX: &CStr = c"StrataLint.Scribe.ScopedSyntax, StrataLint.Scribe";
const SESSION: &CStr = c"StrataLint.Scribe.ScopedSession, StrataLint.Scribe";

pub(super) struct Runtime(GetPointer);

impl Runtime {
    pub(super) fn session(&self, name: &CStr) -> Result<Handle, String> {
        self.method(SESSION, name)
    }

    fn method(&self, class: &CStr, name: &CStr) -> Result<Handle, String> {
        let mut entry = null_mut();
        // SAFETY: hdt_get_function_pointer, default load context, fixed
        // assembly and a static UnmanagedCallersOnly method.
        let code = unsafe {
            (self.0)(
                class.as_ptr(),
                name.as_ptr(),
                UNMANAGED_CALLERS_ONLY,
                null_mut(),
                null_mut(),
                &mut entry,
            )
        };
        checked(&name.to_string_lossy(), code, entry)
    }
}

struct Library(Handle);
impl Drop for Library {
    fn drop(&mut self) {
        // The runtime owns managed function pointers after initialization.
        unsafe {
            libc::dlclose(self.0);
        }
    }
}

impl Library {
    // SAFETY: only use trusted native libraries with the expected architecture.
    unsafe fn open(path: &Path) -> Result<Self, String> {
        let name = CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
        let raw = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if raw.is_null() {
            return Err(format!("Cannot load .NET host {}", path.display()));
        }
        Ok(Self(raw))
    }

    fn symbol(&self, name: &CStr) -> Result<Handle, String> {
        // All callers pass a fixed hostfxr symbol and match its C signature.
        let symbol = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        if symbol.is_null() {
            Err(format!(
                "Missing .NET host symbol {}",
                name.to_string_lossy()
            ))
        } else {
            Ok(symbol)
        }
    }
}

fn checked(stage: &str, code: i32, handle: Handle) -> Result<Handle, String> {
    if code != 0 || handle.is_null() {
        Err(format!("Scribe {stage} failed ({code:#010x})"))
    } else {
        Ok(handle)
    }
}

pub(super) unsafe fn load_installed(repository: &Path, managed: &Path) -> Result<Methods, String> {
    // SAFETY: nethost is shipped alongside Scribe in the verified package.
    let fxr = locator::locate(repository, managed)?;
    unsafe { load(&fxr, managed) }
}

// The caller supplies the trusted library and installation, never paths from
// the repository being checked. Initialize as an application so Scripting/
// metadata, .deps.json and the Roslyn assemblies resolve beside Scribe.
pub(super) unsafe fn load(fxr: &Path, managed: &Path) -> Result<Methods, String> {
    if !fxr.is_absolute() || !managed.is_absolute() {
        return Err("Absolute .NET host and Scribe installation paths required".into());
    }
    let path = |p: &Path| CString::new(p.as_os_str().as_bytes()).map_err(|e| e.to_string());
    let dll = managed.join("StrataLint.Scribe.dll");
    for file in [
        &dll,
        &dll.with_extension("runtimeconfig.json"),
        &dll.with_extension("deps.json"),
    ] {
        if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err(format!(
                "Missing Scribe installation file {}",
                file.display()
            ));
        }
    }
    let app = path(&dll)?;
    // SAFETY: the constructor trusts the fixed installation. Keep the
    // local library alive until hostfxr_close, with no global lookup.
    let lib = unsafe { Library::open(fxr)? };
    // SAFETY: Fixed hostfxr exports, C strings alive across calls and a
    // single application context. No pointers into the host escape.
    let get = unsafe {
        let init = std::mem::transmute::<Handle, Initialize>(
            lib.symbol(c"hostfxr_initialize_for_dotnet_command_line")?,
        );
        let delegate =
            std::mem::transmute::<Handle, Delegate>(lib.symbol(c"hostfxr_get_runtime_delegate")?);
        let close = std::mem::transmute::<Handle, Close>(lib.symbol(c"hostfxr_close")?);
        let mut context = null_mut();
        let status = init(1, &app.as_ptr(), null_mut(), &mut context);
        checked("initialization", status, context)?;
        let mut function = null_mut();
        let status = delegate(context, GET_FUNCTION_POINTER, &mut function);
        let closed = close(context);
        let function = checked("runtime delegate", status, function)?;
        if closed != 0 {
            return Err(format!("Scribe host close failed ({closed:#010x})"));
        }
        std::mem::transmute::<Handle, GetPointer>(function)
    };
    let runtime = Runtime(get);
    // SAFETY: Versioned signatures match ScopedSyntax in the paired Scribe
    // assembly. These addresses belong to CoreCLR, not to libhostfxr.
    unsafe {
        Ok(Methods {
            count: std::mem::transmute::<Handle, Count>(runtime.method(SYNTAX, c"CountV1")?),
            scan: std::mem::transmute::<Handle, Scan>(runtime.method(SYNTAX, c"ScanV1")?),
            runtime,
        })
    }
}
