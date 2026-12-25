//! Preserve the two distinct header reads and the observation before the
//! downgrade check. The issued query machine short circuits each operation.
use super::{DeltaRuleContext, Snapshot, process, raw_header, wide};
use crate::{
    policy::utility_classification::{self as classify, Query, Source},
    source_entry::{
        Result,
        scoped::{Finding, utility},
    },
};

const INVALID: &str = "invalid native utility classification result";

fn display(text: &str) -> &str {
    match raw_header(text, false).flatten() {
        Some(u) => utility::admission(u).map_or("unparsed", |d| d.kind),
        None => "missing",
    }
}

struct Reader<'a, 'r> {
    old: &'a Snapshot,
    now: &'a Snapshot,
    path: &'a str,
    rows: &'r mut Vec<Finding>,
    before: &'a str,
    after: &'a str,
    left: Option<(Option<&'a str>, &'a str)>,
    right: Option<(Option<&'a str>, &'a str)>,
    kinds: [i32; 2],
    error: Option<String>,
}

impl Reader<'_, '_> {
    fn query(&mut self, q: Query) -> Result<bool> {
        let p = self.path;
        Ok(match q {
            Query::Baseline => self.old.files.contains_key(p),
            Query::Current => self.now.files.contains_key(p),
            Query::Before => {
                self.before = display(process::strict(self.old.files[p].bytes())?);
                true
            }
            Query::After => {
                self.after = display(process::strict(self.now.files[p].bytes())?);
                classify::compare_text(q, &wide(self.before), &wide(self.after))
            }
            Query::Observe => {
                self.rows.push(Finding::new(p,&format!("UTILITY-CLASSIFICATION-CHANGED module={p} before={} after={} semantics=unverified-by-machine",self.before,self.after),Some(0)));
                true
            }
            Query::OldHeader => {
                self.left = utility::utility_and_body(process::strict(self.old.files[p].bytes())?);
                self.left.is_some()
            }
            Query::NewHeader => {
                self.right = utility::utility_and_body(process::strict(self.now.files[p].bytes())?);
                self.right.is_some()
            }
            Query::OldUtility | Query::NewUtility => {
                let i = usize::from(q == Query::NewUtility);
                let Some(d) = [self.left, self.right][i]
                    .and_then(|h| h.0)
                    .and_then(utility::admission)
                else {
                    return Ok(false);
                };
                self.kinds[i] = d.kind_id();
                true
            }
            Query::OldKind => classify::check_kind(q, self.kinds[0]),
            Query::NewKind => classify::check_kind(q, self.kinds[1]),
            Query::Bodies => classify::compare_text(
                q,
                &wide(self.left.ok_or(INVALID)?.1),
                &wide(self.right.ok_or(INVALID)?.1),
            ),
        })
    }
}

impl Source for Reader<'_, '_> {
    fn ask(&mut self, q: Query) -> std::result::Result<bool, ()> {
        self.query(q).map_err(|e| self.error = Some(e))
    }
}

pub(super) fn evaluate(
    ctx: &DeltaRuleContext<'_>,
    path: &str,
    rows: &mut Vec<Finding>,
) -> Result<()> {
    let mut reader = Reader {
        old: ctx.baseline,
        now: ctx.current,
        path,
        rows,
        before: "",
        after: "",
        left: None,
        right: None,
        kinds: [0; 2],
        error: None,
    };
    if classify::run(&mut reader, false)
        .map_err(|()| reader.error.take().unwrap_or_else(|| INVALID.into()))?
    {
        rows.push(Finding::new(
            path,
            &format!(
                "UTILITY-CLASSIFICATION-DOWNGRADE module={path} reason=ordinary-body-unchanged"
            ),
            None,
        ));
    }
    Ok(())
}
