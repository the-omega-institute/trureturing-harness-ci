//! The graph reads tracked Compile inputs, without evaluating MSBuild.
use crate::policy::{self, Part};
use architecture_policy::{FailureKind, File, document, expanded_element, read};

pub(super) type Result<T> = std::result::Result<T, (FailureKind, String)>;

fn pattern(directory: &str, include: &str) -> Result<Vec<Part>> {
    let joined = format!("{directory}{}", include.replace('\\', "/"));
    let parts: Vec<_> = joined.split('/').collect();
    let segments = policy::components(&parts).ok_or_else(|| {
        (
            FailureKind::InvalidOperation,
            format!("compile include escapes repository root: {include}"),
        )
    })?;
    // The original regex consumes UTF-16 units, including two for a supplementary character.
    let normalized = segments.join("/");
    Ok(policy::tokenize(
        &normalized.encode_utf16().collect::<Vec<_>>(),
    ))
}

// roxmltree coalesces adjacent text and CDATA nodes. The XML reader applies
// whitespace handling to the individual runs before concatenating their values.
// Inspect only runs in a validated property, up to the next markup boundary.
fn property(node: roxmltree::Node<'_, '_>, path: &str) -> Result<String> {
    use xmlparser::{Reference, Stream, Token, Tokenizer};

    let xml = node.document().input_text();
    let mut out = String::new();
    for text in node.descendants().filter(|n| n.is_text()) {
        let preserve = text
            .ancestors()
            .find_map(|n| n.attribute((roxmltree::NS_XML_URI, "space")))
            .is_some_and(|space| space.trim() == "preserve");
        let span = text.range();
        if !xml[span.clone()].starts_with("<![CDATA[") && !xml[span.end..].starts_with("<![CDATA[")
        {
            let value = text.text().unwrap_or_default();
            if policy::keep_text(value.as_bytes(), preserve, false) {
                out.push_str(value);
            }
            continue;
        }
        let invalid = || {
            (
                FailureKind::UnsupportedSyntax,
                format!("{path}: invalid property text at byte {}", span.start),
            )
        };
        for token in Tokenizer::from_fragment(xml, span.start..xml.len()) {
            let start = out.len();
            let cdata = match token.map_err(|_| invalid())? {
                Token::Text { text } => {
                    let mut stream = Stream::from(text.as_str());
                    while !stream.at_end() {
                        out.push_str(
                            stream
                                .consume_chars(|_, c| c != '&')
                                .map_err(|_| invalid())?
                                .as_str(),
                        );
                        if !stream.at_end() {
                            let Reference::Char(c) =
                                stream.consume_reference().map_err(|_| invalid())?
                            else {
                                return Err(invalid());
                            };
                            out.push(c);
                        }
                    }
                    false
                }
                Token::Cdata { text, .. } => {
                    out.push_str(text.as_str());
                    true
                }
                _ => break,
            };
            if !policy::keep_text(&out.as_bytes()[start..], preserve, cdata) {
                out.truncate(start);
            }
        }
    }
    Ok(out)
}

struct Project<'a> {
    path: &'a str,
    directory: &'a str,
    defaults: bool,
    executable: bool,
    patterns: Vec<Vec<Part>>,
}

impl<'a> Project<'a> {
    fn load(file: File<'a>) -> Result<Self> {
        let path = file.relative_path;
        let directory = &path[..path.rfind('/').map_or(0, |i| i + 1)];
        let mut project = Self {
            path,
            directory,
            defaults: true,
            executable: false,
            patterns: vec![],
        };
        document(file.full_path, |doc| {
            for node in doc.descendants().filter(|n| n.is_element()) {
                match expanded_element(node).0 {
                    "EnableDefaultCompileItems"
                        if policy::disabled(property(node, path)?.trim().as_bytes()) =>
                    {
                        project.defaults = false;
                    }
                    "OutputType" if policy::executable(property(node, path)?.trim().as_bytes()) => {
                        project.executable = true;
                    }
                    "Compile" => {
                        if let Some(include) = node
                            .attributes()
                            .find(|a| a.name() == "Include" && a.namespace().is_none())
                            .map(|a| a.value())
                            .filter(|s| !s.trim().is_empty())
                        {
                            project.patterns.push(pattern(directory, include)?);
                        }
                    }
                    _ => {}
                }
            }
            Ok(())
        })?;
        Ok(project)
    }

    fn includes(&self, path: &str, units: &[u16]) -> bool {
        policy::included(
            self.defaults,
            path.as_bytes(),
            self.directory.as_bytes(),
            &self.patterns,
            units,
        )
    }
}

pub(super) struct Selection<'a> {
    pub executables: Vec<&'a str>,
    pub sources: Vec<Source<'a>>,
}

pub(super) struct Source<'a> {
    pub path: &'a str,
    pub text: String,
    pub owners: Vec<usize>,
}

pub(super) fn select<'a>(files: &[File<'a>]) -> Result<Selection<'a>> {
    // Load before sorting. This preserves the first XML or Include failure.
    let mut projects = Vec::new();
    for &file in files {
        let path = file.relative_path;
        if policy::production(path.as_bytes()) {
            projects.push(Project::load(file)?);
        }
    }
    projects.sort_by(|a, b| a.path.encode_utf16().cmp(b.path.encode_utf16()));
    let explicit = projects.iter().any(|p| !p.patterns.is_empty());
    let (executables, libraries): (Vec<_>, Vec<_>) =
        projects.into_iter().partition(|p| p.executable);
    let mut sources = Vec::new();
    for file in files {
        let path = file.relative_path;
        if !policy::source(path.as_bytes()) {
            continue;
        }
        let units: Vec<_> = if explicit {
            path.encode_utf16().collect()
        } else {
            vec![]
        };
        let owners: Vec<_> = executables
            .iter()
            .enumerate()
            .filter_map(|(index, p)| p.includes(path, &units).then_some(index))
            .collect();
        if owners.is_empty() && !libraries.iter().any(|p| p.includes(path, &units)) {
            continue;
        }
        let text = read(file.full_path)?;
        if policy::parse_source(
            path.as_bytes(),
            text.contains("HistoricalActiveFreezeMatches"),
        ) {
            sources.push(Source { path, text, owners });
        }
    }
    Ok(Selection {
        executables: executables.into_iter().map(|p| p.path).collect(),
        sources,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use architecture_policy::File;
    use std::fs;

    #[test]
    fn disabled_defaults_and_explicit_glob() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("project");
        fs::write(
            &path,
            r#"<Project><OutputType>WinExe</OutputType>
        <EnableDefaultCompileItems> FALSE </EnableDefaultCompileItems>
        <Compile Include="..\Shared\**\P?*.cs"/></Project>"#,
        )
        .unwrap();
        let project = Project::load(File {
            relative_path: "tools/A/A.csproj",
            full_path: &path,
        })
        .unwrap();
        assert!(project.executable);
        let includes =
            |path: &str| project.includes(path, &path.encode_utf16().collect::<Vec<_>>());
        assert!(!includes("tools/A/Program.cs"));
        assert!(includes("tools/Shared/Px.cs"));
        assert!(includes("tools/Shared/src/Program.cs"));
        assert!(!includes("tools/Shared/src/P.cs"));
        assert!(!includes("tools/Shared/src/P/sub/x.cs"));
    }

    #[test]
    fn patterns_preserve_regex_units_and_literal_punctuation() {
        let check = |include, path: &str| {
            let glob = pattern("tools/P/", include).unwrap();
            policy::matches_path(&glob, &path.encode_utf16().collect::<Vec<_>>())
        };
        assert!(check("../../././Shared//**/A*.cs", "Shared/A.cs"));
        assert!(check("**/A*.cs", "tools/P/src/sub/A\n.cs"));
        assert!(!check("**/A*.cs", "tools/P/src\n/sub/A.cs"));
        assert!(!check("**/A.cs", "tools/P/dirA.cs"));
        assert!(check("A**Z.cs", "tools/P/A/sub/Z.cs"));
        assert!(!check("A*Z.cs", "tools/P/A/sub/Z.cs"));
        assert!(!check("?.cs", "tools/P/😀.cs"));
        assert!(check("??.cs", "tools/P/😀.cs"));
        assert!(check("[a]+(1).cs", "tools/P/[a]+(1).cs"));
        assert!(!check("[a]+(1).cs", "tools/P/aa1.cs"));
        assert!(!check("a.cs;b.cs", "tools/P/a.cs"));
        assert!(!check(" A.cs ", "tools/P/A.cs"));
        assert!(check("a**/**/b.cs", "tools/P/ab.cs"));
        assert!(!check("**/*.cs", "tools/Test.cs"));
        assert!(check(
            &format!("{}X", "*a".repeat(80)),
            &format!("tools/P/{}X", "a".repeat(81))
        ));
    }

    #[test]
    fn ordered_load_defaults_and_shared_source_ownership() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("lib");
        let app = dir.path().join("app");
        let text = dir.path().join("text");
        let missing = dir.path().join("missing");
        fs::write(&library, "<Project><OutputType>exe</OutputType></Project>").unwrap();
        fs::write(
            &app,
            r#"<Project xmlns="urn:root" xmlns:p="urn:other">
        <p:OutputType Condition="false"> E<![CDATA[x]]>e </p:OutputType>
        <OutputType>Library</OutputType>
        <Compile Include="../shared/**/*.cs" Exclude="**/*.cs"/>
        <Compile Remove="**/*.cs"/>
        <Compile p:Include="../bad/*.cs"/>
        </Project>"#,
        )
        .unwrap();
        fs::write(&text, "λ").unwrap();
        let files = [
            ("tools/Z/p.csproj", &app),
            ("tools/Lib/p.csproj", &library),
            ("tools/tests/p.csproj", &missing),
            ("tools/A/b.CSPROJ", &missing),
            ("tools/A/a.csproj", &app),
            ("tools/A/b.cs", &text),
            ("tools/A/b.CS", &missing),
            ("tools/bad/x.cs", &missing),
            ("tools/Lib/a.cs", &text),
            ("tools/shared/X.cs", &text),
            ("Tools/A/a.csproj", &missing),
        ]
        .map(|(relative_path, full_path)| File {
            relative_path,
            full_path,
        });
        let actual = select(&files).unwrap();
        assert_eq!(actual.executables, ["tools/A/a.csproj", "tools/Z/p.csproj"]);
        assert_eq!(actual.sources.len(), 3);
        assert_eq!(actual.sources[0].owners, [0]);
        assert!(actual.sources[1].owners.is_empty());
        assert_eq!(actual.sources[2].owners, [0, 1]);
        assert_eq!(actual.sources[2].text, "λ");
    }

    #[test]
    fn xml_then_include_then_source_and_scribe_screen() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        let last = dir.path().join("last");
        let source = dir.path().join("src");
        let files = [
            File {
                relative_path: "Blueprint/A.scribe.cs",
                full_path: &source,
            },
            File {
                relative_path: "tools/Z/z.csproj",
                full_path: &project,
            },
            File {
                relative_path: "tools/A/a.csproj",
                full_path: &last,
            },
        ];
        let fault = || select(&files).err().unwrap();
        fs::write(&last, "<broken").unwrap();
        fs::write(&project, r#"<P><Compile Include="../../../escape"/></P>"#).unwrap();
        assert_eq!(
            fault().1,
            "compile include escapes repository root: ../../../escape"
        );
        fs::write(
            &project,
            r#"<P><Compile Include="../../Blueprint/**/*.cs"/></P>"#,
        )
        .unwrap();
        assert!(fault().1.contains(last.to_str().unwrap()));
        fs::write(&last, "<P/>").unwrap();
        assert!(fault().1.contains(source.to_str().unwrap()));
        fs::write(&source, "class Hidden {}").unwrap();
        assert!(select(&files).unwrap().sources.is_empty());
        let target = "// HistoricalActiveFreezeMatches";
        let mut bytes = vec![0xff, 0xfe];
        bytes.extend(target.encode_utf16().flat_map(u16::to_le_bytes));
        fs::write(&source, bytes).unwrap();
        let actual = select(&files).unwrap();
        assert_eq!(actual.sources[0].path, "Blueprint/A.scribe.cs");
        assert_eq!(actual.sources[0].text, target);
    }
    #[test]
    fn invalid_project_even_outside_an_executable_precedes_entry_discovery() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data");
        let sources = [
            File {
                relative_path: "tools/missing.cs",
                full_path: &path,
            },
            File {
                relative_path: "tools/tests2/inner.csproj",
                full_path: &path,
            },
        ];
        fs::write(&path, b"<P><Compile Include='../../../outside.cs'/><broken").unwrap();
        assert_eq!(
            select(&sources).err().unwrap().0,
            FailureKind::UnsupportedSyntax
        );
        fs::write(&path, b"<P><Compile Include='../../../outside.cs'/></P>").unwrap();
        assert_eq!(
            select(&sources).err().unwrap().1,
            "compile include escapes repository root: ../../../outside.cs"
        );
        fs::write(
            &path,
            b"<P><OutputType>exe</OutputType><Compile Include='../../ok.cs'/></P>",
        )
        .unwrap();
        let ok = select(&sources).unwrap();
        assert!(ok.executables.is_empty());
        assert!(ok.sources.is_empty());
    }

    #[test]
    fn case_sensitive_ordinal_projects_do_not_use_unicode_scalar_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("text");
        fs::write(&path, "<P><OutputType> Exe </OutputType></P>").unwrap();
        let files = [
            "tools/\u{e000}.csproj",
            "tools/\u{10000}.csproj",
            "tools/TestS/p.csproj",
            "tools/tests/p.csproj",
            "tools/.CSPROJ",
        ]
        .map(|relative_path| File {
            relative_path,
            full_path: &path,
        });
        let selection = select(&files).unwrap();
        assert_eq!(
            selection.executables,
            [
                "tools/TestS/p.csproj",
                "tools/\u{10000}.csproj",
                "tools/\u{e000}.csproj"
            ]
        );
    }
}
