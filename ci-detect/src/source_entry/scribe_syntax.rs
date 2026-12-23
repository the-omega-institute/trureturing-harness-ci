//! Synchronous Roslyn facts for the scoped rule pass. The installed runtime
//! is initialized only when a rule requests its first source.
mod host;
mod session;

use super::Result;
use crate::policy::dispatch::syntax_complete;
use std::{cell::OnceCell, path::Path};

type Emit = unsafe extern "C" fn(*mut Reply, *const u16, i32) -> i32;
type Count = unsafe extern "C" fn(*const u16, i32, *mut i32, i32, *mut Reply, Emit) -> i32;
type Scan = unsafe extern "C" fn(*const u16, i32, *mut Reply, Emit, Emit) -> i32;

struct Methods {
    runtime: host::Runtime,
    count: Count,
    scan: Scan,
}

#[derive(Default)]
struct Reply {
    rows: Vec<Vec<u16>>,
    error: Option<String>,
    invalid: bool,
}

impl Reply {
    fn finish(self, code: i32) -> Result<Vec<Vec<u16>>> {
        if syntax_complete(code, self.error.is_some(), self.invalid) {
            Ok(self.rows)
        } else {
            Err(self
                .error
                .unwrap_or_else(|| format!("Scribe syntax callback failed ({code})")))
        }
    }
}

// The managed side must call only synchronously on the calling thread. Copy
// each borrowed message before returning, including isolated UTF-16 units.
unsafe fn receive(ctx: *mut Reply, text: *const u16, len: i32, error: bool) -> i32 {
    // SAFETY: the caller borrows this live Reply exclusively for one callback.
    let Some(reply) = (unsafe { ctx.as_mut() }) else {
        return 2;
    };
    if reply.invalid
        || reply.error.is_some()
        || len < 0
        || (len > 0 && (text.is_null() || !text.is_aligned()))
    {
        reply.invalid = true;
        return 2;
    }
    let units = if len == 0 {
        &[]
    } else {
        // SAFETY: Scribe supplies len readable units until the callback
        // returns. All supported targets are 64 bit and len is a positive i32.
        unsafe { std::slice::from_raw_parts(text, len as usize) }
    };
    if error {
        reply.error = Some(String::from_utf16_lossy(units));
    } else {
        reply.rows.push(units.to_vec());
    }
    0
}

unsafe extern "C" fn emit(ctx: *mut Reply, text: *const u16, len: i32) -> i32 {
    unsafe { receive(ctx, text, len, false) }
}

unsafe extern "C" fn failure(ctx: *mut Reply, text: *const u16, len: i32) -> i32 {
    unsafe { receive(ctx, text, len, true) }
}

enum Host<'a> {
    Explicit(&'a Path),
    Installed { repository: &'a Path },
}

/// One instance per admission command. The CLR owns the loaded assembly
/// until process exit. A failed bind must not try another installation.
pub struct ScribeSyntax<'a> {
    host: Host<'a>,
    managed: &'a Path,
    methods: OnceCell<Result<Methods>>,
}

impl<'a> ScribeSyntax<'a> {
    /// # Safety
    /// Both locations must remain trusted throughout the call. Supply the
    /// installed .NET hostfxr library and matching Scribe application with
    /// the CountV1 and ScanV1 ABI, including the synchronous borrow contract.
    /// The command must own CLR initialization for this process.
    pub unsafe fn new(hostfxr: &'a Path, managed: &'a Path) -> Self {
        Self {
            host: Host::Explicit(hostfxr),
            managed,
            methods: OnceCell::new(),
        }
    }

    // The installed command trusts its adjacent package and the caller's
    // system PATH. Do not probe either before the first managed operation.
    unsafe fn installed(repository: &'a Path, managed: &'a Path) -> Self {
        Self {
            host: Host::Installed { repository },
            managed,
            methods: OnceCell::new(),
        }
    }

    fn bind(&self) -> Result<&Methods> {
        self.methods
            .get_or_init(|| {
                // SAFETY: the constructor guarantees trusted installations.
                // Never retry a failed lookup in a different application.
                match self.host {
                    Host::Explicit(fxr) => unsafe { host::load(fxr, self.managed) },
                    Host::Installed { repository } => unsafe {
                        host::load_installed(repository, self.managed)
                    },
                }
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    pub fn count(&self, source: &str) -> Result<[i32; 8]> {
        let source: Vec<_> = source.encode_utf16().collect();
        let len = i32::try_from(source.len()).map_err(|e| e.to_string())?;
        let mut reply = Reply::default();
        let mut counts = [0; 8];
        // SAFETY: both buffers and the error sink live through this synchronous call.
        let code = unsafe {
            (self.bind()?.count)(
                source.as_ptr(),
                len,
                counts.as_mut_ptr(),
                8,
                &mut reply,
                failure,
            )
        };
        reply.finish(code)?;
        Ok(counts)
    }

    pub fn scan(&self, source: &str) -> Result<Vec<Vec<u16>>> {
        let source: Vec<_> = source.encode_utf16().collect();
        let len = i32::try_from(source.len()).map_err(|e| e.to_string())?;
        let mut reply = Reply::default();
        // SAFETY: no callback retains the text or sink after ScanV1 returns.
        let code = unsafe { (self.bind()?.scan)(source.as_ptr(), len, &mut reply, emit, failure) };
        reply.finish(code)
    }
}

#[cfg(test)]
mod tests;
