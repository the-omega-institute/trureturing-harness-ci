//! Consume one expected Git or historical selector invocation from the repository's steps.json.
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, Read, Write},
    process::ExitCode,
};

fn bytes(step: &mut Value, field: &str) -> Vec<u8> {
    let Some(value) = step.get_mut(field) else {
        return Vec::new();
    };
    serde_json::from_value(value.take())
        .unwrap_or_else(|e| panic!("invalid steps.json[0].{field}: {e}"))
}

fn main() -> io::Result<ExitCode> {
    let args = json!(env::args().skip(1).collect::<Vec<_>>());
    let path = env::current_dir()?.join("steps.json");
    let data = fs::read(&path).unwrap_or_else(|e| panic!("git {args}: {}: {e}", path.display()));
    let mut steps: Vec<Value> = serde_json::from_slice(&data).expect("invalid steps.json");
    let Some((step, rest)) = steps.split_first_mut() else {
        panic!("unexpected git {args}: steps.json is exhausted");
    };
    if step["args"] != args {
        panic!("steps.json[0].args: expected {}, got {args}", step["args"]);
    }
    let input = bytes(step, "input");
    let mut actual = Vec::new();
    io::stdin().read_to_end(&mut actual)?;
    if input != actual {
        let pairs = input.iter().zip(&actual);
        let at = pairs.take_while(|(a, b)| a == b).count();
        panic!(
            "git {args}: stdin byte {at}: expected {:?} ({} bytes), got {:?} ({} bytes)",
            input.get(at),
            input.len(),
            actual.get(at),
            actual.len()
        );
    }
    if args[0] == "diff" && step["after"] == "refresh-index" {
        fs::write("mock-index", b"refreshed")?;
    }
    if args == json!(["protected-delta-inputs"]) {
        match step["after"].as_str() {
            None => {}
            Some("stamp") => {
                fs::create_dir_all("tools")?;
                fs::write("tools/.release-sha256", b"late stamp\n")?;
            }
            Some("policy") => fs::write("Meta/FILEMAP.toml", bytes(step, "original"))?,
            Some(name) => panic!("unknown post-selection change {name}"),
        }
    }
    let stdout = bytes(step, "stdout");
    let stderr = bytes(step, "stderr");
    let code = step.get_mut("code").map_or(0u8, |value| {
        serde_json::from_value(value.take()).expect("invalid steps.json[0].code")
    });
    fs::write(path, serde_json::to_vec(rest)?).expect("cannot rewrite steps.json");
    io::stdout().write_all(&stdout)?;
    io::stdout().flush()?;
    io::stderr().write_all(&stderr)?;
    Ok(ExitCode::from(code))
}
