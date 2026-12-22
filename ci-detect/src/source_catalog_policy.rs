#[cfg(not(verus_keep_ghost))]
use verus_builtin_macros::verus;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

verus! {

// Read current, optionally prepare/read/check the protected plane, then
// decode current, load policy and run the timed prerequisite.
pub fn command(count: usize, current: bool, protected: bool) -> (steps: Vec<u8>)
    ensures
        (!current || !(count == 1 || (count == 3 && protected))) ==> steps@.len() == 0,
        current && count == 1 ==> steps@ == seq![1u8, 5u8, 6u8, 7u8],
        current && count == 3 && protected ==> steps@ == seq![1u8, 2u8, 3u8, 4u8, 5u8, 6u8, 7u8],
{
    let mut steps = Vec::new();
    if super::source_options_complete(count, current, protected) {
        steps.push(1);
        if count == 3 {
            steps.push(2);
            steps.push(3);
            steps.push(4);
        }
        steps.push(5);
        steps.push(6);
        steps.push(7);
    }
    steps
}

pub open spec fn valid_stages(stages: Seq<i32>) -> bool {
    stages == Seq::<i32>::empty().push(2)
        || stages == Seq::<i32>::empty().push(1).push(2)
}

pub open spec fn source_prefix(stages: Seq<i32>) -> Seq<i32> {
    if stages == Seq::<i32>::empty().push(2) {
        Seq::<i32>::empty().push(0).push(2).push(3).push(15)
    } else {
        Seq::<i32>::empty().push(0).push(1).push(2).push(3).push(15)
    }
}

pub open spec fn filtered_priority(priority: Seq<u8>, n: nat) -> Seq<i32>
    decreases n
{
    if n == 0 { Seq::<i32>::empty() }
    else {
        let previous = filtered_priority(priority, (n - 1) as nat);
        if priority[n - 1] == 3 || priority[n - 1] == 15 {
            previous
        } else {
            previous.push(priority[n - 1] as i32)
        }
    }
}

pub open spec fn source_plan(stages: Seq<i32>, priority: Seq<u8>) -> Seq<i32> {
    source_prefix(stages) + filtered_priority(priority, priority.len() as nat)
}

pub fn plan(stages: &[i32], priority: &[u8]) -> (result: Option<Vec<i32>>)
    requires stages.len() <= i32::MAX && priority.len() <= i32::MAX,
    ensures match result {
        None => !valid_stages(stages@),
        Some(rows) => valid_stages(stages@) && rows@ == source_plan(stages@, priority@),
    },
{
    if stages.len() == 1 {
        if stages[0] != 2 { return None; }
        assert(stages@ =~= Seq::<i32>::empty().push(2));
    } else if stages.len() == 2 {
        if stages[0] != 1 || stages[1] != 2 { return None; }
        assert(stages@ =~= Seq::<i32>::empty().push(1).push(2));
    } else {
        return None;
    }

    let mut rows = Vec::new();
    rows.push(0);
    if stages.len() == 1 {
        rows.push(2);
    } else {
        rows.push(1);
        rows.push(2);
    }
    rows.push(3);
    rows.push(15);
    assert(rows@ =~= source_prefix(stages@));

    let mut i = 0usize;
    while i < priority.len()
        invariant
            i <= priority.len() <= i32::MAX,
            rows@ == source_prefix(stages@) + filtered_priority(priority@, i as nat),
        decreases priority.len() - i,
    {
        let value = priority[i];
        if value != 3 && value != 15 { rows.push(value as i32); }
        proof { reveal_with_fuel(filtered_priority, 2); }
        i += 1;
    }
    Some(rows)
}

pub fn stamp(descriptor_severity: i32, descriptor_effect: i32, override_effect: i32)
    -> (result: Option<(i32, i32)>)
    ensures match result {
        None => descriptor_severity < 0 || descriptor_severity > 2
            || descriptor_effect < 0 || descriptor_effect > 2
            || override_effect < -1 || override_effect > 2,
        Some((severity, effect)) => {
            &&& 0 <= severity <= 2
            &&& 0 <= effect <= 2
            &&& (override_effect == -1
                ==> severity == descriptor_severity && effect == descriptor_effect)
            &&& (override_effect >= 0
                ==> effect == override_effect
                && severity == (if override_effect == 1 { 2i32 } else { 1i32 }))
        },
    },
{
    if descriptor_severity < 0 || descriptor_severity > 2
        || descriptor_effect < 0 || descriptor_effect > 2
        || override_effect < -1 || override_effect > 2 {
        return None;
    }
    if override_effect == -1 {
        Some((descriptor_severity, descriptor_effect))
    } else {
        Some((if override_effect == 1 { 2 } else { 1 }, override_effect))
    }
}

}
