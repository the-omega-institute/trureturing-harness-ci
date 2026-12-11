//! Preserve the generator's unified diff, including difflib's repeated-line matching rule.
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Clone, Copy)]
struct Block {
    a: usize,
    b: usize,
    len: usize,
}

fn longest(
    a: &[&str],
    b: &[&str],
    positions: &HashMap<&str, Vec<usize>>,
    bounds: (usize, usize, usize, usize),
) -> Block {
    let (alo, ahi, blo, bhi) = bounds;
    let mut best = Block {
        a: alo,
        b: blo,
        len: 0,
    };
    let mut prev = HashMap::new();
    for (i, line) in a.iter().enumerate().take(ahi).skip(alo) {
        let mut current = HashMap::new();
        if let Some(indices) = positions.get(line) {
            for &j in indices
                .iter()
                .skip_while(|&&j| j < blo)
                .take_while(|&&j| j < bhi)
            {
                let len = prev.get(&j).copied().unwrap_or(0) + 1;
                current.insert(j + 1, len);
                if len > best.len {
                    best = Block {
                        a: i + 1 - len,
                        b: j + 1 - len,
                        len,
                    };
                }
            }
        }
        prev = current;
    }
    while best.a > alo && best.b > blo && a[best.a - 1] == b[best.b - 1] {
        best.a -= 1;
        best.b -= 1;
        best.len += 1;
    }
    while best.a + best.len < ahi
        && best.b + best.len < bhi
        && a[best.a + best.len] == b[best.b + best.len]
    {
        best.len += 1;
    }
    best
}
fn matches(a: &[&str], b: &[&str]) -> Vec<Block> {
    let mut positions: HashMap<&str, Vec<usize>> = HashMap::new();
    for (j, line) in b.iter().enumerate() {
        positions.entry(line).or_default().push(j);
    }
    if b.len() >= 200 {
        // Popular lines can extend a match but cannot start one.
        positions.retain(|_, indices| indices.len() <= b.len() / 100 + 1);
    }
    let mut queue = vec![(0, a.len(), 0, b.len())];
    let mut blocks = Vec::new();
    while let Some(bounds) = queue.pop() {
        let (alo, ahi, blo, bhi) = bounds;
        let found = longest(a, b, &positions, bounds);
        if found.len == 0 {
            continue;
        }
        blocks.push(found);
        if found.a > alo && found.b > blo {
            queue.push((alo, found.a, blo, found.b));
        }
        if found.a + found.len < ahi && found.b + found.len < bhi {
            queue.push((found.a + found.len, ahi, found.b + found.len, bhi));
        }
    }
    blocks.sort_by_key(|s| (s.a, s.b));
    let mut merged: Vec<Block> = Vec::new();
    for block in blocks {
        match merged.last_mut() {
            Some(prev) if prev.a + prev.len == block.a && prev.b + prev.len == block.b => {
                prev.len += block.len
            }
            _ => merged.push(block),
        }
    }
    merged.push(Block {
        a: a.len(),
        b: b.len(),
        len: 0,
    });
    merged
}
fn range(start: usize, end: usize) -> String {
    match end - start {
        0 => format!("{start},0"),
        1 => (start + 1).to_string(),
        n => format!("{},{n}", start + 1),
    }
}
pub fn unified(committed: &str, generated: &str) -> String {
    let a: Vec<_> = committed.split_inclusive('\n').collect();
    let b: Vec<_> = generated.split_inclusive('\n').collect();
    let mut edits = Vec::new();
    let (mut i, mut j) = (0, 0);
    for block in matches(&a, &b) {
        if i < block.a || j < block.b {
            edits.push((i, block.a, j, block.b));
        }
        i = block.a + block.len;
        j = block.b + block.len;
    }
    if edits.is_empty() {
        return String::new();
    }
    let mut result = String::from("--- committed\n+++ generated\n");
    let mut offset = 0;
    while offset < edits.len() {
        let mut last = offset;
        while last + 1 < edits.len() && edits[last + 1].0 - edits[last].1 <= 6 {
            last += 1;
        }
        let lo = edits[offset];
        let hi = edits[last];
        let begin_a = lo.0.saturating_sub(3);
        let begin_b = lo.2.saturating_sub(3);
        let end_a = (hi.1 + 3).min(a.len());
        let end_b = (hi.3 + 3).min(b.len());
        writeln!(
            result,
            "@@ -{} +{} @@",
            range(begin_a, end_a),
            range(begin_b, end_b)
        )
        .unwrap();
        let mut cursor = begin_a;
        for &(start_a, stop_a, start_b, stop_b) in &edits[offset..=last] {
            for line in &a[cursor..start_a] {
                result.push(' ');
                result.push_str(line);
            }
            for line in &a[start_a..stop_a] {
                result.push('-');
                result.push_str(line);
            }
            for line in &b[start_b..stop_b] {
                result.push('+');
                result.push_str(line);
            }
            cursor = stop_a;
        }
        for line in &a[cursor..end_a] {
            result.push(' ');
            result.push_str(line);
        }
        offset = last + 1;
    }
    result
}
