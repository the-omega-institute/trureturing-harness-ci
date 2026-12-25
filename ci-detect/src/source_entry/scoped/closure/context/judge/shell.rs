//! Static lexical scan. Nested substitutions contribute commands before
//! the surrounding command and leave a literal placeholder in its word.
use super::{Result, SUFFIX, arguments};
use std::mem;

const MAXIMUM_DEPTH: usize = 16;
const PLACEHOLDER: &str = "$(...)";

pub(super) fn scan(text: &str, first: usize, messages: &mut Vec<Vec<u16>>) -> Result<()> {
    let normalized = text
        .replace("\r\n", "\n")
        .replace(['\r', '\u{85}', '\u{c}', '\u{2028}', '\u{2029}'], "\n");
    let mut lexer = Lexer::default();
    lexer.lex(&normalized.chars().collect::<Vec<_>>(), 0, 0, first, false);
    if lexer.truncated {
        let message = format!(
            "line {first}: shell nesting deeper than {MAXIMUM_DEPTH} levels is fail-closed{SUFFIX}"
        );
        messages.push(message.encode_utf16().collect());
    }
    for (line, words) in lexer.commands {
        if let Some((verb, reason)) = arguments::judge(&words)? {
            let mut msg: Vec<_> = format!("line {line}: git {verb} ").encode_utf16().collect();
            msg.extend(reason);
            msg.extend(
                format!("; only HEAD may be materialized on the judge surface{SUFFIX}")
                    .encode_utf16(),
            );
            messages.push(msg);
        }
    }
    Ok(())
}

#[derive(Default)]
struct Lexer {
    commands: Vec<(usize, Vec<String>)>,
    truncated: bool,
}

#[derive(Default)]
struct Command {
    start: Option<usize>,
    words: Vec<String>,
    word: String,
    in_word: bool,
    pending: bool,
    operator: Option<usize>,
    quoted: bool,
}

impl Command {
    fn end_word(&mut self) {
        if !self.in_word {
            return;
        }
        self.in_word = false;
        self.quoted = false;
        let word = mem::take(&mut self.word);
        let op = self.operator.take();
        if self.pending {
            self.pending = false;
        } else if let Some(width) = op {
            self.pending = word.len() <= width;
        } else {
            self.words.push(word);
        }
    }
    fn end(&mut self, lexer: &mut Lexer) {
        self.end_word();
        self.pending = false;
        if !self.words.is_empty() {
            lexer
                .commands
                .push((self.start.unwrap_or(1), mem::take(&mut self.words)));
        }
        self.start = None;
    }
    fn redirect(&mut self, c: char) {
        self.word.push(c);
        self.in_word = true;
        self.operator = Some(self.word.len());
    }
    fn descriptor(&self) -> bool {
        if self.word.bytes().all(|b| b.is_ascii_digit()) {
            return true;
        }
        let Some(name) = self
            .word
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
        else {
            return false;
        };
        !name.is_empty()
            && name
                .bytes()
                .enumerate()
                .all(|(i, b)| b == b'_' || b.is_ascii_alphabetic() || i != 0 && b.is_ascii_digit())
    }
}

fn boundary(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | ';' | '&' | '|' | '(' | ')')
}
fn lines(s: &[char]) -> usize {
    s.iter().filter(|&&c| c == '\n').count()
}

impl Lexer {
    fn substitution(
        &mut self,
        text: &[char],
        i: usize,
        depth: usize,
        first: usize,
        word: &mut String,
    ) -> usize {
        let close = if text[i] == '`' {
            let mut end = i + 1;
            while end < text.len() && text[end] != '`' {
                end += if text[end] == '\\' { 2 } else { 1 };
            }
            end = end.min(text.len());
            let inner = text[i + 1..end]
                .iter()
                .collect::<String>()
                .replace("\\`", "`");
            self.lex(
                &inner.chars().collect::<Vec<_>>(),
                0,
                depth + 1,
                first + lines(&text[..i]),
                false,
            );
            end
        } else {
            self.lex(text, i + 2, depth + 1, first, true)
        };
        word.push_str(PLACEHOLDER);
        close + 1
    }

    fn lex(
        &mut self,
        text: &[char],
        mut i: usize,
        depth: usize,
        first: usize,
        stop: bool,
    ) -> usize {
        let end = text.len();
        if depth > MAXIMUM_DEPTH {
            self.truncated = true;
            return end;
        }
        let mut c = Command::default();
        let mut parentheses = 0;
        while i < end {
            let ch = text[i];
            let next = text.get(i + 1).copied();
            if c.start.is_none() && !boundary(ch) && !(ch == '\\' && next == Some('\n')) {
                c.start = Some(first + lines(&text[..i]));
            }
            let op = c.operator == Some(c.word.len());
            match ch {
                '\'' => {
                    i += 1;
                    c.in_word = true;
                    c.quoted = true;
                    while i < end && text[i] != '\'' {
                        c.word.push(text[i]);
                        i += 1;
                    }
                }
                '"' => {
                    i += 1;
                    c.in_word = true;
                    c.quoted = true;
                    while i < end && text[i] != '"' {
                        if text[i] == '\\' && i + 1 < end {
                            let esc = text[i + 1];
                            if !matches!(esc, '$' | '`' | '"' | '\\' | '\n') {
                                c.word.push('\\');
                            }
                            if esc != '\n' {
                                c.word.push(esc);
                            }
                            i += 2;
                        } else if text[i] == '`' || text[i] == '$' && text.get(i + 1) == Some(&'(')
                        {
                            i = self.substitution(text, i, depth, first, &mut c.word);
                        } else {
                            c.word.push(text[i]);
                            i += 1;
                        }
                    }
                }
                '\\' => {
                    if let Some(v) = next
                        && v != '\n'
                    {
                        c.word.push(v);
                        c.in_word = true;
                        c.quoted = true;
                    }
                    i += 1;
                }
                '$' if next == Some('\'') => {
                    i += 2;
                    c.in_word = true;
                    c.quoted = true;
                    while i < end && text[i] != '\'' {
                        if text[i] == '\\' && i + 1 < end {
                            if escape(text, &mut i, &mut c.word) {
                                while i < end && text[i] != '\'' {
                                    i += if text[i] == '\\' { 2 } else { 1 };
                                }
                            }
                        } else {
                            c.word.push(text[i]);
                            i += 1;
                        }
                    }
                }
                '`' | '$' | '>' | '<' if ch == '`' || next == Some('(') => {
                    if matches!(ch, '>' | '<') {
                        c.end_word();
                    }
                    c.in_word = true;
                    i = self.substitution(text, i, depth, first, &mut c.word);
                    continue;
                }
                '#' if !c.in_word => {
                    c.end(self);
                    while i < end && text[i] != '\n' {
                        i += 1;
                    }
                    continue;
                }
                '&' if op && c.word.ends_with(['>', '<'])
                    || !c.in_word && matches!(next, Some('>' | '<')) =>
                {
                    c.redirect(ch)
                }
                '|' if op && c.word.ends_with('>') => c.redirect(ch),
                '>' | '<' => {
                    if c.in_word && !op && (c.quoted || !c.descriptor()) {
                        c.end_word();
                    }
                    c.redirect(ch);
                }
                '(' | ')' => {
                    c.end(self);
                    if ch == '(' {
                        parentheses += 1;
                    } else if parentheses > 0 {
                        parentheses -= 1;
                    } else if stop {
                        return i;
                    }
                }
                '{' | '}' if !c.in_word && next.is_none_or(boundary) => c.end(self),
                '|' | ';' | '&' | '\n' | '\r' => c.end(self),
                ' ' | '\t' => c.end_word(),
                _ => {
                    c.word.push(ch);
                    c.in_word = true;
                }
            }
            i += 1;
        }
        c.end(self);
        end
    }
}

fn escape(text: &[char], i: &mut usize, word: &mut String) -> bool {
    let esc = text[*i + 1];
    *i += 2;
    if esc == 'c' {
        let Some(&operand) = text.get(*i).filter(|&&ch| ch != '\'') else {
            word.push_str("\\c");
            return false;
        };
        *i += 1;
        if operand == '\\' && *i < text.len() {
            *i += 1;
        }
        let mut buf = [0; 4];
        let bytes = operand.encode_utf8(&mut buf).as_bytes();
        let value = bytes[0] & 31;
        if value == 0 {
            return true;
        }
        word.push(value.into());
        word.extend(bytes[1..].iter().copied().map(char::from));
        return false;
    }
    if esc == 'x' || matches!(esc, '0'..='7') {
        let hex = esc == 'x';
        let mut count = 0;
        let mut value = if hex { 0 } else { esc as u32 - '0' as u32 };
        while count < 2
            && let Some(n) = text
                .get(*i)
                .and_then(|c| c.to_digit(if hex { 16 } else { 8 }))
        {
            value = value * (if hex { 16 } else { 8 }) + n;
            count += 1;
            *i += 1;
        }
        if count != 0 || !hex {
            if value as u8 == 0 {
                return true;
            }
            word.push(char::from(value as u8));
            return false;
        }
    }
    word.push(match esc {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        'a' => '\x07',
        'b' => '\x08',
        'e' | 'E' => '\x1b',
        'f' => '\x0c',
        'v' => '\x0b',
        ch => ch,
    });
    false
}
