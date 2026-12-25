//! Descriptors borrow authenticated rows. Only a material callback can
//! request statement bytes, by the retained module and declaration ordinals.
use super::{Active, Bytes, Handle, Reply, Text, View, strings};
use crate::source_entry::scoped::{
    AuthenticatedModule, ScribeEmission, ScribeFailure, Verification,
};
use indexmap::IndexMap;
use std::ptr::null;

#[repr(C)]
struct Declaration<'a> {
    name_key: Bytes<'a>,
    name: Bytes<'a>,
    kind: Bytes<'a>,
    type_sha256: Bytes<'a>,
    statement_id: Bytes<'a>,
    axioms: View<'a, Bytes<'a>>,
    include: isize,
}

#[repr(C)]
struct Module<'a> {
    path: Bytes<'a>,
    imports: View<'a, Bytes<'a>>,
    declarations: View<'a, Declaration<'a>>,
    claim: Bytes<'a>,
    result: Bytes<'a>,
    closed: isize,
    templates: Bytes<'a>,
    errors: View<'a, Bytes<'a>>,
}

#[repr(C)]
pub(super) struct Request<'a> {
    selected: View<'a, Bytes<'a>>,
    projection: isize,
    modules: View<'a, Module<'a>>,
    id: Bytes<'a>,
}

pub(super) struct Sink<'a> {
    reply: Reply,
    report: &'a IndexMap<String, AuthenticatedModule>,
    last: Vec<u8>,
    emissions: Vec<ScribeEmission>,
}

// Unlike View, these descriptors receive pointers from managed code. They
// must never survive the call that pins the underlying string.
#[repr(C)]
struct Units {
    data: *const u16,
    length: isize,
}

impl Units {
    unsafe fn copy(&self) -> Result<Option<Vec<u16>>, ()> {
        match self.length {
            -1 if self.data.is_null() => Ok(None),
            0 => Ok(Some(Vec::new())),
            n if n > 0
                && n <= i32::MAX as isize
                && !self.data.is_null()
                && self.data.is_aligned() =>
            {
                // SAFETY: Emit pins the indicated UTF-16 units through this callback.
                Ok(Some(
                    unsafe { std::slice::from_raw_parts(self.data, n as usize) }.to_vec(),
                ))
            }
            _ => Err(()),
        }
    }
}

#[repr(C)]
pub(super) struct Record {
    node_id: Units,
    definition_path: Units,
    kind: Units,
    valid: isize,
    provenance: Units,
    reason: Units,
}

impl Record {
    unsafe fn copy(&self) -> Result<ScribeEmission, ()> {
        // SAFETY: all five strings are simultaneously pinned by the emitter.
        unsafe {
            Ok(ScribeEmission {
                node_id: self.node_id.copy()?.ok_or(())?,
                definition_path: self.definition_path.copy()?.ok_or(())?,
                kind: self.kind.copy()?,
                has_valid_latex: match self.valid {
                    0 => false,
                    1 => true,
                    _ => return Err(()),
                },
                formula_provenance: self.provenance.copy()?,
                projection_failure_reason: self.reason.copy()?,
            })
        }
    }
}

#[repr(C)]
pub(super) struct Material {
    data: *const u8,
    length: isize,
}

type Read = unsafe extern "C" fn(*mut Sink<'_>, i32, i32, *mut Material) -> i32;
type Emit = unsafe extern "C" fn(*mut Sink<'_>, *const Record) -> i32;
pub(super) type Verify = unsafe extern "C" fn(
    Handle,
    *const Request<'_>,
    *mut Sink<'_>,
    Read,
    Emit,
    Text<Sink<'_>>,
) -> i32;

unsafe extern "C" fn material(
    ctx: *mut Sink<'_>,
    module: i32,
    declaration: i32,
    out: *mut Material,
) -> i32 {
    // SAFETY: callbacks are nonoverlapping and the caller supplies one
    // writable descriptor. Scribe copies the bytes before requesting another.
    let (Some(sink), Some(out)) = (unsafe { ctx.as_mut() }, unsafe { out.as_mut() }) else {
        return 2;
    };
    *out = Material {
        data: null(),
        length: 0,
    };
    let Some((_, row)) = sink.report.get_index(module as usize) else {
        sink.reply.invalid = true;
        return 2;
    };
    let code = match row.material(declaration as usize) {
        Ok(text) => {
            sink.last = text.as_bytes().to_vec();
            0
        }
        Err(message) => {
            sink.last = message.into_bytes();
            2
        }
    };
    *out = Material {
        data: sink.last.as_ptr(),
        length: sink.last.len() as isize,
    };
    code
}

unsafe extern "C" fn emission(ctx: *mut Sink<'_>, row: *const Record) -> i32 {
    let Some(sink) = (unsafe { ctx.as_mut() }) else {
        return 2;
    };
    // SAFETY: the descriptor and its strings are pinned until return.
    let result = unsafe { row.as_ref().ok_or(()).and_then(|r| r.copy()) };
    match result {
        Ok(row) => {
            sink.emissions.push(row);
            0
        }
        Err(()) => {
            sink.reply.invalid = true;
            2
        }
    }
}

unsafe extern "C" fn error(ctx: *mut Sink<'_>, message: *const u16, len: i32) -> i32 {
    let Some(sink) = (unsafe { ctx.as_mut() }) else {
        return 2;
    };
    unsafe { super::super::failure(&mut sink.reply, message, len) }
}

pub(super) fn verify(
    active: &Active,
    v: Verification<'_>,
) -> Result<Vec<ScribeEmission>, ScribeFailure> {
    let mut id = [0; 16];
    if v.projection_affected || !v.selected.is_empty() {
        getrandom::fill(&mut id).map_err(|e| ScribeFailure::Infrastructure(e.to_string()))?;
        // Guid(byte[]) reads its first three fields in little-endian order.
        id[7] = (id[7] & 0x0f) | 0x40;
        id[8] = (id[8] & 0x3f) | 0x80;
    }
    let selected = strings(v.selected.into_iter());
    // Build from the leaves up so that references to each backing vector
    // remain valid until the synchronous VerifyV1 call completes.
    let lists: Vec<_> = v
        .report
        .values()
        .map(|module| {
            let row = module.row();
            let imports = strings(row.imports.iter().map(String::as_str));
            let errors = row
                .information_registration_errors
                .as_ref()
                .map(|e| strings(e.iter().map(String::as_str)));
            let axioms: Vec<_> = row
                .declarations
                .iter()
                .map(|d| strings(d.axioms.iter().map(String::as_str)))
                .collect();
            (imports, errors, axioms)
        })
        .collect();
    let declarations: Vec<Vec<_>> = v
        .report
        .values()
        .zip(&lists)
        .map(|(m, (_, _, axioms))| {
            m.row()
                .declarations
                .iter()
                .zip(axioms)
                .map(|(row, a)| Declaration {
                    name_key: View::new(row.name_key.as_bytes()),
                    name: View::new(row.name.as_bytes()),
                    kind: View::new(row.kind.as_bytes()),
                    type_sha256: View::new(row.type_sha256.as_bytes()),
                    statement_id: View::new(row.statement_id.as_bytes()),
                    axioms: View::new(a),
                    include: row.include_in_statement as isize,
                })
                .collect()
        })
        .collect();
    let modules: Vec<_> = v
        .report
        .iter()
        .zip(&lists)
        .zip(&declarations)
        .map(|(((path, m), (imports, errors, _)), rows)| {
            let row = m.row();
            let r = row.refutation.as_ref();
            Module {
                path: View::new(path.as_bytes()),
                imports: View::new(imports),
                declarations: View::new(rows),
                claim: View::optional(r.map(|x| x.claim.as_bytes())),
                result: View::optional(r.map(|x| x.result.as_bytes())),
                closed: r.is_some_and(|x| x.is_closed_negation) as isize,
                templates: View::optional(row.information_templates.as_deref()),
                errors: View::optional(errors.as_deref()),
            }
        })
        .collect();
    let request = Request {
        selected: View::new(&selected),
        projection: v.projection_affected as isize,
        modules: View::new(&modules),
        id: View::new(&id),
    };
    let mut sink = Sink {
        reply: Reply::default(),
        report: v.report,
        last: Vec::new(),
        emissions: Vec::new(),
    };
    // SAFETY: descriptors borrow the original report and all backing
    // collections are in scope. No callback or lazy material escapes VerifyV1.
    let code = unsafe {
        (active.verify)(
            active.owner.handle.get(),
            &request,
            &mut sink,
            material,
            emission,
            error,
        )
    };
    let rejected = crate::policy::dispatch::scribe_rejected(
        code,
        sink.reply.error.is_some(),
        sink.reply.invalid,
    );
    sink.reply.finish(code).map_err(|message| {
        if rejected {
            ScribeFailure::Rejected(message)
        } else {
            ScribeFailure::Infrastructure(message)
        }
    })?;
    Ok(sink.emissions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_and_optional_emission_fields_follow_the_managed_record() {
        let word = size_of::<usize>();
        assert_eq!(size_of::<Module>(), 15 * word);
        assert_eq!(size_of::<Declaration>(), 13 * word);
        assert_eq!(size_of::<Request>(), 7 * word);
        assert_eq!(size_of::<Record>(), 11 * word);
        let absent = || Units {
            data: null(),
            length: -1,
        };
        let empty = || Units {
            data: null(),
            length: 0,
        };
        let mut original = [0xd800, 0, 0xdc00];
        let mut row = Record {
            node_id: Units {
                data: original.as_ptr(),
                length: 3,
            },
            definition_path: empty(),
            kind: absent(),
            valid: 1,
            provenance: empty(),
            reason: absent(),
        };
        let copy = unsafe { row.copy() }.unwrap();
        original.fill(0);
        assert_eq!(copy.node_id, [0xd800, 0, 0xdc00]);
        assert_eq!(copy.formula_provenance, Some(Vec::new()));
        assert!(copy.kind.is_none() && copy.projection_failure_reason.is_none());
        row.valid = -1;
        assert!(unsafe { row.copy() }.is_err());
        row.valid = 0;
        row.node_id = absent();
        assert!(unsafe { row.copy() }.is_err());
        row.node_id = Units {
            data: null(),
            length: 1,
        };
        assert!(unsafe { row.copy() }.is_err());
    }
}
