use super::{Options, Result, Scan, Slot, address, materials, record, wide};
use crate::{
    finding_order::ledger_walk,
    ledger,
    policy::{
        ledger_scan::{self, Step},
        literature,
    },
};

struct Node<'a> {
    raw: &'a [u8],
    location: String,
    slot: Slot,
    properties: record::Members<'a>,
    children: Vec<&'a [u8]>,
}
impl<'a> Node<'a> {
    fn new(raw: &'a [u8], location: String, slot: Slot) -> Self {
        Self {
            raw,
            location,
            slot,
            properties: Vec::new(),
            children: Vec::new(),
        }
    }
}

impl Scan<'_> {
    pub(super) fn walk(
        &mut self,
        raw: &[u8],
        location: &str,
        slot: Slot,
        strings: bool,
        order: bool,
    ) -> Result<()> {
        const INVALID: &str = "invalid native ledger traversal";
        let options = Options {
            anomalies: true,
            strings,
            order,
        };
        let mut nodes = vec![Node::new(raw, location.to_owned(), slot)];
        let mut case_value = None;
        let mut case_id = Vec::new();
        let mut error = None;
        let mut visit = |step: Step, index: i32| -> Result<i32> {
            let at = index as usize;
            let node = nodes.last_mut().ok_or(INVALID)?;
            match step {
                Step::Kind => return Ok(record::kind(node.raw)),
                Step::Properties => {
                    node.properties = materials::document_members(node.raw)?;
                    return i32::try_from(node.properties.len()).map_err(|_| INVALID.into());
                }
                Step::Order => {
                    // Decode every name even after an inversion. A later
                    // malformed escape wins over an unsorted-object finding.
                    let keys = node
                        .properties
                        .iter()
                        .map(|(k, _)| record::name(k).map(|s| wide(&s)))
                        .collect::<Result<Vec<_>>>()?;
                    let views = keys.iter().map(Vec::as_slice).collect::<Vec<_>>();
                    return Ok(i32::from(ledger_scan::ordered(&views)));
                }
                Step::Classify => return record::classify(&node.properties),
                Step::CaseId | Step::Case => {
                    case_value = record::lookup(
                        &node.properties,
                        if step == Step::CaseId {
                            "case_id"
                        } else {
                            "case"
                        },
                    )?;
                    return Ok(i32::from(case_value.is_some()));
                }
                Step::Text => {
                    let Some(text) = materials::document_string(case_value.ok_or(INVALID)?)? else {
                        return Ok(0);
                    };
                    case_id = wide(&text);
                }
                Step::Pattern => return Ok(i32::from(literature::code(&case_id, false))),
                Step::Task => return Ok(i32::from(self.tasks.contains(&case_id))),
                Step::Unsorted => {
                    self.report(&format!("object keys are not sorted at {}", node.location))
                }
                Step::Unknown => self.report(&format!(
                    "unknown anomaly-bearing schema at {}",
                    node.location
                )),
                Step::Unledgered => {
                    self.report(&format!("unledgered anomaly at {}", node.location))
                }
                Step::Schema | Step::Property => {
                    let &(key, token) = node.properties.get(at).ok_or(INVALID)?;
                    let key = record::name(key)?;
                    if step == Step::Schema {
                        return Ok(i32::from(record::schema(&key)));
                    }
                    let slot =
                        address::property(node.slot, ledger::key(&wide(&key)), record::kind(token));
                    let location = format!("{}.{key}", node.location);
                    nodes.push(Node::new(token, location, slot));
                }
                Step::Array => node.children = materials::document_array(node.raw)?,
                Step::More => return Ok(i32::from(at < node.children.len())),
                Step::Element => {
                    let token = *node.children.get(at).ok_or(INVALID)?;
                    let slot = address::element(node.slot, record::kind(token));
                    let location = format!("{}[{index}]", node.location);
                    nodes.push(Node::new(token, location, slot));
                }
                Step::String => {
                    let value = materials::document_string(node.raw)?.ok_or(INVALID)?;
                    self.serialized(&value, &node.location, node.slot)?;
                }
                Step::Leave => {
                    nodes.pop();
                }
                _ => return Err(INVALID.into()),
            }
            Ok(1)
        };
        let result = ledger_walk(options, |step, index| match visit(step, index) {
            Ok(answer) => answer,
            Err(e) => {
                error = Some(e);
                -1
            }
        });
        if let Some(e) = error {
            return Err(e);
        }
        if result.is_err() || !nodes.is_empty() {
            return Err(INVALID.into());
        }
        Ok(())
    }
}
