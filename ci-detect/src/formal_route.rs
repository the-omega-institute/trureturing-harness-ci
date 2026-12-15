use crate::{
    Result,
    policy::{self, Route},
};
use serde::Deserialize;
use std::io::{Read, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    domain: String,
    module: String,
    subdomain: Option<String>,
    stratum: Option<String>,
}

fn camel(value: &str) -> bool {
    // The managed reader's $ anchor permits a single final LF.
    policy::route_camel(value.strip_suffix('\n').unwrap_or(value).as_bytes())
}

fn coordinates(input: &Request) -> std::result::Result<Vec<&str>, &'static str> {
    let chain: Vec<_> = input.subdomain.iter().flat_map(|s| s.split('/')).collect();
    let domain = input.domain.as_str();
    match policy::formal_route(
        camel(&input.module),
        matches!(domain, "X_Assumptions" | "X_Certificates" | "X_Frontier"),
        input.subdomain.is_some(),
        chain.iter().all(|s| camel(s)),
        chain.first() == Some(&domain),
        chain.windows(2).any(|pair| pair[0] == pair[1]),
        input.stratum.is_some(),
    ) {
        Route::BadModule => Err("module must be CamelCase"),
        Route::SpecialChain => Err("special-zone route cannot have a subdomain"),
        Route::BadChain => Err("subdomain must be CamelCase"),
        Route::RepeatsDomain => Err("subdomain must differ from domain"),
        Route::RepeatsSegment => Err("subdomain segments must not repeat"),
        Route::Uncontrolled => Err("formal route requires a controlled domain"),
        Route::Special => Ok(vec![domain, &input.module]),
        Route::Ordinary => {
            let mut parts = vec![input.stratum.as_deref().unwrap(), domain];
            parts.extend(chain);
            parts.push(&input.module);
            Ok(parts)
        }
    }
}

// The formal plane of the #460 parser. Reparse the generated module path
// independently before comparing it with the selftest's expected route.
fn formal_path(gid: &str) -> Option<String> {
    let body = gid.strip_prefix("D5/")?;
    let parts: Vec<_> = body.split('/').collect();
    let [zone, buckets @ .., module] = parts.as_slice() else {
        return None;
    };
    let valid = policy::gid_formal_address(
        matches!(*zone, "S0" | "S1" | "S2" | "S3" | "S4"),
        matches!(*zone, "X_Assumptions" | "X_Certificates" | "X_Frontier"),
        policy::route_camel(module.as_bytes()),
        &buckets
            .iter()
            .map(|s| policy::route_camel(s.as_bytes()))
            .collect::<Vec<_>>(),
        &buckets
            .windows(2)
            .map(|pair| pair[0] == pair[1])
            .collect::<Vec<_>>(),
    );
    valid.then(|| format!("D5/{}.lean", parts.join("/")))
}

pub(crate) fn probe(stratum: Option<String>) -> Option<(String, String)> {
    let request = Request {
        domain: "Carrier".into(),
        module: "Probe".into(),
        subdomain: None,
        stratum,
    };
    let gid = format!("D5/{}", coordinates(&request).ok()?.join("/"));
    let path = formal_path(&gid)?;
    let inverse = path.strip_suffix(".lean")?;
    if !policy::selftest_bytes_equal(gid.as_bytes(), inverse.as_bytes())
        || formal_path(inverse)? != path
    {
        return None;
    }
    Some((gid, path))
}

pub fn run(input: impl Read, output: impl Write) -> Result<()> {
    let request: Request = serde_json::from_reader(input)?;
    match coordinates(&request) {
        Ok(parts) => serde_json::to_writer(output, &parts)?,
        Err(message) => serde_json::to_writer(output, message)?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_depends_on_the_loaded_domain_and_a_canonical_inverse() {
        assert_eq!(probe(None), None);
        for stratum in ["S0", "S1", "S4"] {
            let (gid, path) = probe(Some(stratum.into())).unwrap();
            assert_eq!(gid, format!("D5/{stratum}/Carrier/Probe"));
            assert_eq!(path, format!("{gid}.lean"));
            assert_eq!(
                policy::selftest_probe_matches(
                    gid.as_bytes(),
                    path.as_bytes(),
                    b"D5/S0/Carrier/Probe",
                    b"D5/S0/Carrier/Probe.lean"
                ),
                stratum == "S0"
            );
        }
        assert_eq!(formal_path("D5/S0/Carrier/Carrier/Probe"), None);
        assert_eq!(formal_path("D5/S0/Carrier/probe"), None);
        assert_eq!(formal_path("D5/S5/Carrier/Probe"), None);
    }

    #[test]
    fn real_registration_controls_the_formal_probe() {
        for stratum in ["S0", "S1", "S4"] {
            let request =
                serde_json::json!({"domain":"Carrier","module":"Probe","stratum":stratum});
            let mut result = Vec::new();
            run(request.to_string().as_bytes(), &mut result).unwrap();
            assert_eq!(
                serde_json::from_slice::<Vec<String>>(&result).unwrap(),
                [stratum, "Carrier", "Probe"]
            );
        }
        let mut request = Request {
            domain: "Carrier".into(),
            module: "Probe".into(),
            subdomain: None,
            stratum: None,
        };
        assert_eq!(
            coordinates(&request),
            Err("formal route requires a controlled domain")
        );
        request.stratum = Some("S0".into());
        request.subdomain = Some("Outer/Inner".into());
        assert_eq!(
            coordinates(&request).unwrap(),
            ["S0", "Carrier", "Outer", "Inner", "Probe"]
        );
        for (chain, message) in [
            ("Outer/bad", "subdomain must be CamelCase"),
            ("Carrier", "subdomain must differ from domain"),
            ("Outer/Outer", "subdomain segments must not repeat"),
        ] {
            request.subdomain = Some(chain.into());
            assert_eq!(coordinates(&request), Err(message));
        }
        request.domain = "X_Frontier".into();
        assert_eq!(
            coordinates(&request),
            Err("special-zone route cannot have a subdomain")
        );
        request.subdomain = None;
        assert_eq!(coordinates(&request).unwrap(), ["X_Frontier", "Probe"]);
        request.module = "bad".into();
        assert_eq!(coordinates(&request), Err("module must be CamelCase"));
    }
}
