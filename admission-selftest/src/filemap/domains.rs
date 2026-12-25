// Read the same validated domain vocabulary as the FILEMAP path reader.
use super::Result;
use std::collections::{HashMap, HashSet};
use yaml_rust2::parser::{Event, EventReceiver, Parser};

#[derive(Default)]
struct Events(Vec<Event>);

impl EventReceiver for Events {
    fn on_event(&mut self, event: Event) {
        self.0.push(event);
    }
}

pub(super) const DOMAIN_PATH: &str = "Meta/domains.yaml";
pub(super) type Domains = HashMap<String, String>;

enum YamlNode {
    Mapping(Vec<(YamlNode, YamlNode)>),
    Scalar(String),
    Sequence,
}

fn node(events: &mut std::vec::IntoIter<Event>, depth: usize) -> Result<YamlNode> {
    if depth > 128 {
        return Err("domain vocabulary nesting exceeds 128 levels.".into());
    }
    match events.next() {
        Some(Event::Scalar(value, ..)) => Ok(YamlNode::Scalar(value)),
        Some(Event::MappingStart(..)) => {
            let mut fields = Vec::new();
            while !matches!(events.as_slice().first(), Some(Event::MappingEnd)) {
                fields.push((node(events, depth + 1)?, node(events, depth + 1)?));
            }
            events.next();
            Ok(YamlNode::Mapping(fields))
        }
        Some(Event::SequenceStart(..)) => {
            while !matches!(events.as_slice().first(), Some(Event::SequenceEnd)) {
                node(events, depth + 1)?;
            }
            events.next();
            Ok(YamlNode::Sequence)
        }
        _ => Err("domain vocabulary must contain exactly one mapping document.".into()),
    }
}

fn scalar(value: YamlNode, location: &str) -> Result<String> {
    match value {
        YamlNode::Scalar(value) => Ok(value),
        _ => Err(format!("{location} must be a scalar.")),
    }
}

fn mapping(value: YamlNode, location: &str) -> Result<Vec<(String, YamlNode)>> {
    let YamlNode::Mapping(fields) = value else {
        return Err(format!("{location} must be a mapping."));
    };
    let mut names = HashSet::new();
    fields
        .into_iter()
        .map(|(key, value)| {
            let key = scalar(key, &format!("{location} key"))?;
            if key == "<<" {
                return Err(format!("YAML merge key is forbidden at {location}."));
            }
            if !names.insert(key.clone()) {
                return Err(format!("Duplicate key {key}"));
            }
            Ok((key, value))
        })
        .collect()
}

fn exact(fields: &[(String, YamlNode)], expected: &[&str], location: &str) -> Result<()> {
    let unknown: Vec<_> = fields
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|name| !expected.contains(name))
        .collect();
    let missing: Vec<_> = expected
        .iter()
        .copied()
        .filter(|expected| !fields.iter().any(|(name, _)| name == expected))
        .collect();
    if unknown.is_empty() && missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{location} has unknown keys [{}] or missing keys [{}].",
            unknown.join(", "),
            missing.join(", ")
        ))
    }
}

fn parse_domains(bytes: &[u8]) -> Result<(Domains, String)> {
    let text = std::str::from_utf8(bytes).map_err(|error| {
        let index = error.valid_up_to();
        let invalid = bytes[index..index + error.error_len().unwrap_or(bytes.len() - index)].iter()
            .map(|byte| format!("[{byte:02X}]")).collect::<String>();
        format!("Unable to translate bytes {invalid} at index {index} from specified code page to Unicode.")
    })?;
    let mut parser = Parser::new_from_str(text.trim_start_matches('\u{feff}'));
    let mut events = Events::default();
    parser
        .load(&mut events, true)
        .map_err(|error| match error.info() {
            "while parsing a node, did not find expected node content" => {
                "While parsing a node, did not find expected node content.".to_owned()
            }
            _ => error.to_string(),
        })?;
    for event in &events.0 {
        match event {
            Event::Alias(_) => return Err("YAML alias is forbidden in domains.yaml.".into()),
            Event::Scalar(_, _, anchor, tag)
            | Event::MappingStart(anchor, tag)
            | Event::SequenceStart(anchor, tag) => {
                if *anchor != 0 {
                    return Err("YAML anchor is forbidden in domains.yaml.".into());
                }
                if tag.as_ref().is_some_and(|tag| {
                    !matches!(
                        (tag.handle.as_str(), tag.suffix.as_str()),
                        ("!", "") | ("", "?")
                    )
                }) {
                    return Err("YAML custom tag is forbidden in domains.yaml.".into());
                }
            }
            _ => {}
        }
    }
    let mut events = events.0.into_iter();
    events.next(); // StreamStart
    let mut root = if matches!(events.next(), Some(Event::DocumentStart)) {
        let root = node(&mut events, 0)?;
        if matches!(events.as_slice(), [Event::DocumentEnd, Event::StreamEnd])
            && matches!(root, YamlNode::Mapping(_))
        {
            mapping(root, "domain vocabulary root")?
        } else {
            return Err("domain vocabulary must contain exactly one mapping document.".into());
        }
    } else {
        return Err("domain vocabulary must contain exactly one mapping document.".into());
    };
    exact(&root, &["domains"], "domain vocabulary root")?;

    let rows = mapping(root.pop().unwrap().1, "domains")?;
    let mut domains = Domains::new();
    let mut seen = HashSet::new();
    let mut definitions = Vec::new();
    for (name, fields) in rows {
        let location = format!("domain {name}");
        let fields = mapping(fields, &location)?;
        exact(&fields, &["stratum", "definition"], &location)?;
        let mut values: HashMap<_, _> = fields.into_iter().collect();
        let stratum = scalar(
            values.remove("stratum").unwrap(),
            &format!("{location} stratum"),
        )?;
        let definition = scalar(
            values.remove("definition").unwrap(),
            &format!("{location} definition"),
        )?;
        if !camel(name.strip_suffix('\n').unwrap_or(&name))
            || !is_stratum(&stratum)
            || definition.trim().is_empty()
        {
            return Err(format!("Invalid domain entry: {name}."));
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(format!("Duplicate or case-colliding domain: {name}."));
        }
        definitions.push((name.clone(), definition));
        domains.insert(name, stratum);
    }
    if domains.is_empty() {
        return Err("Domain vocabulary must not be empty.".into());
    }
    definitions.sort_by(|(a, _), (b, _)| super::ordinal(a, b));
    let mut canonical = String::from("domains:\n");
    for (name, definition) in definitions {
        if definition.trim() != definition
            || definition.contains(['\r', '\n', ':', '#'])
            || matches!(definition.as_str(), "null" | "~" | "[]")
        {
            return Err(format!(
                "Domain {name} definition is not a canonical plain scalar."
            ));
        }
        canonical.push_str(&format!(
            "  {name}:\n    stratum: {}\n    definition: {definition}\n",
            domains[&name]
        ));
    }
    Ok((domains, canonical))
}

fn camel(name: &str) -> bool {
    crate::policy::route_camel(name.as_bytes())
}
fn is_stratum(value: &str) -> bool {
    matches!(value, "S0" | "S1" | "S2" | "S3" | "S4")
}
pub(crate) fn read_domains() -> crate::Result<(Domains, String)> {
    let bytes = std::fs::read(DOMAIN_PATH)?;
    Ok(parse_domains(&bytes)?)
}

#[test]
fn domain_digest_uses_ordinal_rows_and_canonical_plain_fields() {
    let domain = "  Carrier:\n    stratum: S0\n    definition: Probe domain\n";
    let other = "  Later:\n    stratum: S1\n    definition: Second domain\n";
    let input = format!("domains:\n{other}{domain}");
    let (domains, canonical) = parse_domains(input.as_bytes()).unwrap();
    assert_eq!(domains["Carrier"], "S0");
    assert_eq!(canonical, format!("domains:\n{domain}{other}"));
    for invalid in [
        format!("domains:\n{domain}{domain}"),
        input.replace("Probe domain", "'Probe: domain'"),
        input.replace("S0", "S5"),
    ] {
        assert!(parse_domains(invalid.as_bytes()).is_err());
    }
}
