mod mine;
mod policy;
mod prior_art;
mod repository_prior_art;
mod scanner;

use chrono::Utc;
use std::env;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

fn unavailable(message: &str) -> bool {
    println!("- **UNAVAILABLE** — {message}");
    false
}

fn entry_text(id: &str) -> Result<String, String> {
    let url = format!("https://oeis.org/search?fmt=text&q=id:{id}");
    let output = Command::new("curl")
        .args([
            "-fsS",
            "--max-time",
            "45",
            "-A",
            "trureturing-openproblem/1.0",
            &url,
        ])
        .output()
        .map_err(|error| error.to_string())?;
    let text = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || text.trim().is_empty() {
        return Err(format!(
            "OEIS 取回失败(curl exit {})",
            output.status.code().unwrap_or(1)
        ));
    }
    // A quota notice or challenge page with status 200 is an unavailable entry.
    if !text
        .lines()
        .any(|line| line.split_whitespace().take(2).eq(["%I", id]))
    {
        return Err(format!("OEIS 响应缺少 {id} 的 %I 条目身份"));
    }
    Ok(text.into_owned())
}

fn show_entry(id: &str, text: &Result<String, String>) -> bool {
    println!("### 条目全文的 %N / %S / %O / %C / %F / %H / %D 行\n");
    println!(
        "```\n$ curl -fsS --max-time 45 -A trureturing-openproblem/1.0 \"https://oeis.org/search?fmt=text&q=id:{id}\" | grep -E \"^%[NSOCFHD]\""
    );
    let text = match text {
        Err(reason) => {
            println!("```\n");
            return unavailable(&format!(
                "{reason};该条目的全部行未读,不得写任何「无证明行」断言"
            ));
        }
        Ok(text) => text,
    };
    let mut links = 0;
    let mut references = 0;
    for line in text.lines() {
        if let Some(field) = line
            .strip_prefix('%')
            .and_then(|line| line.as_bytes().first())
        {
            if b"NSOCFHD".contains(field) {
                println!("{line}");
            }
            links += usize::from(*field == b'H');
            references += usize::from(*field == b'D');
        }
    }
    println!("EXIT=0\n```\n");
    println!("- `%H` 行 **{links}** 条,`%D` 行 **{references}** 条。");
    if links > 0 {
        println!(
            "- **每一篇 `%H` 论文都要取全文读过**,才能写「该文献不涉及此陈述」。只看摘要页不算:"
        );
        println!(
            "  A181666 的结算就写在它 `%H` 链接论文的正文里,而摘要页只列出了序列号。取不到全文的条目"
        );
        println!("  逐条标 `ASSUMED-UNVERIFIED` 并写明原因,不写「不涉及」。\n");
    } else {
        println!("- `%H` 为空:没有链接论文可藏结算,这一维由上面的命令当场证实。\n");
    }
    true
}

fn show_scanner(id: &str, entry: &Result<String, String>) -> bool {
    println!("### 结算标记扫描(仓内器)\n\n```\n$ trureturing-prereg-readings {id}");
    match entry {
        Ok(text) => {
            print!("{}", scanner::render(id, text));
            println!("EXIT=0\n```\n");
            true
        }
        Err(reason) => {
            println!("```\n");
            unavailable(reason)
        }
    }
}

fn arxiv_total(text: &str) -> Option<String> {
    let document = roxmltree::Document::parse(text).ok()?;
    let feed = document.root_element();
    if !feed.has_tag_name(("http://www.w3.org/2005/Atom", "feed")) {
        return None;
    }
    let mut totals = feed
        .children()
        .filter(|node| node.has_tag_name(("http://a9.com/-/spec/opensearch/1.1/", "totalResults")));
    let total = totals.next()?;
    if totals.next().is_some() || total.children().any(|node| node.is_element()) {
        return None;
    }
    let count = total.text()?.trim();
    if count.is_empty() || !count.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(count.to_string())
}
fn show_arxiv(id: &str) -> bool {
    let url =
        format!("https://export.arxiv.org/api/query?search_query=all%3A%22{id}%22&max_results=20");
    println!("### arXiv\n\n```\n$ curl -sL -w \"%{{http_code}}\" \"{url}\"");
    let response = match Command::new("curl")
        .args(["-sL", "--max-time", "45", "-w", "\n%{http_code}", &url])
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            println!("```\n");
            return unavailable(&error.to_string());
        }
    };
    let observed = String::from_utf8_lossy(&response.stdout);
    let (body, status) = observed.rsplit_once('\n').unwrap_or((&observed, ""));
    let total = arxiv_total(body);
    let total = total.as_deref();
    if !policy::arxiv_readable(
        response.status.success(),
        status.parse().unwrap_or(0),
        total.is_some(),
    ) {
        let code = response.status.code().unwrap_or(1);
        println!(
            "http_code={status} curl_exit={code} totalResults={}\n```\n",
            total.unwrap_or("<absent>")
        );
        return unavailable(&format!(
            "arXiv 未返回可解析的 200 响应(http_code={status}, curl exit={code});**不得把它记成 0 命中**"
        ));
    }
    println!(
        "http_code=200  opensearch:totalResults={}\n```\n",
        total.unwrap()
    );
    println!(
        "- 读的是 `opensearch:totalResults`,不是 `<entry>` 元素数——后者被 `max_results` 截断,"
    );
    println!(
        "  区分不了「零」与「很多」。HTTP 状态码单独断言,因为 `http://export.arxiv.org` 会以 301"
    );
    println!("  空响应作答,而空响应 grep 出来同样是 0。");
    println!("- 按 A 号查 arXiv 命中少是常态;它不能替代按**数学内容**的检索,后者须另行申报。\n");
    true
}

fn count_matches(command: &mut Command) -> io::Result<usize> {
    let mut child = command.stdout(Stdio::piped()).spawn()?;
    let mut buffer = BufReader::new(child.stdout.take().unwrap());
    let mut line = Vec::new();
    let mut count = 0;
    loop {
        line.clear();
        if buffer.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        count += 1;
    }
    match child.wait()?.code() {
        Some(0) => Ok(count),
        Some(1) if count == 0 => Ok(0),
        code => Err(io::Error::other(format!("grep exit {code:?}"))),
    }
}

fn git_value(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    String::from_utf8(output.stdout)
        .map(|s| s.trim_end().to_string())
        .map_err(|e| e.to_string())
}

fn shell_argument(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn show_repository(root: &Path, id: &str, patterns: &[String]) -> bool {
    println!("### 仓内去重\n");
    if let Err(error) = git_value(root, &["fetch", "-q", "origin"]) {
        return unavailable(&format!("无法取得 origin/dev 的现行修订: {error}"));
    }
    let rev = match git_value(root, &["rev-parse", "--verify", "origin/dev^{commit}"]) {
        Ok(v) if v.len() >= 10 && v.bytes().all(|c| c.is_ascii_hexdigit()) => v,
        _ => return unavailable("取不到 origin/dev,去重读数没有可钉的修订"),
    };
    println!("钉在 `origin/dev` `{rev}`。\n\n| 命令 | 命中行 |\n| --- | ---: |");
    let mut ready = true;
    for pattern in std::iter::once(id).chain(patterns.iter().map(String::as_str)) {
        let count = count_matches(Command::new("git").current_dir(root).args([
            "grep",
            "-n",
            "-I",
            "-E",
            "-e",
            pattern,
            &rev,
            "--",
            "D5",
            "Blueprint",
            "Library",
            "Problems",
        ]));
        let result = match count {
            Ok(n) => n.to_string(),
            Err(e) => {
                ready = false;
                format!("**UNAVAILABLE** ({e})")
            }
        };
        println!(
            "| `git grep -n -I -E -e {} {} -- D5 Blueprint Library Problems` | {result} |",
            shell_argument(pattern),
            &rev[..10]
        );
    }
    println!(
        "\n- 命中非零不等于撞车,须逐条读:同一常数可能属别的恒等式。命中为零也只覆盖所查的模式,"
    );
    println!("  **按结论形状的检索要另外做**,只按 A 号 grep 会漏掉换了名字的同一命题。\n");
    ready
}

fn show_mathlib(root: &Path, patterns: &[String]) -> bool {
    println!("### 钉版 Mathlib\n");
    let mathlib = root.join(".lake/packages/mathlib/Mathlib");
    if !mathlib.is_dir() {
        return unavailable(&format!(
            "钉版 Mathlib 不在 {}(该树尚未 provision)",
            mathlib.display()
        ));
    }
    println!("```");
    let mut ready = true;
    for pattern in patterns {
        let count = count_matches(
            Command::new("grep")
                .args(["-rn", "--include=*.lean", "-iE", "-e", pattern])
                .arg(&mathlib),
        );
        let result = match count {
            Ok(n) => n.to_string(),
            Err(e) => {
                ready = false;
                format!("UNAVAILABLE ({e})")
            }
        };
        println!(
            "$ grep -rn --include='*.lean' -iE -e {} .lake/packages/mathlib/Mathlib  -> {result}",
            shell_argument(pattern)
        );
    }
    if patterns.is_empty() {
        println!("(未给检索模式;先库后证要求按拟议声明的名字与结论形状各查一次)");
    }
    println!("```\n");
    ready
}

fn tool_available(tool: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    env::var_os("PATH").is_some_and(|paths| {
        env::split_paths(&paths).any(|dir| {
            dir.join(tool)
                .metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    })
}

fn run() -> Result<u8, String> {
    let mut args = env::args().skip(1);
    let id = args
        .next()
        .ok_or("usage: trureturing-prereg-readings A123456 [extra-grep-pattern ...]")?;
    if id == "scan" {
        return scanner::run(args);
    }
    if id == "prior-art" {
        return Ok(prior_art::run(args).unwrap_or_else(|reason| {
            eprintln!("oeis-prior-art: {reason}");
            2
        }));
    }
    if id == "repository-prior-art" {
        return Ok(repository_prior_art::run(args).unwrap_or_else(|reason| {
            eprintln!("prior-art: {reason}");
            2
        }));
    }
    if id == "mine" {
        return mine::run(args);
    }
    if !id
        .strip_prefix('A')
        .is_some_and(|n| n.len() == 6 && n.bytes().all(|c| c.is_ascii_digit()))
    {
        return Err(format!("first argument must look like A123456, got '{id}'"));
    }
    for tool in ["curl", "git", "grep"] {
        if !tool_available(tool) {
            return Err(format!("required tool not found: {tool}"));
        }
    }
    let patterns: Vec<_> = args.collect();
    let root = PathBuf::from(
        git_value(Path::new("."), &["rev-parse", "--show-toplevel"])
            .map_err(|e| format!("repository: {e}"))?,
    );
    println!(
        "## 文献与去重读数({},由 trureturing-prereg-readings 生成)\n",
        Utc::now().format("%Y-%m-%d")
    );
    println!("每条读数下面就是产生它的命令与该命令的退出码。本节由器输出,不由记忆撰写。\n");
    let text = entry_text(&id);
    let entry = show_entry(&id, &text);
    let scanner = show_scanner(&id, &text);
    let arxiv = show_arxiv(&id);
    let repository = show_repository(&root, &id, &patterns);
    let mathlib = show_mathlib(&root, &patterns);
    let code = policy::exit_status(entry, scanner, arxiv, repository, mathlib);
    println!("---\n");
    if code == 0 {
        println!(
            "全部读数均已取得。仍须人工完成的是:每篇 `%H` 论文的全文阅读,以及按结论形状(而非 A 号)的"
        );
        println!("仓内与上游检索——两者都不是本器能代劳的。");
    } else {
        println!("**本次有读数未能取得(见上面的 UNAVAILABLE 行)。** 按 CLAUDE.md §3.1 记具名");
        println!(
            "`open(wait-for-capability)`,不得报 search-complete;按 §2.9,未取得的读数写明「没测什么、为什么」,"
        );
        println!("不留空白也不用语气词代替。");
    }
    Ok(code)
}
fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(error) => {
            eprintln!("prereg-readings: {error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_only_one_numeric_opensearch_total_in_an_atom_feed() {
        let feed = |values: &str| {
            format!(
                r#"<feed xmlns="http://www.w3.org/2005/Atom" xmlns:o="http://a9.com/-/spec/opensearch/1.1/">{values}</feed>"#
            )
        };
        for count in ["0", "67"] {
            let body = feed(&format!("<o:totalResults>{count}</o:totalResults><entry/>"));
            assert_eq!(arxiv_total(&body).as_deref(), Some(count));
        }
        for body in [
            feed(""),
            feed("<totalResults>0</totalResults>"),
            feed("<o:totalResults>-1</o:totalResults>"),
            feed("<o:totalResults>0</o:totalResults><o:totalResults>1</o:totalResults>"),
            "<html>0</html>".into(),
        ] {
            assert!(arxiv_total(&body).is_none());
        }
    }
}
