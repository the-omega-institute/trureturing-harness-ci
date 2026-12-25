//! One installed command owns one Scribe snapshot. An opaque managed handle
//! crosses stages. No borrowed pointer to the repository or report does.
mod report;

use super::{Reply, Result, ScribeSyntax};
use crate::source_entry::{
    Output,
    scoped::{Inputs, Options, ScopedScribe, ScribeEmission, ScribeFailure, Verification},
};
use indexmap::{IndexMap, IndexSet};
use std::{
    cell::{Cell, OnceCell},
    ffi::c_void,
    marker::PhantomData,
    path::Path,
    ptr::null_mut,
};

type Handle = *mut c_void;
type Text<C> = unsafe extern "C" fn(*mut C, *const u16, i32) -> i32;
type Definition = unsafe extern "C" fn(*mut Selection, *const u16, i32, *const u16, i32) -> i32;
type Select = unsafe extern "C" fn(
    *const Request<'_>,
    *mut Selection,
    Definition,
    Text<Selection>,
    *mut Handle,
) -> i32;
type Local = unsafe extern "C" fn(Handle, *mut Reply, Text<Reply>, *mut i32) -> i32;
type Fixtures = unsafe extern "C" fn(Handle, *mut Reply, Text<Reply>, Text<Reply>) -> i32;
type Release = unsafe extern "C" fn(Handle) -> i32;

// ScopedSession.Slice. An absent value has length -1, not an empty body.
// Both layouts are two pointer-sized words on all supported targets.
#[repr(C)]
struct View<'a, T> {
    data: *const T,
    length: isize,
    borrow: PhantomData<&'a T>,
}

impl<'a, T> View<'a, T> {
    fn new(slice: &'a [T]) -> Self {
        Self {
            data: slice.as_ptr(),
            length: slice.len() as isize,
            borrow: PhantomData,
        }
    }
    fn optional(slice: Option<&'a [T]>) -> Self {
        match slice {
            Some(s) => Self::new(s),
            None => Self {
                data: std::ptr::null(),
                length: -1,
                borrow: PhantomData,
            },
        }
    }
}

type Bytes<'a> = View<'a, u8>;
fn strings<'a>(items: impl Iterator<Item = &'a str>) -> Vec<Bytes<'a>> {
    items.map(|s| View::new(s.as_bytes())).collect()
}

#[repr(C)]
struct Pair<'a> {
    path: Bytes<'a>,
    value: Bytes<'a>,
}

#[repr(C)]
struct Request<'a> {
    root: Bytes<'a>,
    files: View<'a, Pair<'a>>,
    index: View<'a, Pair<'a>>,
    changes: View<'a, Bytes<'a>>,
    candidates: View<'a, Bytes<'a>>,
}

#[derive(Default)]
struct Selection {
    reply: Reply,
    definitions: IndexMap<String, Vec<String>>,
}

// SAFETY: the managed callback lends its pinned string for this call.
// Paths and roots are Unicode text. Emission fields instead retain raw units.
unsafe fn path(data: *const u16, len: i32) -> Option<String> {
    if len == 0 {
        return Some(String::new());
    }
    if len < 0 || data.is_null() || !data.is_aligned() {
        return None;
    }
    String::from_utf16(unsafe { std::slice::from_raw_parts(data, len as usize) }).ok()
}

unsafe extern "C" fn definition(
    ctx: *mut Selection,
    name: *const u16,
    n: i32,
    root: *const u16,
    len: i32,
) -> i32 {
    // SAFETY: SelectV1 borrows the context exclusively for each callback.
    let Some(out) = (unsafe { ctx.as_mut() }) else {
        return 2;
    };
    let mut append = || {
        let name = unsafe { path(name, n) }?;
        if root.is_null() && len == -1 {
            if out.definitions.contains_key(&name) {
                return None;
            }
            out.definitions.insert(name, Vec::new());
        } else {
            let (current, roots) = out.definitions.last_mut()?;
            if current != &name {
                return None;
            }
            roots.push(unsafe { path(root, len) }?);
        }
        Some(())
    };
    if append().is_none() {
        out.reply.invalid = true;
        return 2;
    }
    0
}

unsafe extern "C" fn select_error(ctx: *mut Selection, text: *const u16, len: i32) -> i32 {
    let Some(out) = (unsafe { ctx.as_mut() }) else {
        return 2;
    };
    unsafe { super::failure(&mut out.reply, text, len) }
}

struct Active {
    owner: Owner,
    local: Local,
    fixtures: Fixtures,
    verify: report::Verify,
}

struct Owner {
    handle: Cell<Handle>,
    release: Release,
}

impl Owner {
    fn close(&self) -> i32 {
        let handle = self.handle.replace(null_mut());
        if handle.is_null() {
            return 0;
        }
        // SAFETY: only SelectV1 can transfer a handle, exactly once. The
        // non-clonable owner outlives all calls, including error paths.
        unsafe { (self.release)(handle) }
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.close();
    }
}

struct Session<'a> {
    root: &'a Path,
    syntax: ScribeSyntax<'a>,
    selected: OnceCell<Active>,
}

impl Session<'_> {
    fn active(&self) -> Result<&Active> {
        self.selected
            .get()
            .filter(|a| !a.owner.handle.get().is_null())
            .ok_or_else(|| "Missing Scribe selection".into())
    }
}

impl ScopedScribe for Session<'_> {
    fn select(
        &self,
        inputs: &Inputs,
        paths: &IndexSet<String>,
    ) -> Result<IndexMap<String, Vec<String>>> {
        if self.selected.get().is_some() {
            return Err("Repeated Scribe selection".into());
        }
        let root = self.root.to_str().ok_or("Invalid Scribe repository path")?;
        let files: Vec<_> = inputs
            .snapshot()
            .map(|(p, body)| Pair {
                path: View::new(p.as_bytes()),
                value: View::optional(body),
            })
            .collect();
        let index: Vec<_> = inputs
            .index_modes()
            .map(|(p, mode)| Pair {
                path: View::new(p.as_bytes()),
                value: View::optional(mode.map(str::as_bytes)),
            })
            .collect();
        let changes = strings(inputs.paths.iter().map(String::as_str));
        let candidates = strings(paths.iter().map(String::as_str));
        let request = Request {
            root: View::new(root.as_bytes()),
            files: View::new(&files),
            index: View::new(&index),
            changes: View::new(&changes),
            candidates: View::new(&candidates),
        };
        let rt = &self.syntax.bind()?.runtime;
        // Resolve the complete ABI before allocating any managed state.
        // SAFETY: installed methods have the versioned ScopedSession signatures.
        let (select, local, fixtures, verify, release) = unsafe {
            (
                std::mem::transmute::<Handle, Select>(rt.session(c"SelectV1")?),
                std::mem::transmute::<Handle, Local>(rt.session(c"LocalV1")?),
                std::mem::transmute::<Handle, Fixtures>(rt.session(c"FixturesV1")?),
                std::mem::transmute::<Handle, report::Verify>(rt.session(c"VerifyV1")?),
                std::mem::transmute::<Handle, Release>(rt.session(c"ReleaseV1")?),
            )
        };
        let mut out = Selection::default();
        let mut handle = null_mut();
        // SAFETY: all request buffers outlive SelectV1. Only the GC handle
        // and copies of the definition strings can escape.
        let code = unsafe { select(&request, &mut out, definition, select_error, &mut handle) };
        let active = (!handle.is_null()).then(|| Active {
            owner: Owner {
                handle: Cell::new(handle),
                release,
            },
            local,
            fixtures,
            verify,
        });
        out.reply.finish(code)?;
        let active = active.ok_or("Missing Scribe session handle")?;
        self.selected
            .set(active)
            .map_err(|_| "Repeated Scribe selection")?;
        Ok(out.definitions)
    }

    fn projection_affected(&self) -> Result<bool> {
        let active = self.active()?;
        let mut reply = Reply::default();
        let mut value = -1;
        // SAFETY: the selection and result pointers remain live through LocalV1.
        let code = unsafe {
            (active.local)(
                active.owner.handle.get(),
                &mut reply,
                super::failure,
                &mut value,
            )
        };
        reply.finish(code)?;
        match value {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("Invalid Scribe projection flag".into()),
        }
    }

    fn fixture_roots(&self) -> Result<Vec<String>> {
        let active = self.active()?;
        let mut reply = Reply::default();
        // SAFETY: text is copied before returning to FixturesV1.
        let code = unsafe {
            (active.fixtures)(
                active.owner.handle.get(),
                &mut reply,
                super::emit,
                super::failure,
            )
        };
        reply
            .finish(code)?
            .into_iter()
            .map(|s| String::from_utf16(&s).map_err(|e| e.to_string()))
            .collect()
    }

    fn verify(
        &self,
        request: Verification<'_>,
    ) -> std::result::Result<Vec<ScribeEmission>, ScribeFailure> {
        let active = self.active().map_err(ScribeFailure::Infrastructure)?;
        report::verify(active, request)
    }

    fn count(&self, source: &str) -> Result<[i32; 8]> {
        self.syntax.count(source)
    }
    fn scan(&self, source: &str) -> Result<Vec<Vec<u16>>> {
        self.syntax.scan(source)
    }
}

impl Options<'_> {
    /// Invoke the scoped rule pass with one lazily loaded Scribe application.
    ///
    /// # Safety
    /// This command owns CLR initialization. PATH must identify a trusted
    /// .NET installation outside the checked repository. The verified
    /// application directory must contain the matching nethost library and
    /// Scribe assembly with the syntax and session V1 ABIs. All callbacks
    /// must be synchronous, on the caller thread, with no escaping pointers.
    pub unsafe fn check_installed(
        &self,
        root: &Path,
        managed: &Path,
        workspace: Option<&Path>,
    ) -> Output {
        let session = Session {
            root,
            syntax: unsafe { ScribeSyntax::installed(root, managed) },
            selected: OnceCell::new(),
        };
        self.check_releasing(root, managed, workspace, &session, || {
            session.selected.get().map_or(0, |a| a.owner.close())
        })
    }
}

#[cfg(test)]
mod tests;
