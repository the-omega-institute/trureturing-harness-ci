#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// ScribeDescribeContract.RequiresLatex uses ordinal set membership.
pub fn describe_required(kind: &[u16], theorem: &[u16], proposition: &[u16], lemma: &[u16])
    -> (required: bool)
    ensures required == (kind@ == theorem@ || kind@ == proposition@ || kind@ == lemma@),
{
    super::finding::ordinal(kind, theorem) == 0
        || super::finding::ordinal(kind, proposition) == 0
        || super::finding::ordinal(kind, lemma) == 0
}

// SL-023 consumes the shared Scribe contract's classification. Whether
// LaTeX is itself valid is not part of this admission decision.
pub fn describe_blocks(required: bool, failed: bool, origin: &[u16], derived: &[u16])
    -> (block: bool)
    ensures block == (required && !failed && origin@ != derived@),
{
    required && !failed && super::finding::ordinal(origin, derived) != 0
}

// SL-032. A group identifies one exact byte string. Absence of a body
// is distinct from a group for an empty byte string.
#[derive(Clone, Copy)]
pub struct Narrative {
    pub source: bool,
    pub current: bool,
    pub kind: i32,
    pub group: Option<usize>,
}

pub fn narrative_body(row: Narrative, deleted: bool) -> (read: bool)
    ensures read == (row.source && (if deleted { row.kind == 2 } else { row.kind == 0 })),
{
    row.source && row.kind == (if deleted { 2 } else { 0 })
}

pub open spec fn occurrences(rows: Seq<Narrative>, n: nat, group: usize, kind: i32) -> nat
    decreases n
{
    if n == 0 { 0 }
    else {
        let row = rows[n - 1];
        occurrences(rows, (n - 1) as nat, group, kind)
            + if row.group == Some(group) && row.kind == kind { 1nat } else { 0nat }
    }
}

pub open spec fn unique_move(rows: Seq<Narrative>, row: Narrative) -> bool {
    row.kind == 0 && match row.group {
        None => false,
        Some(g) => occurrences(rows, rows.len(), g, 2) == 1
            && occurrences(rows, rows.len(), g, 0) == 1,
    }
}

pub open spec fn scan_prefix(rows: Seq<Narrative>, n: nat) -> Seq<usize>
    decreases n
{
    if n == 0 { Seq::empty() }
    else {
        let prior = scan_prefix(rows, (n - 1) as nat);
        let row = rows[n - 1];
        if row.source && row.current && !unique_move(rows, row) {
            prior.push((n - 1) as usize)
        } else { prior }
    }
}

pub fn narrative_plan(rows: &[Narrative], groups: usize) -> (plan: Vec<usize>)
    requires forall|i: int| 0 <= i < rows.len() ==> match #[trigger] rows@[i].group {
        Some(g) => g < groups,
        None => true,
    },
    ensures plan@ == scan_prefix(rows@, rows@.len()),
{
    let mut counts: Vec<(usize, usize)> = Vec::new();
    while counts.len() < groups
        invariant counts.len() <= groups,
            forall|g: int| 0 <= g < counts.len() ==> #[trigger] counts@[g] == (0usize, 0usize),
        decreases groups - counts.len(),
    {
        counts.push((0usize, 0usize));
    }
    let mut i = 0usize;
    while i < rows.len()
        invariant
            i <= rows.len(), counts.len() == groups,
            forall|k: int| 0 <= k < rows.len() ==> match #[trigger] rows@[k].group {
                Some(g) => g < groups, None => true,
            },
            forall|g: usize| g < groups ==> {
                &&& (#[trigger] counts@[g as int]).0 == occurrences(rows@, i as nat, g, 2)
                &&& counts@[g as int].1 == occurrences(rows@, i as nat, g, 0)
                &&& counts@[g as int].0 <= i && counts@[g as int].1 <= i
            },
        decreases rows.len() - i,
    {
        let row = rows[i];
        if let Some(g) = row.group {
            assert(rows@[i as int].group == Some(g));
            assert(g < groups);
            let (deleted, added) = counts[g];
            counts[g] = (if row.kind == 2 { deleted + 1 } else { deleted },
                if row.kind == 0 { added + 1 } else { added });
        }
        proof { reveal_with_fuel(occurrences, 2); }
        i += 1;
    }
    let mut plan = Vec::new();
    let mut j = 0usize;
    while j < rows.len()
        invariant
            j <= rows.len(), counts.len() == groups,
            forall|k: int| 0 <= k < rows.len() ==> match #[trigger] rows@[k].group {
                Some(g) => g < groups, None => true,
            },
            plan@ == scan_prefix(rows@, j as nat),
            forall|g: usize| g < groups ==> {
                &&& (#[trigger] counts@[g as int]).0 == occurrences(rows@, rows@.len(), g, 2)
                &&& counts@[g as int].1 == occurrences(rows@, rows@.len(), g, 0)
            },
        decreases rows.len() - j,
    {
        let row = rows[j];
        let moved = row.kind == 0 && match row.group {
            None => false,
            Some(g) => {
                assert(rows@[j as int].group == Some(g));
                counts[g].0 == 1 && counts[g].1 == 1
            },
        };
        if row.source && row.current && !moved { plan.push(j); }
        proof { reveal_with_fuel(scan_prefix, 2); }
        j += 1;
    }
    plan
}

// SL-025 is lexical, including empty stems. SL-015's definition parser
// would reject some of these paths and cannot be used for membership.
pub fn stem_kind(path: &[u16], root: &[u16], markdown: &[u16], source: &[u16]) -> (kind: u8)
    ensures
        kind <= 2,
        (kind == 1) == (super::bootstrap::occurs(path@, root@, false, 0)
            && super::bootstrap::occurs(path@, markdown@, false, path.len() - markdown.len())),
        (kind == 2) == (super::bootstrap::occurs(path@, root@, false, 0)
            && !super::bootstrap::occurs(path@, markdown@, false, path.len() - markdown.len())
            && super::bootstrap::occurs(path@, source@, false, path.len() - source.len())),
{
    if !super::bootstrap::matches(path, root, 1, false) { 0 }
    else if super::bootstrap::matches(path, markdown, 2, false) { 1 }
    else if super::bootstrap::matches(path, source, 2, false) { 2 }
    else { 0 }
}

#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StemStep {
    Protected, MarkdownAffected, SourceAffected, Paired, InBaseline,
    Changed, ProtectedGrowth, MissingSource, MissingProjection, Skip,
}

pub fn current_stem(source: bool, paired: bool, protected: bool) -> (step: StemStep)
    ensures
        (step == StemStep::MissingSource) == (!source && !paired),
        (step == StemStep::MissingProjection) == (source && !paired && !protected),
        (step == StemStep::Skip) == (paired || (source && protected)),
{
    if paired { StemStep::Skip }
    else if !source { StemStep::MissingSource }
    else if protected { StemStep::Skip }
    else { StemStep::MissingProjection }
}

// One predicate at a time. Impact includes implementation rechecks, while
// candidate-only growth requires an actual change to the source itself.
pub fn delta_step(probe: StemStep, hit: bool) -> (next: StemStep)
    ensures
        (next == StemStep::MarkdownAffected) == (probe == StemStep::Protected && hit),
        (next == StemStep::SourceAffected) == (probe == StemStep::MarkdownAffected && !hit),
        (next == StemStep::Paired) == ((probe == StemStep::MarkdownAffected
            || probe == StemStep::SourceAffected) && hit),
        (next == StemStep::InBaseline) == (probe == StemStep::Paired && !hit),
        (next == StemStep::Changed) == (probe == StemStep::InBaseline && !hit),
        (next == StemStep::ProtectedGrowth) == (probe == StemStep::Changed && hit),
        (next == StemStep::MissingProjection) == ((probe == StemStep::InBaseline && hit)
            || ((probe == StemStep::Changed || probe == StemStep::ProtectedGrowth) && !hit)),
        next != StemStep::Protected && next != StemStep::MissingSource,
{
    match probe {
        StemStep::Protected => if hit { StemStep::MarkdownAffected } else { StemStep::Skip },
        StemStep::MarkdownAffected => if hit { StemStep::Paired } else { StemStep::SourceAffected },
        StemStep::SourceAffected => if hit { StemStep::Paired } else { StemStep::Skip },
        StemStep::Paired => if hit { StemStep::Skip } else { StemStep::InBaseline },
        StemStep::InBaseline => if hit { StemStep::MissingProjection } else { StemStep::Changed },
        StemStep::Changed => if hit { StemStep::ProtectedGrowth } else { StemStep::MissingProjection },
        StemStep::ProtectedGrowth => if hit { StemStep::Skip } else { StemStep::MissingProjection },
        _ => StemStep::Skip,
    }
}

// 1 is a direct supporting file, 2 a direct project, 3 a definition source.
pub fn classify(direct: bool, support: bool, project_suffix: bool, stem: bool,
    definition: bool, round_trip: bool) -> (kind: u32)
    ensures
        kind <= 3,
        (kind == 3) == (definition && round_trip),
        (kind == 2) == (!(definition && round_trip) && direct && project_suffix && stem),
        (kind == 1) == (!(definition && round_trip) && direct && !(project_suffix && stem) && support),
{
    if definition && round_trip { 3 }
    else if direct && project_suffix && stem { 2 }
    else if direct && support { 1 }
    else { 0 }
}

// 0 finishes silently, 1 asks for the next predicate result, 2 reports all
// but the first project. Never evaluate scope for a singleton or after a hit.
pub fn composition(count: usize, inspected: usize, hit: bool) -> (step: u32)
    requires inspected <= count, hit ==> inspected > 0,
    ensures
        step <= 2,
        (step == 0) == (count <= 1 || (!hit && inspected == count)),
        (step == 1) == (count > 1 && !hit && inspected < count),
        (step == 2) == (count > 1 && hit),
{
    if count <= 1 { 0 }
    else if hit { 2 }
    else if inspected < count { 1 }
    else { 0 }
}

}
