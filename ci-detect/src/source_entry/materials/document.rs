//! Byte positions and diagnostics specific to JsonDocument. Never convert
//! numbers to a machine numeric type when the caller only needs a token.
use super::{Prefix, Result};

impl<'a> Prefix<'a> {
    fn digits(&mut self, fraction: bool) -> Result<()> {
        if self.rest.is_empty() {
            return Err(self.at(
                "",
                "Expected a digit ('0'-'9'), but instead reached end of data.",
            ));
        }
        let tail = self.rest.trim_start_matches(|c: char| c.is_ascii_digit());
        if tail.len() == self.rest.len() {
            return Err(self.unexpected(if fraction {
                "is invalid within a number, immediately after a decimal point ('.'). Expected a digit ('0'-'9')."
            } else {
                "is invalid within a number, immediately after a sign character ('+' or '-'). Expected a digit ('0'-'9')."
            }));
        }
        self.rest = tail;
        Ok(())
    }

    pub(super) fn number_token(&mut self, depth: usize) -> Result<&'a str> {
        let source = self.rest;
        self.rest = source.strip_prefix('-').unwrap_or(source);
        if let Some(tail) = self.rest.strip_prefix('0') {
            self.rest = tail;
            if let Some(c) = tail.chars().next().filter(char::is_ascii_digit) {
                return Err(self.at("", &format!("Invalid leading zero before '{c}'.")));
            }
        } else {
            self.digits(false)?;
        }
        if let Some(tail) = self.rest.strip_prefix('.') {
            self.rest = tail;
            self.digits(true)?;
        }
        if let Some(tail) = self.rest.strip_prefix(['E', 'e']) {
            self.rest = tail.strip_prefix(['+', '-']).unwrap_or(tail);
            self.digits(false)?;
        }
        let token = &source[..source.len() - self.rest.len()];
        let reason = "is an invalid end of a number. Expected a delimiter.";
        if self.rest.is_empty() {
            if depth > 0 {
                let last = &token[token.len() - 1..];
                return Err(self.at("", &format!("'{last}' {reason}")));
            }
        } else if !self
            .rest
            .starts_with([' ', '\n', '\r', '\t', ',', '}', ']', '/'])
        {
            let diagnostic = if (self.evidence || self.formula_path.is_some())
                && token.contains('.')
                && !token.contains(['e', 'E'])
            {
                "is an invalid end of a number. Expected 'E' or 'e'."
            } else {
                reason
            };
            return Err(self.unexpected(diagnostic));
        }
        // The caller advances the cursor for every token, including numbers.
        self.rest = source;
        Ok(token)
    }

    // A failed string parse may indicate a bad escape, not truncation.
    pub(super) fn invalid_string(&mut self) -> Option<String> {
        let token = self.rest;
        let mut chars = token.char_indices().skip(1);
        while let Some((at, c)) = chars.next() {
            match c {
                '"' => break,
                '\\' => match chars.next()? {
                    (_, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't') => (),
                    (_, 'u') => {
                        for _ in 0..4 {
                            let (pos, hex) = chars.next()?;
                            if !hex.is_ascii_hexdigit() {
                                self.rest = &token[pos..];
                                return Some(self.unexpected(r"is not a hex digit following '\u' within a JSON string. The string should be correctly escaped."));
                            }
                        }
                    }
                    (pos, _) => {
                        self.rest = &token[pos..];
                        return Some(self.unexpected("is an invalid escapable character within a JSON string. The string should be correctly escaped."));
                    }
                },
                '\0'..='\x1f' => {
                    self.rest = &token[at..];
                    return Some(self.unexpected(
                        "is invalid within a JSON string. The string should be correctly escaped.",
                    ));
                }
                _ => (),
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::super::document;

    #[test]
    fn malformed_tokens_keep_the_first_bad_byte() {
        for (text, start, at) in [
            (r#"{"x":-01}"#, "Invalid leading zero before '1'.", 7),
            (
                r#"{"x":1e+}"#,
                "'}' is invalid within a number, immediately after a sign",
                8,
            ),
            (
                r#"{"x":1.}"#,
                "'}' is invalid within a number, immediately after a decimal point",
                7,
            ),
            (r#"{"x":1a}"#, "'a' is an invalid end of a number.", 6),
            (r#"{"x":2.3"#, "'3' is an invalid end of a number.", 8),
            (r#"{"x":"\u012"}"#, "'\"' is not a hex digit", 11),
            (
                r#"{"x":"\uD800\q"}"#,
                "'q' is an invalid escapable character",
                13,
            ),
            (
                "{\"x\":\"abc\t\"}",
                "'0x09' is invalid within a JSON string.",
                9,
            ),
            ("4e-", "Expected a digit", 3),
        ] {
            let message = document(text).unwrap_err();
            assert!(message.starts_with(start), "{text}: {message}");
            assert!(
                message.ends_with(&format!("LineNumber: 0 | BytePositionInLine: {at}.")),
                "{text}: {message}"
            );
        }
        for number in ["0", "-0", "2.3E-8", "-45e+2", "4e39999999999"] {
            assert_eq!(document(number).unwrap().get(), number);
        }
    }
}
