use std::process::Command;

#[test]
fn compare_deposit() {
    let result = Command::new("python3")
        .args(["-I", "-B", "tests/deposit.py"])
        .arg(std::env::var_os("RESEARCH_DEPOSIT_ORIGINAL").unwrap_or_default())
        .arg(env!("CARGO_BIN_EXE_trureturing-research-deposit"))
        .status()
        .expect("run isolated Git deposit cases");
    assert!(result.success());
}

#[test]
fn collect_terminal_attempt() {
    let result = Command::new("python3")
        .args(["-I", "-B", "tests/collect.py"])
        .arg(env!("CARGO_BIN_EXE_trureturing-research-deposit"))
        .status()
        .expect("run terminal collection cases");
    assert!(result.success());
}

#[test]
fn compare_research_lane_status() {
    let result = Command::new("python3")
        .args(["-I", "-B", "tests/lane_status.py"])
        .arg(env!("CARGO_BIN_EXE_trureturing-research-deposit"))
        .status()
        .expect("run the standalone research lane status cases");
    assert!(result.success());
}
