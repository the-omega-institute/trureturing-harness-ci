//! RepositoryCanonicalizer.ValidateStructuredArtifacts for the full current
//! snapshot. The caller owns domains, FILEMAP and the unread-input pass.
use super::{
    CheckedScope, Result, Snapshot, ledger,
    manifest::{EvidenceProfile, Policy},
    reports::JsonSink,
};
use crate::{
    policy::{self, finding, source_manifest},
    source_entry::{materials, process, rules},
    tower,
};

mod yaml;

#[derive(Debug)]
enum Fault {
    Failure(String),
    Throw(String),
}

impl From<String> for Fault {
    fn from(message: String) -> Self {
        Self::Failure(message)
    }
}

type Check<T> = std::result::Result<T, Fault>;

impl CheckedScope {
    pub(super) fn canonicalize_current(&self) -> Result<super::Canonical> {
        use super::Canonical;
        let failed = |message| {
            Canonical::Failure(format!(
                "Repository canonicalization failed closed: {message}"
            ))
        };
        let snapshot = &self.inputs.current;
        if let Err(message) = self.policy.check_policy_bytes(snapshot) {
            return Ok(failed(message));
        }
        if let Some(message) = self.validate_structured()? {
            return Ok(Canonical::Failure(message));
        }
        match self.policy.snapshot_bytes(snapshot) {
            Ok(_) => Ok(Canonical::Accepted),
            Err(message) => Ok(failed(message)),
        }
    }

    /// None continues canonicalization. A returned failure preserves the
    /// completed rule output. A thrown error belongs to the outer CLI catch.
    pub(super) fn validate_structured(&self) -> Result<Option<String>> {
        match validate(&self.inputs.current, &self.policy) {
            Ok(()) => Ok(None),
            Err(Fault::Failure(message)) => Ok(Some(format!(
                "Repository canonicalization failed closed: {message}"
            ))),
            Err(Fault::Throw(message)) => Err(message),
        }
    }
}

fn profile(path: &str, policy: &Policy) -> Check<EvidenceProfile> {
    // Resolution checks both FILEMAP selectors and the GID round trip.
    // Only a resolved Evidence/D5/ path can supply the artifact kind.
    if rules::resolved(path, policy).map_err(Fault::Throw)?
        && let Some((_, kind)) = path.rsplit_once('.')
        && let Some(profile) = policy.evidence_profiles.get(kind)
    {
        return Ok(*profile);
    }
    Err(Fault::Failure(format!(
        "Evidence artifact {path} is outside the FILEMAP kind/selector whitelist."
    )))
}

fn validate(snapshot: &Snapshot, policy: &Policy) -> Check<()> {
    let mut paths: Vec<_> = snapshot
        .files
        .keys()
        .map(|path| (path, path.encode_utf16().collect::<Vec<_>>()))
        .collect();
    paths.sort_by(|a, b| finding::ordinal(&a.1, &b.1).cmp(&0));
    for (path, _) in paths {
        if !path.starts_with("Evidence/D5/") {
            continue;
        }
        let Some(file) = snapshot.files.get(path) else {
            continue;
        };
        let kind = profile(path, policy)?;
        if kind == EvidenceProfile::Opaque {
            continue;
        }
        let raw = file.bytes();
        let text = process::strict(raw)?;
        let first = write(kind, text)?;
        if !policy::report_bytes_equal(raw, &first) {
            return Err(Fault::Failure(format!(
                "Structured artifact {path} bytes are not canonical."
            )));
        }
        let canonical = process::strict(&first)?;
        let semantic = equivalent(kind, text, canonical)?;
        let second = write(kind, canonical)?;
        if !source_manifest::structured_fixed_point(&first, semantic, &second) {
            return Err(Fault::Failure(format!(
                "Structured artifact {path} canonical semantic/re-encode fixed point failed."
            )));
        }
    }
    Ok(())
}

struct Json(Vec<u8>);

impl JsonSink for Json {
    type Error = Fault;

    fn read_string(&self, token: &[u8]) -> Check<String> {
        // GetString and property.Name can throw InvalidOperationException
        // after successful JsonDocument parsing. Validate does not catch it.
        materials::evidence_string(token)
            .map_err(Fault::Throw)?
            .ok_or_else(|| Fault::Throw("invalid JSON string token".into()))
    }

    fn emit(&mut self, bytes: &[u8]) -> Check<()> {
        self.0.extend_from_slice(bytes);
        Ok(())
    }
}

fn write(kind: EvidenceProfile, text: &str) -> Check<Vec<u8>> {
    match kind {
        EvidenceProfile::Json => {
            let doc = materials::evidence_document(text)?;
            let mut output = Json(Vec::new());
            output.value(doc)?;
            output.0.push(b'\n');
            Ok(output.0)
        }
        EvidenceProfile::Yaml => Ok(yaml::write(&tower::yaml::parse_ledger(text)?)?),
        EvidenceProfile::Opaque => unreachable!("opaque evidence has no writer"),
    }
}

// Called only after the original UTF-8 and the first canonical encoding
// agree. JSON numbers are already in the exact canonical decimal domain.
fn equivalent(kind: EvidenceProfile, left: &str, right: &str) -> Result<bool> {
    fn element(kind: EvidenceProfile, text: &str) -> Result<serde_json::Value> {
        match kind {
            EvidenceProfile::Json => {
                serde_json::from_str(materials::evidence_document(text)?.get())
                    .map_err(|e| e.to_string())
            }
            EvidenceProfile::Yaml => {
                let value = tower::yaml::parse_ledger(text)?;
                ledger::yaml_depth(&value, 0)?;
                serde_json::to_value(value).map_err(|e| e.to_string())
            }
            EvidenceProfile::Opaque => unreachable!("opaque evidence has no semantic check"),
        }
    }
    Ok(element(kind, left)? == element(kind, right)?)
}
