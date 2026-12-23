//! The producer owns wire bytes. Do not infer registration from unit names.
use super::{
    Result, invalid, module_name,
    source::{self, Binding},
    wire::{self, Json, Key},
};
use crate::policy::{
    self,
    template_binding::{self, Emission},
};
use serde::Serialize;
use std::collections::HashSet;

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Escape {
    name: String,
    type_identity: String,
    object_identity: String,
}
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Continues {
    kind: String,
    declaration_name: Option<String>,
    statement_identity: Option<String>,
    chain_name: Option<String>,
}

fn escape(v: Json<'_>) -> Result<Option<Escape>> {
    if v.0 == b"null" {
        return Ok(None);
    }
    v.fields(&["name", "type_identity", "object_identity"])?;
    Ok(Some(Escape {
        name: v.name("name")?,
        type_identity: v.hash("type_identity")?,
        object_identity: v.hash("object_identity")?,
    }))
}
fn continuation(v: Json<'_>) -> Result<Option<Continues>> {
    if v.0 == b"null" {
        return Ok(None);
    }
    v.fields(&[
        "kind",
        "declaration_name",
        "statement_identity",
        "chain_name",
    ])?;
    let kind = v.string("kind")?;
    let declaration_name = v.optional("declaration_name")?;
    let statement_identity = v.optional("statement_identity")?;
    let chain_name = v.optional("chain_name")?;
    match (
        kind.as_str(),
        &declaration_name,
        &statement_identity,
        &chain_name,
    ) {
        ("open", None, None, None) => (),
        ("open", ..) => return invalid("open residual cannot carry a certificate"),
        ("witness" | "empty", Some(d), Some(s), Some(c)) => {
            wire::name(d.clone())?;
            wire::hash(s.clone())?;
            wire::name(c.clone())?;
        }
        _ => return invalid("invalid residual certificate"),
    }
    Ok(Some(Continues {
        kind,
        declaration_name,
        statement_identity,
        chain_name,
    }))
}

pub(super) struct Dependency {
    pub name: String,
    pub owner: String,
    pub ty: String,
    pub body: String,
}
fn dependencies(
    cert: Json<'_>,
    field: &str,
    realization: &str,
    owners: &mut HashSet<String>,
) -> Result<Vec<Dependency>> {
    let mut names = HashSet::new();
    let mut rows = Vec::new();
    for input in cert.array(field)? {
        input.fields(&["name", "owner", "type_identity", "body_identity"])?;
        let name = input.string("name")?;
        let owner = input.name("owner")?;
        if name == realization {
            owners.insert(owner.clone());
        } else {
            wire::name(name.clone())?;
        }
        let ty = input.hash("type_identity")?;
        let Some(body) = input.get("body_identity")?.text()? else {
            return invalid("body identity required");
        };
        if !body.is_empty() {
            wire::hash(body.clone())?;
        }
        if !names.insert(name.clone()) {
            return invalid("duplicate dependency");
        }
        rows.push(Dependency {
            name,
            owner,
            ty,
            body,
        });
    }
    Ok(rows)
}

pub(super) struct Record {
    pub key: Key,
    pub registration: String,
    pub unit: String,
    pub realization: String,
    pub owners: HashSet<String>,
    pub binding: Option<Binding>,
    pub statement: String,
    from: Option<Escape>,
    continues: Option<Continues>,
    bridge: String,
    diagnostic: Option<String>,
    emission: Emission,
}

impl Record {
    pub fn validated(&self) -> bool {
        self.emission == Emission::Declared
    }

    pub fn message(&self, key: &str) -> Result<String> {
        match self.emission {
            Emission::Undeclared => Ok(format!("DTR-Undeclared {key}")),
            Emission::Evidence => Ok(format!(
                "DTR-Evidence {}",
                self.diagnostic
                    .as_deref()
                    .unwrap_or("selected occurrence lacks a source-bound certificate")
            )),
            Emission::Declared => Ok(format!(
                "DTR-Declared {key} escape_from={} escape_continues={} bridge_kind={}",
                wire::encode(&self.from)?,
                wire::encode(&self.continues)?,
                self.bridge
            )),
        }
    }
    pub fn read(value: Json<'_>, producer: &str, seen: &mut HashSet<Key>) -> Result<Self> {
        value.fields(&[
            "key",
            "registration_source_path",
            "statement_identity",
            "binding_source_path",
            "state",
            "diagnostic",
            "certificate",
            "unit_name",
            "realization_name",
            "escape_from",
            "escape_continues",
            "bridge_kind",
        ])?;
        let key = Key::read(value.get("key")?)?;
        if !seen.insert(key.clone()) {
            return invalid("duplicate binding record");
        }
        let registration = value.string("registration_source_path")?;
        let unit = value.string("unit_name")?;
        let realization = value.string("realization_name")?;
        if !policy::repository_path(&super::wide(&registration)) {
            return Err("Invalid repository path. (Parameter 'value')".into());
        }
        if key.registration_module != module_name(&registration) {
            return invalid("registration module/source owner differs");
        }
        let statement = value.hash("statement_identity")?;
        let owner = value.optional("binding_source_path")?;
        let diagnostic = value.optional("diagnostic")?;
        let from = escape(value.get("escape_from")?)?;
        let continues = continuation(value.get("escape_continues")?)?;
        let bridge = value.string("bridge_kind")?;
        if !matches!(bridge.as_str(), "legacy" | "forward" | "source-equivalence") {
            return invalid("unknown bridge_kind");
        }
        let cert = value.get("certificate")?;
        let state = value.string("state")?;
        if !matches!(
            state.as_str(),
            "undeclared" | "declared_unresolved" | "declared_validated"
        ) {
            return invalid("unknown binding result");
        }
        let mut owners = HashSet::new();
        let mut binding = None;
        if state == "declared_validated" {
            let mut fields = vec![
                "key",
                "evidence_ref",
                "plan_identity",
                "descriptor_identity",
                "actual_identity",
                "argument_inputs",
                "extraction_inputs",
            ];
            if bridge == "source-equivalence" {
                fields.push("source_binding");
            }
            cert.fields(&fields)?;
            if Key::read(cert.get("key")?)? != key || diagnostic.is_some() {
                return invalid("copied certificate or contradictory result");
            }
            cert.hash("evidence_ref")?;
            cert.hash("plan_identity")?;
            cert.hash("descriptor_identity")?;
            let actual = cert.hash("actual_identity")?;
            dependencies(cert, "argument_inputs", &realization, &mut owners)?;
            let extraction = dependencies(cert, "extraction_inputs", &realization, &mut owners)?;
            if bridge == "source-equivalence" {
                binding = Some(source::read(
                    cert.get("source_binding")?,
                    &key,
                    &statement,
                    &realization,
                    &extraction,
                )?);
                if !from.as_ref().is_some_and(|v| {
                    v.name == key.theorem
                        && v.type_identity == statement
                        && v.object_identity == actual
                }) || !continues.as_ref().is_some_and(|v| v.kind == "open")
                {
                    return invalid("source slots differ from binding");
                }
            }
        } else if cert.0 != b"null" {
            return invalid("unresolved/undeclared cannot carry a certificate");
        }
        if state == "undeclared" {
            if owner.is_some() || diagnostic.as_ref() != Some(&key.missing()) {
                return invalid("undeclared declaration/diagnostic mismatch");
            }
            if registration != producer {
                return invalid("undeclared record has wrong producer owner");
            }
        } else if owner.as_deref() != Some(producer)
            || state == "declared_unresolved" && diagnostic.is_none()
        {
            return invalid("binding owner/diagnostic is missing or wrong");
        }
        let emission = template_binding::emission(
            from.is_some() && continues.is_some(),
            state == "undeclared",
            state == "declared_validated",
            cert.0 != b"null",
        );
        Ok(Self {
            key,
            registration,
            unit,
            realization,
            owners,
            binding,
            statement,
            from,
            continues,
            bridge,
            diagnostic,
            emission,
        })
    }
}
