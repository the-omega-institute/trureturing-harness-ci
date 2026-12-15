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
