//! VSTest expressions with distinct method and theory display names.
use crate::policy::{Comparison, FastFilter, Join, accepts, combine, reduce_before};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilterError {
    InvalidFastFilter,
    EmptyGroup,
    MissingOpen,
    MissingClose,
    MissingOperand,
    MissingOperator,
    InvalidOperator(String),
    InvalidCondition(String),
    InvalidEscape(String),
}

impl fmt::Display for FilterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFastFilter => f.write_str("An error occurred while creating Fast filter."),
            Self::EmptyGroup => f.write_str("Empty parenthesis ( )"),
            Self::MissingOpen => f.write_str("Missing '('"),
            Self::MissingClose => f.write_str("Missing ')'"),
            Self::MissingOperand => f.write_str("Missing operand"),
            Self::MissingOperator => f.write_str("Missing Operator '|' or '&'"),
            Self::InvalidOperator(s) => write!(f, "Invalid Operator '{s}'"),
            Self::InvalidCondition(s) => write!(f, "Invalid Condition '{s}'"),
            Self::InvalidEscape(s) => write!(
                f,
                "Filter string '{s}' includes unrecognized escape sequence."
            ),
        }
    }
}

impl std::error::Error for FilterError {}

/// Split on unescaped ASCII delimiters, preserving them as separate tokens.
/// Preserve the escapes themselves until the value is isolated.
struct Tokens<'a> {
    rest: &'a str,
    delimiters: &'static [u8],
}

impl<'a> Iterator for Tokens<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let bytes = self.rest.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\\' {
                i += 2;
            } else if self.delimiters.contains(&bytes[i]) {
                if i == 0 {
                    i = if bytes[0] == b'!' && matches!(bytes.get(1), Some(b'=' | b'~')) {
                        2
                    } else {
                        1
                    };
                }
                break;
            } else {
                i += 1;
            }
        }
        let (token, rest) = self.rest.split_at(i.min(bytes.len()));
        self.rest = rest;
        Some(token.trim())
    }
}

fn value(text: &str) -> Result<String, FilterError> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(special @ ('\\' | '(' | ')' | '&' | '|' | '=' | '!' | '~')) => {
                    out.push(special)
                }
                _ => return Err(FilterError::InvalidEscape(text.to_owned())),
            }
        } else {
            out.push(c);
        }
    }
    Ok(out.to_ascii_lowercase())
}

fn condition(text: &str, method: &str, display: &str) -> Result<(bool, Comparison), FilterError> {
    let mut parts = Tokens {
        rest: text,
        delimiters: b"=!~",
    };
    let (property, op, needle) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(s), None, None, None) => ("FullyQualifiedName", Comparison::Contains, value(s)?),
        (Some(name), Some(op), Some(v), None)
            if !name.is_empty() && !op.is_empty() && !v.is_empty() =>
        {
            let kind = match op {
                "=" => Comparison::Equal,
                "!=" => Comparison::NotEqual,
                "~" => Comparison::Contains,
                "!~" => Comparison::NotContains,
                _ => return Err(FilterError::InvalidOperator(op.to_owned())),
            };
            (name, kind, value(v)?)
        }
        _ => return Err(FilterError::InvalidCondition(text.to_owned())),
    };

    let field = if property.eq_ignore_ascii_case("FullyQualifiedName") {
        Some(method.to_ascii_lowercase())
    } else if property.eq_ignore_ascii_case("DisplayName") {
        Some(display.to_ascii_lowercase())
    } else {
        None
    };
    Ok((
        accepts(op, field.as_deref().map(str::as_bytes), needle.as_bytes()),
        op,
    ))
}

#[derive(Default)]
struct Expression {
    rows: Vec<bool>,
    // None delimits an open parenthesis.
    operators: Vec<Option<Join>>,
}

impl Expression {
    fn apply(&mut self, op: Join) -> Result<(), FilterError> {
        let right = self.rows.pop().ok_or(FilterError::MissingOperand)?;
        let left = self.rows.last_mut().ok_or(FilterError::MissingOperand)?;
        *left = combine(*left, right, op);
        Ok(())
    }

    fn parse(mut self, text: &str, method: &str, display: &str) -> Result<bool, FilterError> {
        // The adapter checks for an empty group before tokenization.
        if text
            .match_indices('(')
            .any(|(i, _)| text[i + 1..].trim_start().starts_with(')'))
        {
            return Err(FilterError::EmptyGroup);
        }
        let tokens = Tokens {
            rest: text,
            delimiters: b"()&|",
        };
        let mut fast = FastFilter::Start;
        for token in tokens {
            match token {
                "" => continue,
                "(" => self.operators.push(None),
                ")" => {
                    while let Some(op) = self.operators.pop().ok_or(FilterError::MissingOpen)? {
                        self.apply(op)?;
                    }
                }
                "&" | "|" => {
                    let op = if token == "&" { Join::And } else { Join::Or };
                    while let Some(Some(top)) = self.operators.last().copied() {
                        if !reduce_before(Some(top), op) {
                            break;
                        }
                        self.operators.pop();
                        self.apply(top)?;
                    }
                    fast = fast.join(op);
                    self.operators.push(Some(op));
                }
                _ => {
                    let (rows, op) = condition(token, method, display)?;
                    fast = fast.condition(op);
                    self.rows.push(rows);
                }
            }
        }
        while let Some(op) = self.operators.pop() {
            self.apply(op.ok_or(FilterError::MissingClose)?)?;
        }
        if self.rows.len() > 1 {
            return Err(FilterError::MissingOperator);
        }
        let rows = self.rows.pop().ok_or(FilterError::MissingOperand)?;
        // A later comparison or conjunction can disable the shortcut.
        if fast == FastFilter::LeadingOr {
            return Err(FilterError::InvalidFastFilter);
        }
        Ok(rows)
    }
}

pub fn selected(filter: Option<&str>, method: &str, display: &str) -> Result<bool, FilterError> {
    filter.map_or(Ok(true), |text| {
        Expression::default().parse(text, method, display)
    })
}
