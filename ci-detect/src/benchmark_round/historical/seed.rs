//! Historical seed writes are deliberately incremental. Failure leaves the
//! same prefix as the original benchmark, including a partial scenario.
use super::super::{
    REPORT, digest, digest_bytes,
    inputs::{BUILD, STATE, SUFFIXES},
};
use super::{
    Archive, BTreeMap, Command, Path, PathBuf, Result, Scope, Value, decode, env, execute,
    file_error, fs, io, json, pinned, policy, quote, require, write_file,
};
use serde::Serialize;
use serde_json::{json, value::to_raw_value};

pub(super) fn read(path: &Path) -> Result<Value> {
    decode(&fs::read(path).map_err(|e| file_error(path, e))?)
}

pub(super) fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    write_file(path, json::historical_line(&to_raw_value(value)?)?)
}

fn mkdir(path: &Path) -> Result<()> {
    Ok(fs::create_dir(path).map_err(|e| file_error(path, e))?)
}

pub(super) fn sha(path: &Path) -> Result<String> {
    digest(path).map_err(|e| match e.downcast::<io::Error>() {
        Ok(error) => file_error(path, *error).into(),
        Err(other) => other,
    })
}

pub(super) fn field<'a>(value: &'a Value, key: &str) -> Result<&'a Value> {
    value
        .get(key)
        .ok_or_else(|| format!("KeyError: {}", quote(key)).into())
}

fn module_name(row: &Value) -> Result<&str> {
    field(row, "module")?
        .as_str()
        .ok_or_else(|| "expected module name".into())
}

fn rows<'a>(value: &'a Value, key: &str) -> Result<&'a [Value]> {
    Ok(field(value, key)?.as_array().ok_or("expected array")?)
}

pub(super) fn members<'a>(scope: &Scope, selection: &'a Value) -> Result<Vec<&'a str>> {
    let mut names = rows(selection, "modules")?
        .iter()
        .map(module_name)
        .collect::<Result<Vec<_>>>()?;
    names.sort_unstable();
    let unique = !names.windows(2).any(|pair| pair[0] == pair[1]);
    let matches = digest_bytes((names.join("\n") + "\n").as_bytes()) == scope.members;
    require(
        policy::historical_members(scope.size, names.len(), unique, matches),
        "ValueError: membership differs from historical current job",
    )?;
    Ok(names)
}

pub(super) fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

fn cold(names: &[&str], work: &Value) -> Result<()> {
    let mut extracted = rows(work, "extracted_module_names")?
        .iter()
        .map(Value::as_str)
        .collect::<Vec<_>>();
    extracted.sort_unstable();
    let matches = extracted.into_iter().eq(names.iter().copied().map(Some));
    let compiled = matches && truthy(field(work, "compiled_modules")?);
    require(
        policy::historical_cold(matches, compiled),
        "ValueError: Lake reference was not cold",
    )
}

fn omissions<'a>(
    scope: &Scope,
    names: &[&'a str],
    origins: &Value,
    expected: &Value,
) -> Result<Vec<&'a str>> {
    let fields = expected.as_object().ok_or("expected production origin")?;
    // Check every module's origin before reading any input_projection.
    for name in names {
        let row = field(origins, name)?;
        for (key, value) in fields {
            require(
                field(row, key)? == value,
                format!(
                    "ValueError: reference provenance differs from compiled producer for {name}"
                ),
            )?;
        }
    }
    let count = policy::omission_count(scope.size).ok_or("unknown benchmark scope")?;
    let mut seen = [0usize; 2];
    let mut omitted = Vec::new();
    for &name in names {
        let projection = field(field(origins, name)?, "input_projection")?;
        let typed = truthy(field(projection, "inputs")?);
        let earlier = &mut seen[usize::from(typed)];
        if policy::historical_omission(typed, *earlier, count) {
            omitted.push(name);
        }
        *earlier += 1;
    }
    require(
        seen[0] > 0 && seen[1] > 0,
        "ValueError: fixed omissions require typed and ordinary modules",
    )?;
    Ok(omitted)
}

fn compiler_files(
    root: &Path,
    builds: &BTreeMap<String, PathBuf>,
    selection: &Value,
) -> Result<BTreeMap<PathBuf, String>> {
    let mut files = BTreeMap::new();
    for dep in rows(selection, "dependencies")? {
        let name = module_name(dep)?;
        let build = builds
            .get(name)
            .ok_or_else(|| format!("KeyError: {}", quote(name)))?;
        // PurePosixPath drops the root package's "." component even in
        // serialized paths. Do not canonicalize through filesystem symlinks.
        let path = root
            .join(BUILD)
            .join(if build == Path::new(".") {
                Path::new("")
            } else {
                build
            })
            .join("lib/lean")
            .join(name.replace('.', "/"))
            .with_extension("olean");
        require(
            path.is_file(),
            format!("ValueError: missing compiler input {}", path.display()),
        )?;
        for extension in ["olean", "olean.private", "olean.server"] {
            let part = path.with_extension(extension);
            if part.exists() {
                files.insert(part.strip_prefix(root)?.to_owned(), sha(&part)?);
            }
        }
    }
    Ok(files)
}

pub(super) fn clear_state(state: &Path, archive: &mut Archive) -> Result<()> {
    for name in ["modules", "judge-inputs", "inputs", "report-candidates"] {
        let path = state.join(name);
        if path.exists() {
            archive.call::<()>("rmtree", path)?;
        }
    }
    for name in ["module-inputs.json", "report-format"] {
        let path = state.join(name);
        match fs::remove_file(&path) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(file_error(&path, e).into()),
        }
    }
    Ok(())
}

fn produce(area: &Path, output: &Path, state: &Path, archive: &mut Archive) -> Result<()> {
    clear_state(state, archive)?;
    mkdir(output)?;
    make_report(area, output, true)
}

pub(super) fn make_report(area: &Path, output: &Path, lake_reference: bool) -> Result<()> {
    let path = area.join("targets");
    let targets = fs::read_to_string(&path).map_err(|e| file_error(&path, e))?;
    let mut make = Command::new("make");
    if lake_reference {
        make.env("STRATALINT_SCOPED_REPORT_DRIVER", "lake");
    }
    execute(
        make.arg("lean-report-scoped")
            .arg(format!("LEAN_TARGETS={}", targets.trim()))
            .env("LEAN_REPORT", output.join(REPORT))
            .env("STRATALINT_LEAN_REPORT_LOG_DIR", output.join("logs")),
        false,
    )?;
    Ok(())
}

pub(super) const MODULE_PARTS: [&str; 3] = [".zip", ".zip.hash", ".zip.trace"];

fn local(area: &Path, state: &Path, names: &[&str], archive: &mut Archive) -> Result<()> {
    let local = area.join("local");
    mkdir(&local)?;
    let mut copies = Vec::new();
    for name in names {
        for suffix in MODULE_PARTS {
            let file = format!("{name}{suffix}");
            copies.push((state.join("modules").join(&file), local.join(file)));
        }
    }
    archive.call::<()>("copy2", copies)?;
    for directory in ["judge-inputs", "report-candidates"] {
        let from = state.join(directory);
        if from.is_dir() {
            archive.call::<String>("copytree", (from, local.join(directory)))?;
        }
    }
    Ok(())
}

fn pack(area: &Path, scenario: &str, members: &[&str], archive: &mut Archive) -> Result<()> {
    let dir = area.join(scenario);
    mkdir(&dir)?;
    let (schema, descriptor, keys): (Value, Value, BTreeMap<String, Value>) =
        archive.call("pack_shard", (members, dir.join("report.tar.gz")))?;
    let targets = keys
        .into_iter()
        .map(|(name, key)| (name, json!({"key": key, "shard": "scope"})))
        .collect::<BTreeMap<_, _>>();
    let index = dir.join("index.json");
    save(
        &index,
        &json!({"schema": schema, "kind": "report", "shards": {"scope": descriptor}, "targets": targets}),
    )?;
    write_file(&area.join(format!("{scenario}.sha256")), sha(&index)?)
}

pub(in super::super) fn seed(area: &Path, scope: &Scope, archive: &mut Archive) -> Result<()> {
    pinned(scope)?;
    let root = env::current_dir()?;
    let state = root.join(STATE);
    let output = area.join("reference");
    produce(area, &output, &state, archive)?;
    let selection = read(&output.join("logs/selected-modules.json"))?;
    let names = members(scope, &selection)?;
    cold(&names, &read(&output.join("logs/work.json"))?)?;
    let provenance = read(&output.join(format!("{REPORT}.provenance.json")))?;
    let origins = field(&provenance, "module_origins")?;
    let expected = archive.call(
        "production_origin",
        state.join("producer/bin/reportInspector"),
    )?;
    let omitted = omissions(scope, &names, origins, &expected)?;

    let builds = archive.call("checkout_targets", &names)?;
    save(
        &area.join("compiled.json"),
        &compiler_files(&root, &builds, &selection)?,
    )?;
    let mut semantic = origins.clone();
    for row in semantic
        .as_object_mut()
        .ok_or("expected origins")?
        .values_mut()
    {
        row.as_object_mut()
            .ok_or("expected module origin")?
            .retain(|key, _| expected.get(key).is_none());
    }
    let mut outputs = BTreeMap::new();
    for suffix in SUFFIXES {
        outputs.insert(suffix, sha(&output.join(format!("{REPORT}{suffix}")))?);
    }
    save(
        &area.join("reference.json"),
        &json!({
            "outputs": outputs, "omitted": omitted, "names": names,
            "semantic_origins_sha256": json::semantic_digest(&to_raw_value(&semantic)?)?,
            "source_inputs_sha256": json::semantic_digest(&to_raw_value(field(&provenance,"inputs")?)?)?,
            "production_origin": expected,
        }),
    )?;
    local(area, &state, &names, archive)?;
    pack(area, "remote", &names, archive)?;
    let partial = names
        .into_iter()
        .filter(|name| omitted.binary_search(name).is_err())
        .collect::<Vec<_>>();
    pack(area, "partial", &partial, archive)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historical_selection_checks_size_uniqueness_and_fingerprint() -> Result<()> {
        let scope = Scope::select(218)?;
        let mut rows = (0..218)
            .map(|n| json!({"module": format!("M{n}")}))
            .collect::<Vec<_>>();
        assert!(members(&scope, &json!({"modules":rows})).is_err());
        rows[0] = rows[1].clone();
        assert!(members(&scope, &json!({"modules":rows})).is_err());
        assert!(!policy::historical_members(218, 217, true, true));
        assert!(!policy::historical_members(218, 218, false, true));
        assert!(policy::historical_members(218, 218, true, true));
        Ok(())
    }

    #[test]
    fn cold_reference_requires_all_extractions_and_no_compiler_work() -> Result<()> {
        let names = ["A", "B"];
        cold(
            &names,
            &json!({"extracted_module_names":["B","A"],"compiled_modules":0}),
        )?;
        for work in [
            json!({"extracted_module_names":["A","A"]}),
            json!({"extracted_module_names":["A","B"],"compiled_modules":1}),
        ] {
            assert_eq!(
                cold(&names, &work).unwrap_err().to_string(),
                "ValueError: Lake reference was not cold"
            );
        }
        Ok(())
    }

    #[test]
    fn provenance_precedes_projection_and_omissions_use_sorted_names() -> Result<()> {
        let scope = Scope::select(218)?;
        let origin = json!({"hash":"x"});
        let bad = json!({"A":{"hash":"x"}, "B":{"hash":"y"}});
        assert_eq!(
            omissions(&scope, &["A", "B"], &bad, &origin)
                .unwrap_err()
                .to_string(),
            "ValueError: reference provenance differs from compiled producer for B"
        );
        let names = ["A", "B", "C"];
        let typed = json!({"hash":"x","input_projection":{"inputs":[{}]}});
        let plain = json!({"hash":"x","input_projection":{"inputs":[]}});
        let rows = json!({"B":typed,"C":typed,"A":plain});
        assert_eq!(omissions(&scope, &names, &rows, &origin)?, ["A", "B"]);
        assert!(omissions(&scope, &names[1..], &rows, &origin).is_err());
        assert!(omissions(&scope, &names[..1], &rows, &origin).is_err());
        Ok(())
    }

    #[test]
    fn omitted_plain_prefix_depends_on_scope() -> Result<()> {
        let keys = (0..22).map(|n| format!("M{n:02}")).collect::<Vec<_>>();
        let names = keys.iter().map(String::as_str).collect::<Vec<_>>();
        let mut rows = json!({});
        for &name in &names {
            rows[name] = json!({"input_projection":{"inputs":[]}});
        }
        rows["M20"]["input_projection"]["inputs"] = json!([1]);
        for (size, count) in [(218, 10), (219, 10), (373, 18)] {
            let omitted = omissions(&Scope::select(size)?, &names, &rows, &json!({}))?;
            assert_eq!(omitted, [&names[..count], &["M20"]].concat());
        }
        Ok(())
    }

    #[test]
    fn root_package_has_no_dot_in_serialized_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let builds = BTreeMap::from([("A".to_owned(), PathBuf::from("."))]);
        let selection = json!({"dependencies":[{"module":"A"}]});
        let path = root.join(".lake/build/lib/lean/A.olean");
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, b"bytes")?;
        let files = compiler_files(root, &builds, &selection)?;
        assert_eq!(
            files.keys().next().unwrap().as_os_str(),
            ".lake/build/lib/lean/A.olean"
        );
        Ok(())
    }

    #[test]
    fn compiler_inputs_come_from_module_build_and_include_existing_variants() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let builds = BTreeMap::from([("A.B".to_owned(), PathBuf::from("pkg"))]);
        let selection = json!({"dependencies":[{"module":"A.B"}]});
        let path = Path::new(".lake/build/pkg/lib/lean/A/B.olean");
        let abs = root.join(path);
        fs::create_dir_all(abs.parent().unwrap())?;
        fs::write(abs.with_extension("olean.private"), b"private")?;
        assert_eq!(
            compiler_files(root, &builds, &selection)
                .unwrap_err()
                .to_string(),
            format!("ValueError: missing compiler input {}", abs.display())
        );
        fs::write(&abs, b"base")?;
        let mut files = BTreeMap::from([
            (path.to_path_buf(), digest_bytes(b"base")),
            (
                path.with_extension("olean.private"),
                digest_bytes(b"private"),
            ),
        ]);
        assert_eq!(compiler_files(root, &builds, &selection)?, files);
        fs::write(abs.with_extension("olean.server"), b"server")?;
        files.insert(path.with_extension("olean.server"), digest_bytes(b"server"));
        assert_eq!(compiler_files(root, &builds, &selection)?, files);
        Ok(())
    }
}
