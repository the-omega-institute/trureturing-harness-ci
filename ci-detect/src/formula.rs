use crate::policy::{FormulaStep, FormulaToken, formula_step};
use serde::Deserialize;
use std::collections::HashSet;
use std::io::{Read, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Expression {
    source: String,
    refs: HashSet<String>,
}

enum Token<'a> {
    Number,
    Name(&'a str),
    Punctuation(u8),
}

fn tokenize(source: &str) -> Result<Vec<Token<'_>>, String> {
    let source = source.trim();
    if !source.is_ascii() {
        return Err("formula must be ASCII".into());
    }

    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let mut pos = 0;
    while pos < bytes.len() {
        let start = pos;
        let first = bytes[pos];
        pos += 1;
        match first {
            b' ' | b'\t'..=b'\r' => {}
            b'0'..=b'9' => {
                while bytes.get(pos).is_some_and(u8::is_ascii_digit) {
                    pos += 1;
                }
                if bytes.get(pos) == Some(&b'.')
                    && bytes.get(pos + 1).is_some_and(u8::is_ascii_digit)
                {
                    pos += 2;
                    while bytes.get(pos).is_some_and(u8::is_ascii_digit) {
                        pos += 1;
                    }
                }
                tokens.push(Token::Number);
            }
            b'a'..=b'z' | b'A'..=b'Z' => {
                while bytes
                    .get(pos)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))
                {
                    pos += 1;
                }
                tokens.push(Token::Name(&source[start..pos]));
            }
            b'(' | b')' | b'+' | b'-' | b'*' | b'/' => tokens.push(Token::Punctuation(first)),
            other => return Err(format!("illegal formula character '{}'", char::from(other))),
        }
    }
    Ok(tokens)
}

enum Group {
    Parenthesis,
    SquareRoot,
}

impl Expression {
    fn validate(&self) -> Result<(), String> {
        let tokens = tokenize(&self.source)?;
        let mut stream = tokens.iter();
        let mut groups = Vec::new();
        let mut expect_factor = true;

        loop {
            let token = stream.next();
            let kind = match token {
                None => FormulaToken::End,
                Some(Token::Number) => FormulaToken::Number,
                Some(Token::Name("sqrt")) => FormulaToken::Sqrt,
                Some(Token::Name(name)) if self.refs.contains(*name) => FormulaToken::Bound,
                Some(Token::Name(_)) => FormulaToken::Unbound,
                Some(Token::Punctuation(b'+' | b'-')) => FormulaToken::Sign,
                Some(Token::Punctuation(b'*' | b'/')) => FormulaToken::Product,
                Some(Token::Punctuation(b'(')) => FormulaToken::Open,
                Some(Token::Punctuation(b')')) => FormulaToken::Close,
                Some(Token::Punctuation(_)) => unreachable!("lexer emits only grammar punctuation"),
            };
            match formula_step(expect_factor, !groups.is_empty(), kind) {
                FormulaStep::Value => expect_factor = false,
                FormulaStep::Sign => {}
                FormulaStep::Operator => expect_factor = true,
                FormulaStep::Open => groups.push(Group::Parenthesis),
                FormulaStep::Sqrt => {
                    if !matches!(stream.next(), Some(Token::Punctuation(b'('))) {
                        return Err("sqrt requires parentheses".into());
                    }
                    groups.push(Group::SquareRoot);
                }
                FormulaStep::Close => {
                    groups.pop();
                }
                FormulaStep::Accept => return Ok(()),
                FormulaStep::Unbound => {
                    let Some(Token::Name(name)) = token else {
                        unreachable!()
                    };
                    return Err(format!("unbound formula ref {name}"));
                }
                FormulaStep::NeedFactor => return Err("expected formula factor".into()),
                FormulaStep::NeedClose => {
                    return Err(match groups.last() {
                        Some(Group::SquareRoot) => "sqrt is missing a closing parenthesis",
                        Some(Group::Parenthesis) => "missing closing parenthesis",
                        None => unreachable!("only an open group requires a close"),
                    }
                    .into());
                }
                FormulaStep::Trailing => return Err("trailing formula tokens".into()),
            }
        }
    }
}

/// The caller preserves JSON traversal order and resolves the property names in each refs object.
pub fn write_results(input: impl Read, output: impl Write) -> crate::Result<()> {
    let expressions: Vec<Expression> = serde_json::from_reader(input)?;
    let diagnostics: Vec<_> = expressions
        .iter()
        .map(|value| value.validate().err())
        .collect();
    serde_json::to_writer(output, &diagnostics)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Expression;

    #[test]
    fn preserves_the_first_diagnostic_and_the_innermost_group() {
        let cases = [
            ("sqrt(a*-2)/(+a)", None),
            ("\u{a0}2\u{a0}", None),
            ("2\u{a0}+3", Some("formula must be ASCII")),
            ("unbound @", Some("illegal formula character '@'")),
            ("1.", Some("illegal formula character '.'")),
            ("missing", Some("unbound formula ref missing")),
            ("sqrt 2", Some("sqrt requires parentheses")),
            ("sqrt(-)", Some("expected formula factor")),
            ("(sqrt(1 2))", Some("sqrt is missing a closing parenthesis")),
            ("sqrt((2 3))", Some("missing closing parenthesis")),
            ("1e3", Some("trailing formula tokens")),
        ];
        for (source, expected) in cases {
            let expression = Expression {
                source: source.into(),
                refs: ["a".into()].into(),
            };
            assert_eq!(expression.validate().err().as_deref(), expected, "{source}");
        }
    }
}
