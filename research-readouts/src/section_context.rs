use crate::policy::first_marked_line;
use regex::bytes::Regex;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

pub fn print(source: &Path, theorem: &str) -> Result<(), (u8, String)> {
    let text = fs::read(source)
        .map_err(|_| (2, format!("SECTION_CTX_ERR 读不到 {}", source.display())))?;
    let section = theorem.split('.').next().unwrap_or(theorem);
    let missing_heading = || (3, format!("SECTION_CTX_NONE 未找到第 {section} 节标题"));
    let header = Regex::new(&format!(r"^#{{1,3}} {section}\. ")).map_err(|_| missing_heading())?;
    let marker = format!("定理 {theorem}");
    let lines: Vec<_> = text.split_inclusive(|&b| b == b'\n').collect();
    let headings: Vec<_> = lines.iter().map(|line| header.is_match(line)).collect();
    let start = first_marked_line(&headings, 0).ok_or_else(missing_heading)?;
    let theorems: Vec<_> = lines
        .iter()
        .map(|line| {
            line.windows(marker.len())
                .any(|part| part == marker.as_bytes())
        })
        .collect();
    let end = first_marked_line(&theorems, start + 1).ok_or_else(|| {
        (
            4,
            format!("SECTION_CTX_NONE 第 {section} 节内未找到「定理 {theorem}」"),
        )
    })?;
    let mut out = io::stdout().lock();
    let mut write = || -> io::Result<()> {
        writeln!(
            out,
            "### 源卷第 {section} 节的 standing clause(节标题 → 定理 {theorem} 之间,逐字)"
        )?;
        writeln!(
            out,
            "来源:`{}` 第 {}–{} 行",
            source.display(),
            start + 1,
            end + 1
        )?;
        writeln!(out, "```")?;
        for line in &lines[start..end] {
            out.write_all(line)?;
        }
        writeln!(out, "```")?;
        writeln!(
            out,
            "**以上是节级载体条件。原子是切片,不携带它们 —— 凡公开类型里的前提能在此区间指出,即非新增假设。**"
        )
    };
    write().map_err(|err| (1, err.to_string()))
}
