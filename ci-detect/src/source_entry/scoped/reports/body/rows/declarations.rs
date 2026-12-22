use super::{Fields, ReportScope, Result, gid, policy, sha256_hex, utility};

// Keep the material address, not a copy of the material. Identity checks
// and any late reads use the archive belonging to this report.
#[derive(Debug)]
pub struct Declaration {
    pub name_key: String,
    pub name: String,
    pub kind: String,
    pub type_sha256: String,
    pub statement_id: String,
    pub axioms: Vec<String>,
    pub include_in_statement: bool,
}

#[derive(Debug)]
pub struct Refutation {
    pub claim: String,
    pub result: String,
    pub is_closed_negation: bool,
}

pub(super) fn read(module: &Fields<'_>) -> Result<Vec<Declaration>> {
    let mut rows: Vec<Declaration> = Vec::new();
    for token in module.array("declarations")? {
        let d = Fields::read(
            token,
            "raw Lean declaration",
            &[
                "axioms",
                "include_in_statement",
                "kind",
                "name",
                "name_key",
                "statement_id",
                "type_sha256",
            ],
            &[],
        )?;
        let name_key = d.text("name_key")?;
        super::ordered(
            rows.last().map(|r| r.name_key.as_str()),
            &name_key,
            "declarations",
        )?;
        let type_sha256 = d.text("type_sha256")?;
        let statement_id = d.text("statement_id")?;
        for value in [&type_sha256, &statement_id] {
            if !policy::lean_closure::address(&value.encode_utf16().collect::<Vec<_>>()) {
                return Err(
                    "Raw Lean declaration statement addresses must be canonical SHA-256 values."
                        .into(),
                );
            }
        }
        rows.push(Declaration {
            name_key,
            type_sha256,
            statement_id,
            name: d.text("name")?,
            kind: d.text("kind")?,
            axioms: d.sorted("axioms")?,
            include_in_statement: d.boolean("include_in_statement")?,
        });
    }
    Ok(rows)
}

pub(super) fn refutation(
    module: &Fields<'_>,
    source: &str,
    path: &str,
    scope: &ReportScope<'_>,
) -> Result<Option<Refutation>> {
    let token = match module.0.get("utility_refutation").copied() {
        None | Some(b"null") => return Ok(None),
        Some(v) => v,
    };
    let r = Fields::read(
        token,
        "utility refutation evidence",
        &[
            "claim_gid",
            "claim_source_path",
            "claim_source_sha256",
            "result_gid",
            "is_closed_negation",
        ],
        &[],
    )?;
    let claim = r.text("claim_gid")?;
    let result = r.text("result_gid")?;
    let is_closed_negation = r.boolean("is_closed_negation")?;
    if utility::refutation(source) != Some((&claim, &result)) {
        return Err(format!(
            "Utility refutation evidence does not bind the current header: {path}."
        ));
    }
    let (file, bytes) = gid::utility_declaration_path(&claim)
        .and_then(|file| scope.source(&file).map(|bytes| (file, bytes)))
        .ok_or_else(|| format!("Refutation claim source is unavailable: {claim}."))?;
    if r.text("claim_source_path")? != file
        || r.text("claim_source_sha256")? != format!("sha256:{}", sha256_hex(bytes))
    {
        return Err(format!(
            "Utility refutation evidence does not bind the current claim source: {file}."
        ));
    }
    Ok(Some(Refutation {
        claim,
        result,
        is_closed_negation,
    }))
}
