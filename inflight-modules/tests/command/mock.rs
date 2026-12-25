use std::{
    env,
    io::{self, Read},
    path::Path,
    process,
};

fn fail() -> ! {
    eprintln!("command failed");
    process::exit(7)
}

fn main() {
    let case = env::var("LANE_CASE").unwrap();
    let args: Vec<_> = env::args().collect();
    let command = Path::new(&args[0]).file_name().unwrap().to_str().unwrap();
    let argv: Vec<_> = args[1..].iter().map(String::as_str).collect();
    match (command, argv.as_slice()) {
        (
            "git",
            ["for-each-ref", "--format=%(refname:short)", "refs/remotes/origin/lane/math/*"],
        ) => match case.as_str() {
            "refs-fail" => fail(),
            "empty" => (),
            "active" => println!("origin/lane/math/op-a077864-v2"),
            "overlap" | "diff-fail" | "sort-fail" => {
                println!("origin/lane/math/one\norigin/lane/math/two")
            }
            _ => panic!("unexpected query"),
        },
        ("git", ["diff", "--name-only", range, "--", "D5"]) => match *range {
            "origin/dev...origin/lane/math/op-a077864-v2" => {
                println!("D5/S1/Recurrence/Invariants/TrinomialOddDiagonalRationalSeries.lean")
            }
            "origin/dev...origin/lane/math/one" => {
                println!("D5/one/B.lean\nD5/one/A.lean\nD5/one/C.olean\nD5/one/F.lean.txt")
            }
            "origin/dev...origin/lane/math/two" if case == "diff-fail" => fail(),
            "origin/dev...origin/lane/math/two" => println!("D5/two/A.lean"),
            _ => panic!("unexpected range {range}"),
        },
        ("sort", ["-u"]) => {
            let mut input = String::new();
            io::stdin().read_to_string(&mut input).unwrap();
            match case.as_str() {
                "empty" => assert!(input.is_empty()),
                "active" => {
                    assert_eq!(input, "TrinomialOddDiagonalRationalSeries\n");
                    print!("{input}");
                }
                "overlap" | "sort-fail" => {
                    assert_eq!(input, "B\nA\nA\n");
                    if case == "sort-fail" {
                        fail();
                    }
                    println!("A\nB");
                }
                _ => panic!("unexpected sort"),
            }
        }
        _ => panic!("unexpected command {args:?}"),
    }
}
