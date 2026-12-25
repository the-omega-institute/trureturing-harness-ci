//! Git inventory process double. Each invocation reads mode from the repository root.
use std::{
    env, fs,
    io::{self, BufWriter, Write},
    process::ExitCode,
};

fn records(selected: Option<&str>) -> io::Result<()> {
    let tree = selected.is_some();
    let oid = "1".repeat(40);
    let prefix = vec!["p".repeat(200); 21].join("/");
    let kind = if tree { "blob " } else { "" };
    let mut out = BufWriter::new(io::stdout().lock());
    for i in 0..17_000 {
        write!(out, "100644 {kind}{oid} 0\t{prefix}/{i:05}.txt\0")?;
    }
    if let Some(path) = selected {
        write!(out, "100644 blob {oid} 0\t{path}\0")?;
    } else {
        write!(out, "100755 {oid} 0\tlast.txt\0")?;
    }
    out.flush()
}

fn main() -> io::Result<ExitCode> {
    const GLOB: &str = ":(glob)**/*.txt";
    let mode = fs::read_to_string("mode")?;
    let args = env::args().skip(1).collect::<Vec<_>>();
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    if args != ["cat-file", "--batch"] {
        assert!(io::read_to_string(io::stdin())?.is_empty());
    }
    match (mode.trim_end_matches(['\r', '\n']), args.as_slice()) {
        ("index", ["ls-files", "--stage", "-z", "--", GLOB]) => records(None)?,
        ("tree", ["ls-tree", "-r", "-l", "-z", "fixture"]) => records(Some("selected.txt"))?,
        ("release", ["ls-tree", "-r", "-l", "-z", "fixture"]) => {
            records(Some("tools/selected.txt"))?
        }
        ("tree" | "release", ["cat-file", "--batch"]) => {
            let oid = "1".repeat(40);
            assert_eq!(io::read_to_string(io::stdin())?, format!("{oid}\n"));
            fs::File::create_new("batch")?;
            println!("{oid} blob 0\n");
        }
        ("index-fail", ["ls-files", "--stage", "-z"]) => {
            eprint!("index unavailable");
            return Ok(ExitCode::from(128));
        }
        ("tree-fail", ["ls-tree", "-r", "-l", "-z", "fixture"]) => {
            eprint!("tree unavailable");
            return Ok(ExitCode::from(128));
        }
        request => panic!("unexpected git inventory request: {request:?}"),
    }
    Ok(ExitCode::SUCCESS)
}
