#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route { Other, Json, Yaml, Chronicle, Tower, GovernedJson, GovernedYaml }

// Resolution is performed on every non-auxiliary file, even one with no
// scanner. The exact tower path is always governed and takes precedence.
pub fn route(tower: bool, resolved: bool, json: bool, yaml: bool, chronicle: bool)
    -> (r: Route)
    ensures
        (r == Route::Tower) == tower,
        (r == Route::GovernedJson) == (!tower && resolved && json),
        (r == Route::Json) == (!tower && !resolved && json),
        (r == Route::GovernedYaml) == (!tower && resolved && !json && yaml),
        (r == Route::Yaml) == (!tower && !resolved && !json && yaml),
        (r == Route::Chronicle) == (!tower && !json && !yaml && chronicle),
        (r == Route::Other) == (!tower && !json && !yaml && !chronicle),
{
    if tower { Route::Tower }
    else if json { if resolved { Route::GovernedJson } else { Route::Json } }
    else if yaml { if resolved { Route::GovernedYaml } else { Route::Yaml } }
    else if chronicle { Route::Chronicle }
    else { Route::Other }
}

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format { Clean, Bom, Whitespace, Ending }

pub open spec fn single_lf(text: Seq<u16>) -> bool {
    text.len() > 0 && text.last() == 10
        && (text.len() == 1 || text[text.len() - 2] != 10)
}

pub fn format(text: &[u16], bom: bool, trailing: bool, cr: bool) -> (f: Format)
    ensures
        (f == Format::Bom) == bom,
        (f == Format::Whitespace) == (!bom && (trailing || cr)),
        (f == Format::Ending) == (!bom && !trailing && !cr && !single_lf(text@)),
        (f == Format::Clean) == (!bom && !trailing && !cr && single_lf(text@)),
{
    let n = text.len();
    if bom { Format::Bom }
    else if trailing || cr { Format::Whitespace }
    else if n == 0 || text[n - 1] != 10 || (n >= 2 && text[n - 2] == 10) { Format::Ending }
    else { Format::Clean }
}

pub open spec fn trailing_at(text: Seq<u16>, i: int) -> bool {
    0 <= i < text.len() && (text[i] == 32 || text[i] == 9 || text[i] == 13)
        && (i + 1 == text.len() || text[i + 1] == 10)
}

// Array.FindIndex + 1 reports line zero for an internal CR without
// trailing whitespace. Keep the sentinel separate from the first line.
pub fn first_trailing(text: &[u16]) -> (end: usize)
    ensures
        end <= text.len(),
        end < text.len() ==> trailing_at(text@, end as int),
        forall|i: int| 0 <= i < end ==> !#[trigger] trailing_at(text@, i),
{
    let mut i = 0usize;
    while i < text.len()
        invariant
            i <= text.len(),
            forall|j: int| 0 <= j < i ==> !#[trigger] trailing_at(text@, j),
        decreases text.len() - i,
    {
        if (text[i] == 32 || text[i] == 9 || text[i] == 13)
            && (i + 1 == text.len() || text[i + 1] == 10) { return i; }
        i += 1;
    }
    i
}

} // verus!
