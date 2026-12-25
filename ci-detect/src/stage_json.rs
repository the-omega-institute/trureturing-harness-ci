use crate::policy::stage_json;
use std::{mem, slice};

const MODE_PLANE: i32 = 0;
const MODE_COMPLETED: i32 = 1;
const HEADER: usize = 6;

fn valid_span<T>(data: *const T, len: usize) -> bool {
    !data.is_null()
        && data.is_aligned()
        && len <= isize::MAX as usize / mem::size_of::<T>()
        && data.addr().checked_add(len * mem::size_of::<T>()).is_some()
}

struct Input<'a> {
    facts: &'a [i32],
    text: &'a [u16],
    fact_pos: usize,
    text_pos: usize,
    mode: i32,
    executed: usize,
    skipped: usize,
    deferred: usize,
    rule_diagnostics: usize,
    plane_diagnostics: usize,
}

impl<'a> Input<'a> {
    fn new(facts: &'a [i32], text: &'a [u16]) -> Option<Self> {
        if facts.len() < HEADER {
            return None;
        }
        let mode = facts[0];
        if mode != MODE_PLANE && mode != MODE_COMPLETED {
            return None;
        }
        let counts = &facts[1..HEADER];
        if counts.iter().any(|&value| value < 0) {
            return None;
        }
        let executed = counts[0] as usize;
        let skipped = counts[1] as usize;
        let deferred = counts[2] as usize;
        let rule_diagnostics = counts[3] as usize;
        let plane_diagnostics = counts[4] as usize;
        if mode == MODE_PLANE
            && (executed != 0 || skipped != 0 || deferred != 0 || rule_diagnostics != 0)
        {
            return None;
        }
        let expected = executed
            .checked_add(skipped)?
            .checked_add(deferred.checked_mul(3)?)?
            .checked_add(rule_diagnostics.checked_mul(6)?)?
            .checked_add(plane_diagnostics.checked_mul(6)?)?
            .checked_add(HEADER)?;
        if expected != facts.len() {
            return None;
        }
        Some(Self {
            facts,
            text,
            fact_pos: HEADER,
            text_pos: 0,
            mode,
            executed,
            skipped,
            deferred,
            rule_diagnostics,
            plane_diagnostics,
        })
    }

    fn next_string(&mut self) -> Option<Option<&'a [u16]>> {
        let length = *self.facts.get(self.fact_pos)?;
        self.fact_pos += 1;
        if length == -1 {
            return Some(None);
        }
        if length < 0 {
            return None;
        }
        let length = length as usize;
        let end = self.text_pos.checked_add(length)?;
        let value = self.text.get(self.text_pos..end)?;
        self.text_pos = end;
        Some(Some(value))
    }

    fn next_enum(&mut self) -> Option<i32> {
        let value = *self.facts.get(self.fact_pos)?;
        self.fact_pos += 1;
        Some(value)
    }

    fn finish(self) -> bool {
        self.fact_pos == self.facts.len() && self.text_pos == self.text.len()
    }
}

struct Sink<'a> {
    output: Option<&'a mut [u8]>,
    position: usize,
}

impl<'a> Sink<'a> {
    fn new(output: Option<&'a mut [u8]>) -> Self {
        Self {
            output,
            position: 0,
        }
    }

    fn bytes(&mut self, value: &[u8]) -> bool {
        let end = match self.position.checked_add(value.len()) {
            Some(end) => end,
            None => return false,
        };
        if let Some(output) = self.output.as_deref_mut() {
            let Some(destination) = output.get_mut(self.position..end) else {
                return false;
            };
            destination.copy_from_slice(value);
        }
        self.position = end;
        true
    }

    fn byte(&mut self, value: u8) -> bool {
        self.bytes(&[value])
    }

    fn string(&mut self, value: Option<&[u16]>) -> bool {
        let Some(value) = value else {
            return self.bytes(b"null");
        };
        if !self.byte(b'"') {
            return false;
        }
        // Decode each field separately. A lone surrogate becomes U+FFFD,
        // while a non-BMP scalar emits two uppercase UTF-16 escapes.
        for scalar in char::decode_utf16(value.iter().copied()) {
            let mut pair = [0; 2];
            for &unit in scalar
                .unwrap_or(char::REPLACEMENT_CHARACTER)
                .encode_utf16(&mut pair)
                .iter()
            {
                let ok = match stage_json::escape_width(unit) {
                    1 => self.byte(unit as u8),
                    2 => match unit {
                        8 => self.bytes(br"\b"),
                        9 => self.bytes(br"\t"),
                        10 => self.bytes(br"\n"),
                        12 => self.bytes(br"\f"),
                        13 => self.bytes(br"\r"),
                        92 => self.bytes(br"\\"),
                        _ => return false,
                    },
                    6 => self.unicode_escape(unit),
                    _ => return false,
                };
                if !ok {
                    return false;
                }
            }
        }
        self.byte(b'"')
    }

    fn unicode_escape(&mut self, unit: u16) -> bool {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        self.bytes(&[
            b'\\',
            b'u',
            HEX[(unit >> 12) as usize],
            HEX[((unit >> 8) & 0xf) as usize],
            HEX[((unit >> 4) & 0xf) as usize],
            HEX[(unit & 0xf) as usize],
        ])
    }

    fn rule_id(&mut self, value: Option<&[u16]>) -> bool {
        if value.is_none() {
            return self.bytes(b"null");
        }
        self.bytes(b"{\"Value\":") && self.string(value) && self.byte(b'}')
    }

    fn deferred(&mut self, input: &mut Input<'_>) -> bool {
        if !self.byte(b'[') {
            return false;
        }
        for index in 0..input.deferred {
            if index != 0 && !self.byte(b',') {
                return false;
            }
            let Some(rule) = input.next_string() else {
                return false;
            };
            let Some(case) = input.next_string() else {
                return false;
            };
            let Some(title) = input.next_string() else {
                return false;
            };
            if !(self.bytes(b"{\"RuleId\":")
                && self.rule_id(rule)
                && self.bytes(b",\"CaseId\":")
                && self.rule_id(case)
                && self.bytes(b",\"Title\":")
                && self.string(title)
                && self.byte(b'}'))
            {
                return false;
            }
        }
        self.byte(b']')
    }

    fn diagnostic(&mut self, input: &mut Input<'_>) -> bool {
        let Some(rule) = input.next_string() else {
            return false;
        };
        let Some(title) = input.next_string() else {
            return false;
        };
        let Some(severity) = input.next_enum() else {
            return false;
        };
        let Some(effect) = input.next_enum() else {
            return false;
        };
        let Some(path) = input.next_string() else {
            return false;
        };
        let Some(message) = input.next_string() else {
            return false;
        };
        self.bytes(b"{\"RuleId\":")
            && self.rule_id(rule)
            && self.bytes(b",\"Title\":")
            && self.string(title)
            && self.bytes(b",\"DisplaySeverity\":")
            && self.bytes(severity.to_string().as_bytes())
            && self.bytes(b",\"AdmissionEffect\":")
            && self.bytes(effect.to_string().as_bytes())
            && self.bytes(b",\"Path\":")
            && self.string(path)
            && self.bytes(b",\"Message\":")
            && self.string(message)
            && self.byte(b'}')
    }

    fn diagnostics(&mut self, input: &mut Input<'_>) -> bool {
        if !self.byte(b'[') {
            return false;
        }
        let total = input.rule_diagnostics + input.plane_diagnostics;
        for index in 0..total {
            if index != 0 && !self.byte(b',') {
                return false;
            }
            if !self.diagnostic(input) {
                return false;
            }
        }
        self.byte(b']')
    }

    fn completed(&mut self, input: &mut Input<'_>) -> bool {
        if !(self.bytes(b"{\"executed\":[") && write_ids(self, input, input.executed)) {
            return false;
        }
        if !(self.bytes(b"],\"skipped\":[") && write_ids(self, input, input.skipped)) {
            return false;
        }
        self.bytes(b"],\"deferred\":")
            && self.deferred(input)
            && self.bytes(b",\"diagnostics\":")
            && self.diagnostics(input)
            && self.bytes(b"}\n")
    }

    fn plane(&mut self, input: &mut Input<'_>) -> bool {
        if input.plane_diagnostics == 0 {
            return true;
        }
        self.bytes(b"{\"diagnostics\":") && self.diagnostics(input) && self.bytes(b"}\n")
    }
}

fn write_ids(sink: &mut Sink<'_>, input: &mut Input<'_>, count: usize) -> bool {
    for index in 0..count {
        if index != 0 && !sink.byte(b',') {
            return false;
        }
        let Some(value) = input.next_string() else {
            return false;
        };
        if !sink.string(value) {
            return false;
        }
    }
    true
}

pub(crate) fn render(facts: &[i32], text: &[u16], output: Option<&mut [u8]>) -> Option<usize> {
    let mut input = Input::new(facts, text)?;
    if !stage_json::output_enabled(input.mode, input.plane_diagnostics as i32) {
        return input.finish().then_some(0);
    }
    let mut sink = Sink::new(output);
    let success = if input.mode == MODE_PLANE {
        sink.plane(&mut input)
    } else {
        sink.completed(&mut input)
    };
    if success && input.finish() {
        Some(sink.position)
    } else {
        None
    }
}

/// # Safety
/// `facts` and `text` point to the stated readable arrays for the duration of
/// the call. A nonzero `capacity` supplies that many writable output bytes.
/// The output does not overlap either input.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn trureturing_stage_json_v1(
    facts: *const i32,
    facts_len: i32,
    text: *const u16,
    text_len: i32,
    output: *mut u8,
    capacity: i32,
) -> i32 {
    if facts_len < 0 || text_len < 0 || capacity < 0 {
        return -1;
    }
    let facts_len = facts_len as usize;
    let text_len = text_len as usize;
    let capacity = capacity as usize;
    if !valid_span(facts, facts_len)
        || (text_len != 0 && !valid_span(text, text_len))
        || (capacity != 0 && !valid_span(output, capacity))
    {
        return -1;
    }
    let facts = unsafe { slice::from_raw_parts(facts, facts_len) };
    let text = if text_len == 0 {
        &[][..]
    } else {
        unsafe { slice::from_raw_parts(text, text_len) }
    };
    let Some(required) = render(facts, text, None) else {
        return -1;
    };
    let Ok(required_i32) = i32::try_from(required) else {
        return -1;
    };
    if capacity < required {
        return required_i32;
    }
    if required == 0 {
        return 0;
    }
    let output = unsafe { slice::from_raw_parts_mut(output, required) };
    if render(facts, text, Some(output)) != Some(required) {
        return -1;
    }
    required_i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(facts: &[i32], text: &[u16], output: &mut [u8]) -> i32 {
        unsafe {
            trureturing_stage_json_v1(
                facts.as_ptr(),
                facts.len() as i32,
                text.as_ptr(),
                text.len() as i32,
                output.as_mut_ptr(),
                output.len() as i32,
            )
        }
    }

    fn text(values: &[&[u16]]) -> Vec<u16> {
        values
            .iter()
            .flat_map(|value| value.iter().copied())
            .collect()
    }

    fn units(value: &str) -> Vec<u16> {
        value.encode_utf16().collect()
    }

    #[test]
    fn completed_output_preserves_field_order_and_nested_values() {
        let values = [
            units("SL-003"),
            units("SL-015"),
            units("SL-003"),
            units("D5-T0001"),
            units("later"),
            units("SL-003"),
            units("fixture"),
            units("path"),
            units("message"),
        ];
        let joined = text(&values.iter().map(Vec::as_slice).collect::<Vec<_>>());
        let facts = [1, 1, 1, 1, 1, 0, 6, 6, 6, 8, 5, 6, 7, 2, 1, 4, 7];
        let mut output = vec![0; 512];
        let used = call(&facts, &joined, &mut output);
        let expected = br#"{"executed":["SL-003"],"skipped":["SL-015"],"deferred":[{"RuleId":{"Value":"SL-003"},"CaseId":{"Value":"D5-T0001"},"Title":"later"}],"diagnostics":[{"RuleId":{"Value":"SL-003"},"Title":"fixture","DisplaySeverity":2,"AdmissionEffect":1,"Path":"path","Message":"message"}]}
"#;
        assert_eq!(used as usize, expected.len());
        assert_eq!(&output[..expected.len()], expected);
    }

    #[test]
    fn plane_empty_is_zero_and_plane_values_are_not_mixed_with_completed_fields() {
        let mut output = [99_u8; 64];
        assert_eq!(call(&[0, 0, 0, 0, 0, 0], &[], &mut output), 0);
        assert!(output.iter().all(|&byte| byte == 99));
        let value = units("SL-029");
        let facts = [0, 0, 0, 0, 0, 1, value.len() as i32, -1, 0, 0, -1, -1];
        let mut output = [0; 256];
        let used = call(&facts, &value, &mut output);
        assert_eq!(&output[..used as usize], br#"{"diagnostics":[{"RuleId":{"Value":"SL-029"},"Title":null,"DisplaySeverity":0,"AdmissionEffect":0,"Path":null,"Message":null}]}
"#);
    }

    #[test]
    fn strings_use_ascii_json_escapes_and_preserve_utf16_units() {
        let value = [
            0, 1, 8, 9, 10, 11, 12, 13, 34, 38, 39, 43, 60, 62, 96, 127, 0xd800, 0xd83d, 0xde00,
        ];
        let facts = [
            0,
            0,
            0,
            0,
            0,
            1,
            -1,
            value.len() as i32,
            i32::MIN,
            i32::MAX,
            -1,
            -1,
        ];
        let mut output = [0; 512];
        let used = call(&facts, &value, &mut output);
        let actual = std::str::from_utf8(&output[..used as usize]).unwrap();
        assert!(actual.contains(r#"\u0000\u0001\b\t\n\u000B\f\r\u0022\u0026\u0027\u002B\u003C\u003E\u0060\u007F\uFFFD\uD83D\uDE00"#));
        assert!(actual.is_ascii());
        assert!(actual.contains(r#""DisplaySeverity":-2147483648,"AdmissionEffect":2147483647"#));
    }

    #[test]
    fn query_and_short_capacity_do_not_write() {
        let value = units("x");
        let facts = [0, 0, 0, 0, 0, 1, 1, -1, 0, 0, -1, -1];
        let query = unsafe {
            trureturing_stage_json_v1(
                facts.as_ptr(),
                facts.len() as i32,
                value.as_ptr(),
                value.len() as i32,
                std::ptr::null_mut(),
                0,
            )
        };
        assert!(query > 0);
        let mut output = vec![77_u8; query as usize - 1];
        assert_eq!(call(&facts, &value, &mut output), query);
        assert!(output.iter().all(|&byte| byte == 77));
    }

    #[test]
    fn malformed_facts_pointers_and_lengths_are_rejected() {
        let mut output = [55_u8; 64];
        assert_eq!(call(&[2, 0, 0, 0, 0, 0], &[], &mut output), -1);
        assert_eq!(call(&[0, 1, 0, 0, 0, 0], &[], &mut output), -1);
        assert_eq!(
            call(&[1, 0, 0, 0, 1, 0, 1, 3, 0, 1, 0], &[1], &mut output),
            -1
        );
        assert_eq!(
            call(&[1, 0, 0, 0, 1, 0, 1, 0, 0, 3, 0, -2], &[1], &mut output),
            -1
        );
        assert!(output.iter().all(|&byte| byte == 55));
        assert_eq!(
            unsafe {
                trureturing_stage_json_v1(
                    std::ptr::null(),
                    6,
                    std::ptr::null(),
                    0,
                    output.as_mut_ptr(),
                    64,
                )
            },
            -1
        );
    }
}
