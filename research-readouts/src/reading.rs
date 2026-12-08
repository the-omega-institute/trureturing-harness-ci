use crate::github::{blocks, carrier, citation, comment_url, unit_url};
use crate::input::{Result, error, event, fields, probability, text, time};
use crate::policy::{mode, timely_answer};
use num_bigint::BigInt;
use num_rational::BigRational;
use num_traits::Zero;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

struct Forecast {
    seat: String,
    family: String,
    probability: BigRational,
}

struct Registration {
    event: Value,
    registered_at: Value,
    start: i64,
    deadline: i64,
    threshold: BigRational,
    forecasts: Vec<Forecast>,
}
impl Registration {
    fn read(record: &Value, carrier: &Value) -> Result<Self> {
        fields(
            record,
            &[
                "event",
                "deadline",
                "scoring_rule",
                "surprise_threshold",
                "predictions",
            ],
            "preregistration",
        )?;
        event(&record["event"])?;
        let registered_at = carrier["created_at"].clone();
        let start = time(&registered_at)?;
        let deadline = time(&record["deadline"])?;
        if registered_at != carrier["updated_at"] {
            return Err(error("EDITED_PREREGISTRATION", &carrier["html_url"]));
        }
        if start >= deadline {
            return Err(error("DEADLINE", &record["deadline"]));
        }
        let rule = &record["scoring_rule"];
        fields(rule, &["name", "version"], "scoring_rule")?;
        if rule["name"] != "binary-brier" || rule["version"].as_i64() != Some(1) {
            return Err(error(
                "SCORING_RULE",
                "only binary-brier version 1 is supported",
            ));
        }
        let threshold = probability(&record["surprise_threshold"], "INVALID_THRESHOLD")?;
        let mut seats = BTreeSet::new();
        let mut forecasts = Vec::new();
        for prediction in record["predictions"]
            .as_array()
            .ok_or_else(|| error("FIELDS", "predictions must be a list"))?
        {
            fields(
                prediction,
                &["seat", "model_family", "event", "probability"],
                "prediction",
            )?;
            let seat = text(&prediction["seat"], "prediction.seat")?.to_owned();
            let family = text(&prediction["model_family"], "prediction.model_family")?.to_owned();
            if !seats.insert(seat.clone()) {
                return Err(error("DUPLICATE_SEAT", seat));
            }
            event(&prediction["event"])?;
            if prediction["event"] != record["event"] {
                return Err(error("EVENT_MISMATCH", seat));
            }
            forecasts.push(Forecast {
                seat,
                family,
                probability: probability(&prediction["probability"], "INVALID_PROBABILITY")?,
            });
        }
        forecasts.sort_by(|a, b| a.seat.cmp(&b.seat));
        Ok(Self {
            event: record["event"].clone(),
            registered_at,
            start,
            deadline,
            threshold,
            forecasts,
        })
    }
}

struct Terminal {
    event: Value,
    started: i64,
    settled: Option<i64>,
    outcome: Option<bool>,
    shape: Option<bool>,
}
impl Terminal {
    fn read(record: &Value, carrier: &Value, sources: &BTreeMap<&str, &Value>) -> Result<Self> {
        if carrier["created_at"] != carrier["updated_at"] {
            return Err(error("EDITED_TERMINAL", &carrier["html_url"]));
        }
        fields(
            record,
            &[
                "event",
                "execution_started_at",
                "status",
                "settled_at",
                "evidence",
                "shape_evidence",
            ],
            "terminal",
        )?;
        event(&record["event"])?;
        let started = time(&record["execution_started_at"])?;
        let published = time(&carrier["created_at"])?;
        if started > published {
            return Err(error("EXECUTION_TIME", &carrier["html_url"]));
        }
        let outcome = match record["status"].as_str() {
            Some("proved") => Some(true),
            Some("refuted") => Some(false),
            Some("unresolved" | "invalid") => None,
            _ => return Err(error("TERMINAL_STATUS", &record["status"])),
        };
        citation(&record["evidence"], sources)?;
        let mut settled = None;
        let mut shape = None;
        if outcome.is_some() {
            let t = time(&record["settled_at"])?;
            if !(started..=published).contains(&t) {
                return Err(error("SETTLEMENT_TIME", &carrier["html_url"]));
            }
            settled = Some(t);
            if !record["shape_evidence"].is_null() {
                shape = Some(match citation(&record["shape_evidence"], sources)? {
                    "proof_shape: content" => true,
                    "proof_shape: bind-only" => false,
                    _ => {
                        return Err(error(
                            "SHAPE_EVIDENCE",
                            "cite exactly one existing proof_shape line",
                        ));
                    }
                });
            }
        } else if !record["settled_at"].is_null() || !record["shape_evidence"].is_null() {
            return Err(error(
                "UNSETTLED_EVIDENCE",
                "an unresolved/invalid attempt cannot claim settled content",
            ));
        }
        Ok(Self {
            event: record["event"].clone(),
            started,
            settled,
            outcome,
            shape,
        })
    }
}

fn read_unit(item: &Value, sources: &BTreeMap<&str, &Value>, as_of: i64) -> Result<Value> {
    let issue = &item["issue"];
    let url = carrier(issue, as_of)?;
    if !unit_url(url) || issue.get("pull_request").is_some() {
        return Err(error("ISSUE_IDENTITY", url));
    }
    let comments = item["comments"].as_array().ok_or_else(|| {
        error(
            "FIELDS",
            "comments must contain all REST issue comment pages",
        )
    })?;
    let mut records = BTreeMap::new();
    for (index, source) in std::iter::once(issue).chain(comments.iter()).enumerate() {
        let id = carrier(source, as_of)?;
        if index > 0 && !comment_url(url, id) {
            return Err(error("COMMENT_IDENTITY", id));
        }
        for (kind, value) in blocks(source)? {
            if kind == "prereg" && index == 0 {
                return Err(error("PREREG_CARRIER", "use an unchanged issue comment"));
            }
            if records.insert(kind.clone(), (value, source)).is_some() {
                return Err(error("DUPLICATE_BLOCK", format!("{kind} in {url}")));
            }
        }
    }
    let terminal = records
        .get("terminal")
        .map(|(value, source)| Terminal::read(value, source, sources))
        .transpose()?;
    let mut reading = json!({"issue":url,"event":null,"x":null,"y":null,"z":null,"mode":null,
        "aggregate_probability":null,"surprise":null,"scores":[],"model_families":[],
        "registered_at":null,"score_status":"missing-preregistration","evidence_status":"missing-preregistration"});
    let Some((value, source)) = records.get("prereg") else {
        return Ok(reading);
    };
    let reg = Registration::read(value, source)?;
    reading["event"] = reg.event.clone();
    reading["registered_at"] = reg.registered_at;
    reading["evidence_status"] = json!("missing-terminal");
    reading["model_families"] = json!(
        reg.forecasts
            .iter()
            .map(|f| &f.family)
            .collect::<BTreeSet<_>>()
    );
    let mut answer = None;
    let mut x = Some(false);
    if let Some(t) = terminal {
        if t.event != reg.event {
            return Err(error("EVENT_MISMATCH", format!("terminal in {url}")));
        }
        if reg.start > t.started {
            return Err(error("POSTHOC_PREDICTION", url));
        }
        if t.started >= reg.deadline {
            return Err(error("EXECUTION_TIME", url));
        }
        reading["evidence_status"] = json!("referenced");
        answer = timely_answer(t.outcome, t.settled, reg.deadline);
        if answer.is_some() {
            x = t.shape;
            if x.is_none() {
                reading["evidence_status"] = json!("missing-shape");
            }
        }
    }
    if answer.is_none() && as_of < reg.deadline {
        return Err(error("BEFORE_DEADLINE", url));
    }
    let z = answer.is_none();
    reading["z"] = json!(u8::from(z));
    reading["x"] = json!(x.map(u8::from));
    if reg.forecasts.is_empty() {
        reading["score_status"] = json!("missing-predictions");
        return Ok(reading);
    }
    let n = BigInt::from(reg.forecasts.len());
    let p: BigRational = reg.forecasts.iter().map(|f| &f.probability).sum();
    reading["aggregate_probability"] = json!((p / &n).to_string());
    let mut y = false;
    if let Some(answer) = answer {
        let observed = BigRational::from_integer(BigInt::from(u8::from(answer)));
        let mut scores = Vec::new();
        let mut total = BigRational::zero();
        for f in reg.forecasts {
            let distance = f.probability - &observed;
            let score = &distance * &distance;
            scores.push(json!({"seat":f.seat,"model_family":f.family,"brier":score.to_string()}));
            total += score;
        }
        let surprise = total / n;
        y = surprise >= reg.threshold;
        reading["surprise"] = json!(surprise.to_string());
        reading["scores"] = json!(scores);
        reading["score_status"] = json!("scored");
    } else {
        reading["score_status"] = json!("unsettled");
    }
    reading["y"] = json!(u8::from(y));
    reading["mode"] = json!(mode(x, y, z).map(|k| format!("p{k}")));
    Ok(reading)
}

fn ratio(n: usize, d: usize) -> Option<String> {
    (d > 0).then(|| BigRational::new(n.into(), d.into()).to_string())
}

pub fn recompute(batch: &Value, cutoff: &str) -> Result<Value> {
    fields(batch, &["issues", "evidence"], "batch")?;
    let now = time(&json!(cutoff))?;
    let array_error = || error("FIELDS", "issues and evidence must be arrays");
    let issues = batch["issues"].as_array().ok_or_else(array_error)?;
    let evidence = batch["evidence"].as_array().ok_or_else(array_error)?;
    let mut all: Vec<_> = evidence.iter().collect();
    for item in issues {
        fields(item, &["issue", "comments"], "issue snapshot")?;
        all.push(&item["issue"]);
        all.extend(
            item["comments"]
                .as_array()
                .ok_or_else(|| error("FIELDS", "comments must be an array"))?,
        );
    }
    let mut sources = BTreeMap::new();
    for source in all {
        let url = carrier(source, now)?;
        if sources.insert(url, source).is_some_and(|old| old != source) {
            return Err(error("CONFLICTING_SOURCE", url));
        }
    }
    let mut seen = BTreeSet::new();
    let mut units = Vec::new();
    for item in issues {
        let url = text(&item["issue"]["html_url"], "html_url")?;
        if !seen.insert(url) {
            return Err(error("DUPLICATE_UNIT", url));
        }
        units.push(read_unit(item, &sources, now)?);
    }
    units.sort_by(|a, b| a["issue"].as_str().cmp(&b["issue"].as_str()));
    let mut counts: BTreeMap<_, usize> = ["p0", "p2", "p5", "p25", "p3"]
        .into_iter()
        .map(|k| (k, 0))
        .collect();
    for r in &units {
        if let Some(m) = r["mode"].as_str() {
            *counts.get_mut(m).expect("verified mode") += 1;
        }
    }
    let scored = units
        .iter()
        .filter(|r| r["score_status"] == "scored")
        .count();
    let total = units.len();
    let complete = counts.values().sum();
    Ok(
        json!({"format":"research-readouts-v1","as_of":cutoff,"units":units,"batch":{
        "unit_count":total,"scored_units":scored,"mode_denominator":complete,"five_counts":counts,
        "score_coverage":ratio(scored,total),"mode_coverage":ratio(complete,total),
        "X":ratio(counts["p2"]+counts["p25"],complete),"Y":ratio(counts["p5"]+counts["p25"],complete),
        "Z":ratio(counts["p3"],complete),"missing_counts":{
            "prediction_units":units.iter().filter(|u|u["aggregate_probability"].is_null()).count(),
            "answer_units":units.iter().filter(|u|u["z"]!=0).count(),
            "shape_units":units.iter().filter(|u|u["x"].is_null()).count(),"mode_units":total-complete
        }}}),
    )
}
