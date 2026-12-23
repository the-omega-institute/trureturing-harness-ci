//! SL-015 accepts the issued formula grammar. The reader supplies reference
//! membership and token boundaries. Only syntax is checked, never a value.
#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

pub fn ascii(bytes: &[u8]) -> (valid: bool)
    ensures valid == (forall|i: int| 0 <= i < bytes.len() ==> #[trigger] bytes@[i] < 128),
{
    let mut i = 0;
    while i < bytes.len()
        invariant i <= bytes.len(),
            forall|j: int| 0 <= j < i ==> #[trigger] bytes@[j] < 128,
        decreases bytes.len() - i,
    {
        if bytes[i] >= 128 { return false; }
        i += 1;
    }
    true
}

pub enum Shape { Omit, Invalid, Check }

pub fn shape(absent_or_null: bool, string: bool, object_refs: bool) -> (action: Shape)
    ensures
        (action is Omit) == absent_or_null,
        (action is Invalid) == (!absent_or_null && !(string && object_refs)),
        (action is Check) == (!absent_or_null && string && object_refs),
{
    if absent_or_null { Shape::Omit }
    else if string && object_refs { Shape::Check }
    else { Shape::Invalid }
}

pub enum Token { Sign, Product, Number, Name, Sqrt, Left, Right, End }
pub enum Action {
    Prefix, Infix, Value, Group, Function, Close, Done,
    Factor, Unbound, NeedLeft, NeedRight, NeedSqrtRight, Trailing,
}

// A binary operator starts a new factor. Once a factor is complete,
// any other token must close the innermost parenthesis or end the input.
pub fn step(factor: bool, token: Token, bound: bool, next_left: bool, frame: Option<bool>)
    -> (action: Action)
    ensures
        (action is Prefix) == (factor && token is Sign),
        (action is Infix) == (!factor && (token is Sign || token is Product)),
        (action is Value) == (factor && (token is Number || (token is Name && bound))),
        (action is Group) == (factor && token is Left),
        (action is Function) == (factor && token is Sqrt && next_left),
        (action is NeedLeft) == (factor && token is Sqrt && !next_left),
        (action is Unbound) == (factor && token is Name && !bound),
        (action is Factor) == (factor && (token is Product || token is Right || token is End)),
        (action is Close) == (!factor && token is Right && frame.is_some()),
        (action is Done) == (!factor && token is End && frame.is_none()),
        (action is Trailing) == (!factor && frame.is_none()
            && !(token is End || token is Product || token is Sign)),
        (action is NeedRight) == (!factor && frame == Some(false)
            && !(token is Right || token is Product || token is Sign)),
        (action is NeedSqrtRight) == (!factor && frame == Some(true)
            && !(token is Right || token is Product || token is Sign)),
{
    if factor {
        match token {
            Token::Sign => Action::Prefix,
            Token::Left => Action::Group,
            Token::Number => Action::Value,
            Token::Name => if bound { Action::Value } else { Action::Unbound },
            Token::Sqrt => if next_left { Action::Function } else { Action::NeedLeft },
            _ => Action::Factor,
        }
    } else {
        match token {
            Token::Sign | Token::Product => Action::Infix,
            Token::Right if frame.is_some() => Action::Close,
            Token::End if frame.is_none() => Action::Done,
            _ => match frame {
                Some(true) => Action::NeedSqrtRight,
                Some(false) => Action::NeedRight,
                None => Action::Trailing,
            }
        }
    }
}

}
