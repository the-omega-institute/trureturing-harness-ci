use std::fs;
use std::process::{Command, Output};
use tempfile::tempdir;

fn section(source: &str, contents: Option<&[u8]>, theorem: &str) -> Output {
    let dir = tempdir().unwrap();
    if let Some(bytes) = contents {
        fs::write(dir.path().join(source), bytes).unwrap();
    }
    Command::new(env!("CARGO_BIN_EXE_trureturing-research-readouts"))
        .current_dir(dir.path())
        .args(["section-context", source, theorem])
        .output()
        .unwrap()
}

#[test]
fn uses_the_first_numbered_heading_and_stops_before_the_first_matching_marker() {
    let input = "定理 10.1\n#### 10. 子标题\n# 100. 其他\n## 10. 条件\n\n  保留空格  \n**定理 10.1**\n定理 10.1\n";
    let output = section("审阅 甲.md", Some(input.as_bytes()), "10.1");
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    assert_eq!(
        output.stdout,
        concat!(
            "### 源卷第 10 节的 standing clause(节标题 → 定理 10.1 之间,逐字)\n",
            "来源:`审阅 甲.md` 第 4–7 行\n",
            "```\n## 10. 条件\n\n  保留空格  \n```\n",
            "**以上是节级载体条件。原子是切片,不携带它们 —— 凡公开类型里的前提能在此区间指出,即非新增假设。**\n",
        ).as_bytes()
    );
}

#[test]
fn preserves_source_bytes_with_crlf_and_an_unterminated_marker_line() {
    let input = "### 5. 约定\r\n定理 5.2\r\n前提\tα\r\n定理 5.1";
    let output = section("review.md", Some(input.as_bytes()), "5.1");
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    assert_eq!(
        output.stdout,
        concat!(
            "### 源卷第 5 节的 standing clause(节标题 → 定理 5.1 之间,逐字)\n",
            "来源:`review.md` 第 1–4 行\n",
            "```\n### 5. 约定\r\n定理 5.2\r\n前提\tα\r\n```\n",
            "**以上是节级载体条件。原子是切片,不携带它们 —— 凡公开类型里的前提能在此区间指出,即非新增假设。**\n",
        ).as_bytes()
    );
}

#[test]
fn missing_file_heading_and_theorem_have_distinct_errors_without_partial_output() {
    let input = "定理 10.99999\n# 10. 条件\n定理 10.1\n".as_bytes();
    for (source, theorem, code, diagnostic) in [
        (None, "10.1", 2, "SECTION_CTX_ERR 读不到 review.md\n"),
        (
            Some(input),
            "99999.1",
            3,
            "SECTION_CTX_NONE 未找到第 99999 节标题\n",
        ),
        (
            Some(input),
            "10.99999",
            4,
            "SECTION_CTX_NONE 第 10 节内未找到「定理 10.99999」\n",
        ),
    ] {
        let output = section("review.md", source, theorem);
        assert_eq!(output.status.code(), Some(code), "{theorem}");
        assert!(output.stdout.is_empty(), "{theorem}");
        assert_eq!(output.stderr, diagnostic.as_bytes(), "{theorem}");
    }
}
