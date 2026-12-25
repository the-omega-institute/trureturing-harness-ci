//! StructuredCanonicalWriter.CanonicalNumber for syntax-checked JSON tokens.
const OUTSIDE: &str = "JSON number is outside the exact canonical decimal domain.";
const MAX: u128 = (1 << 96) - 1;
const MAX_SCALE: i32 = 28;

pub(super) fn render(raw: &str) -> Result<String, String> {
    let unsigned = raw.strip_prefix('-').unwrap_or(raw);
    let (mantissa, exponent) = unsigned.split_once(['e', 'E']).unwrap_or((unsigned, "0"));
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    // The CLR tail flag counts fractional leading zeros, but excludes
    // the single integer zero in a token beginning with "0.".
    let whole = whole.trim_start_matches('0');
    let mut digits = whole.bytes().chain(fraction.bytes()).enumerate().peekable();
    let mut point = whole.len() as i128;
    while digits.next_if(|&(_, ch)| ch == b'0').is_some() {
        point -= 1;
    }
    if digits.peek().is_none() {
        return Ok("0".into());
    }

    // An exponent beyond i64 cannot be offset by the length of a CLR token.
    // Keep the point signed until both overflow and underflow are settled.
    let exp = exponent.parse::<i64>().unwrap_or_else(|_| {
        if exponent.starts_with('-') {
            i64::MIN
        } else {
            i64::MAX
        }
    });
    point += i128::from(exp);
    if point > 29 {
        return Err(OUTSIDE.into());
    }
    if point < -28 {
        return Ok("0".into());
    }

    // Accumulate only digits that fit the 96-bit significand and scale.
    // The first discarded digit and the entire remaining tail round it once.
    let mut coefficient = 0u128;
    let mut scale = -(point as i32);
    while scale < MAX_SCALE {
        let digit = match digits.peek() {
            Some(&(_, ch)) => ch - b'0',
            None if scale < 0 => 0,
            None => break,
        };
        let next = coefficient * 10 + u128::from(digit);
        if next > MAX {
            break;
        }
        coefficient = next;
        scale += 1;
        digits.next();
    }
    if scale < 0 {
        return Err(OUTSIDE.into());
    }

    if let Some((index, guard)) = digits.next() {
        // A 5 beyond the first 29 positions already counts as a nonzero
        // tail in TryGetDecimal. Earlier exact ties round to even.
        let tail = guard == b'5' && digits.any(|(_, ch)| ch != b'0');
        if crate::policy::lean_report::decimal_increment(
            guard,
            index,
            !coefficient.is_multiple_of(2),
            tail,
        ) {
            coefficient += 1;
            if coefficient > MAX {
                if scale == 0 {
                    return Err(OUTSIDE.into());
                }
                coefficient = coefficient.div_ceil(10);
                scale -= 1;
            }
        }
    }
    if coefficient == 0 {
        return Ok("0".into());
    }
    Ok(general(coefficient, scale, raw.starts_with('-')))
}

// G29 switches to scientific notation below 1e-4. A CLR decimal never
// reaches the upper switch at 1e29. The writer strips exponent padding.
fn general(coefficient: u128, scale: i32, negative: bool) -> String {
    let mut digits = coefficient.to_string();
    let point = digits.len() as i32 - scale;
    if point < -3 {
        let significand = digits.trim_end_matches('0');
        let mut mantissa = significand.to_owned();
        if mantissa.len() > 1 {
            mantissa.insert(1, '.');
        }
        digits = format!("{mantissa}e{}", point - 1);
    } else if point <= 0 {
        digits = format!(
            "0.{}{}",
            "0".repeat((-point) as usize),
            digits.trim_end_matches('0')
        );
    } else if scale > 0 {
        digits.insert(point as usize, '.');
        digits.truncate(digits.trim_end_matches('0').trim_end_matches('.').len());
    }
    if negative {
        digits.insert(0, '-');
    }
    digits
}

#[cfg(test)]
mod tests;
