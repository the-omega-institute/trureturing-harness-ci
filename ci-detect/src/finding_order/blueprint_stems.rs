use crate::policy::{
    blueprint::{self, StemStep},
    finding,
};
use indexmap::IndexMap;

mod narrative;
pub(crate) use narrative::plan as narrative_plan;

enum Entry<'a> {
    Markdown(&'a [u16]),
    Source(&'a [u16]),
}

fn entry(path: &[u16]) -> Option<Entry<'_>> {
    let root = b"Blueprint/".map(u16::from);
    let markdown = b".md".map(u16::from);
    let source = b".scribe.cs".map(u16::from);
    match blueprint::stem_kind(path, &root, &markdown, &source) {
        1 => Some(Entry::Markdown(&path[..path.len() - markdown.len()])),
        2 => Some(Entry::Source(&path[..path.len() - source.len()])),
        _ => None,
    }
}

type Result<T> = std::result::Result<T, ()>;
type Exchange = extern "C" fn(StemStep, i32, i32) -> i32;

pub(crate) fn current(
    paths: &[&[u16]],
    visit: &mut impl FnMut(StemStep, usize, usize) -> Result<bool>,
) -> Result<()> {
    let mut markdown = IndexMap::new();
    let mut sources = IndexMap::new();
    for (index, path) in paths.iter().enumerate() {
        match entry(path) {
            Some(Entry::Markdown(stem)) => markdown.entry(stem).or_insert(index),
            Some(Entry::Source(stem)) => sources.entry(stem).or_insert(index),
            None => continue,
        };
    }
    // Except and the protection predicate run in discovery order. OrderBy
    // compares stems, not the full paths, separately for each direction.
    for (source, own, other) in [(false, &markdown, &sources), (true, &sources, &markdown)] {
        let mut findings = Vec::new();
        for (&stem, &index) in own {
            let paired = other.contains_key(stem);
            let protected = source && !paired && visit(StemStep::Protected, index, stem.len())?;
            let step = blueprint::current_stem(source, paired, protected);
            if step != StemStep::Skip {
                findings.push((stem, index, step));
            }
        }
        findings.sort_by(|a, b| finding::ordinal(a.0, b.0).cmp(&0));
        for (stem, index, step) in findings {
            visit(step, index, stem.len())?;
        }
    }
    Ok(())
}

pub(crate) fn delta(
    paths: &[&[u16]],
    visit: &mut impl FnMut(StemStep, usize, usize) -> Result<bool>,
) -> Result<()> {
    for (index, path) in paths.iter().enumerate() {
        let Some(Entry::Source(stem)) = entry(path) else {
            continue;
        };
        let mut step = StemStep::Protected;
        while step != StemStep::Skip {
            let hit = visit(step, index, stem.len())?;
            if step == StemStep::MissingProjection {
                break;
            }
            step = blueprint::delta_step(step, hit);
        }
    }
    Ok(())
}

/// # Safety
/// The managed caller pins the pointer table, lengths and UTF-16 names for
/// this synchronous call. The callback receives only indices and lengths.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_blueprint_stems_v1(
    mode: i32,
    names: *const *const u16,
    lengths: *const i32,
    count: i32,
    exchange: Option<Exchange>,
) -> i32 {
    let Some(exchange) = exchange else {
        return -1;
    };
    std::panic::catch_unwind(|| -> Result<i32> {
        // SAFETY: all views are restricted to this call and never retained.
        let paths = unsafe { super::paths(names, lengths, count) }?;
        let mut visit = |step, index: usize, length: usize| {
            // Both values are bounded by the validated signed input sizes.
            match exchange(step, index as i32, length as i32) {
                0 => Ok(false),
                1 => Ok(true),
                _ => Err(()),
            }
        };
        match mode {
            0 => return Ok(i32::from(paths.iter().any(|path| entry(path).is_some()))),
            1 => current(&paths, &mut visit)?,
            2 => delta(&paths, &mut visit)?,
            _ => return Err(()),
        }
        Ok(0)
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}

pub(crate) fn describe(
    node: &[u16],
    origin: &[u16],
    required: bool,
    failed: bool,
) -> Option<Vec<u16>> {
    if !blueprint::describe_blocks(required, failed, origin, &b"lean-derived".map(u16::from)) {
        return None;
    }
    let mut message: Vec<u16> = "theorem-class Describe ".encode_utf16().collect();
    message.extend_from_slice(node);
    message.extend(" is projectable and its formula must be Lean-derived".encode_utf16());
    Some(message)
}

type Emit = extern "C" fn(*const u16, i32) -> i32;

/// # Safety
/// The caller pins each UTF-16 field and the two tables for this call.
/// The synchronous callback copies the message and cannot unwind.
#[unsafe(no_mangle)]
unsafe extern "C" fn trureturing_describe_latex_v1(
    names: *const *const u16,
    lengths: *const i32,
    count: i32,
    required: i32,
    failed: i32,
    emit: Option<Emit>,
) -> i32 {
    std::panic::catch_unwind(|| {
        // SAFETY: fields are borrowed only for this invocation.
        let fields = unsafe { super::paths(names, lengths, count) }?;
        match (fields.as_slice(), emit) {
            ([path], None) => Ok(i32::from(matches!(entry(path), Some(Entry::Source(_))))),
            ([node, origin], Some(emit)) if matches!(required | failed, 0 | 1) => {
                let Some(message) = describe(node, origin, required == 1, failed == 1) else {
                    return Ok(0);
                };
                let len = i32::try_from(message.len()).map_err(|_| ())?;
                if emit(message.as_ptr(), len) != 0 {
                    return Err(());
                }
                Ok(1)
            }
            _ => Err(()),
        }
    })
    .ok()
    .and_then(Result::ok)
    .unwrap_or(-1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use StemStep::*;

    fn units(name: &str) -> Vec<u16> {
        name.encode_utf16().collect()
    }

    #[test]
    fn describe_preserves_raw_node_units_and_stops_on_emit_failure() {
        extern "C" fn reject(message: *const u16, len: i32) -> i32 {
            // SAFETY: the producing call lends this buffer until return.
            let data = unsafe { std::slice::from_raw_parts(message, len as usize) };
            if data.windows(3).any(|part| part == [0xd800, 0, 0xdc00]) {
                -1
            } else {
                0
            }
        }
        let node = [0xd800u16, 0, 0xdc00];
        for (origin, required, failed, expected) in [
            ("lean-derived", 1, 0, 0),
            ("lean-derived\0", 1, 0, -1),
            ("Lean-derived", 1, 0, -1),
            ("", 0, 0, 0),
            ("", 1, 1, 0),
            ("", 1, 0, -1),
            ("lean-derived", 2, 0, -1),
        ] {
            let origin = units(origin);
            let fields = [node.as_ptr(), origin.as_ptr()];
            let lengths = [3, origin.len() as i32];
            // SAFETY: the fields and both tables outlive the synchronous call.
            let result = unsafe {
                trureturing_describe_latex_v1(
                    fields.as_ptr(),
                    lengths.as_ptr(),
                    2,
                    required,
                    failed,
                    Some(reject),
                )
            };
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn membership_is_lexical_and_case_sensitive() {
        for path in [
            "Blueprint/.md",
            "Blueprint/.scribe.cs",
            "Blueprint/a/b.md.scribe.cs",
        ] {
            assert!(entry(&units(path)).is_some());
        }
        for path in [
            "Blueprint.md",
            "blueprint/A.md",
            "Blueprint/A.MD",
            "Blueprint/A.scribe.CS",
            "Docs/Blueprint/A.md",
        ] {
            assert!(entry(&units(path)).is_none());
        }
    }

    #[test]
    fn current_queries_only_unpaired_sources_then_orders_each_set_by_stem() {
        let names = [
            "Z.scribe.cs",
            "A!.md",
            "B.scribe.cs",
            "P.md",
            "P.scribe.cs",
            "A.scribe.cs",
            "A!.scribe.cs",
            "A.md",
            "Y!.md",
            "Y.md",
            "X.scribe.cs",
        ]
        .map(|s| units(&format!("Blueprint/{s}")));
        let mut trace = Vec::new();
        current(&names.each_ref().map(Vec::as_slice), &mut |step, i, _| {
            trace.push((step, i));
            Ok(i == 2)
        })
        .unwrap();
        assert_eq!(
            trace,
            [
                (MissingSource, 9),
                (MissingSource, 8),
                (Protected, 0),
                (Protected, 2),
                (Protected, 10),
                (MissingProjection, 10),
                (MissingProjection, 0)
            ]
        );
    }

    #[test]
    fn delta_short_circuits_in_original_query_order() {
        let path = units("Blueprint/nested/𐀀.scribe.cs");
        for mask in 0..128 {
            let answer = |step: StemStep| mask & (1 << step as i32) != 0;
            let mut expected = Vec::new();
            let mut test = |step| {
                expected.push(step);
                answer(step)
            };
            if test(Protected)
                && (test(MarkdownAffected) || test(SourceAffected))
                && !test(Paired)
                && (test(InBaseline) || !test(Changed) || !test(ProtectedGrowth))
            {
                expected.push(MissingProjection);
            }
            let mut actual = Vec::new();
            delta(&[&path], &mut |step, _, n| {
                assert_eq!(n, path.len() - ".scribe.cs".len());
                actual.push(step);
                Ok(answer(step))
            })
            .unwrap();
            assert_eq!(actual, expected, "mask {mask}");
        }
    }

    #[test]
    fn callback_failure_stops_before_the_next_candidate() {
        let a = units("Blueprint/A.scribe.cs");
        let b = units("Blueprint/B.scribe.cs");
        let mut trace = Vec::new();
        let result = delta(&[&a, &b], &mut |step, i, _| {
            trace.push((step, i));
            if step == Paired { Err(()) } else { Ok(true) }
        });
        assert!(result.is_err());
        assert_eq!(trace, [(Protected, 0), (MarkdownAffected, 0), (Paired, 0)]);
    }
}
