//! Map the shared compilation's ordinary methods and global statements to
//! selected sources. Never recover from diagnostics with a partial index.
use crate::{policy, projects::Source};
use architecture_source_graph::{Source as Input, binding};
use std::collections::BTreeMap;

pub(super) enum Site {
    Global,
    Method(String),
}

// ProductionSourceGraph.ImplicitUsingsTree, independent of project ownership.
const IMPLICIT_USINGS: &str = "global using System;
global using System.Collections.Generic;
global using System.Collections.Immutable;
global using System.IO;
global using System.Linq;
global using System.Net.Http;
global using System.Threading;
global using System.Threading.Tasks;";

pub(super) fn discover<'a>(
    sources: &'a [Source<'_>],
    references: &[&str],
    mut emit: impl FnMut(&'a Source<'_>, Site),
) -> Result<(), String> {
    let inputs: Vec<_> = sources
        .iter()
        .map(|s| Input {
            relative_path: s.path,
            text: &s.text,
        })
        .collect();
    let declarations = binding::entry_sites(&inputs, IMPLICIT_USINGS, references)
        .map_err(|errors| errors.to_string())?;
    let paths: BTreeMap<_, _> = sources.iter().map(|s| (s.path, s)).collect();
    let source = |path: &str| {
        paths
            .get(path)
            .copied()
            .ok_or_else(|| format!("unselected entry source: {path}"))
    };
    for method in declarations.mains {
        // Entry sites include all ordinary static overloads.
        // Extension owners and source types share the same path-based rule.
        if policy::entry(method.name.as_bytes(), method.is_static) {
            emit(source(method.site.path)?, Site::Method(method.display));
        }
    }
    for site in declarations.globals {
        emit(source(site.path)?, Site::Global);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_display_and_full_binding_errors_come_from_the_shared_compilation() {
        let sources = [Source {
            path: "tools/Example/Extensions.cs",
            text: "namespace N; public static class Extensions {
                extension(string s) { public static int Main(int a) => 42; }
            }"
            .into(),
            owners: vec![0],
        }];
        let names: Vec<_> = include_str!("../tests/references.txt").lines().collect();
        let mut sites = Vec::new();
        discover(&sources, &names, |source, site| {
            let Site::Method(display) = site else {
                panic!("unexpected global")
            };
            sites.push((source.path, display));
        })
        .unwrap();
        assert_eq!(
            sites,
            [(
                sources[0].path,
                "N.Extensions.extension(string).Main(int)".to_owned()
            )]
        );

        let input = [Input {
            relative_path: sources[0].path,
            text: &sources[0].text,
        }];
        let expected = binding::entry_sites(&input, IMPLICIT_USINGS, &[])
            .unwrap_err()
            .to_string();
        assert!(expected.lines().count() > 1);
        let actual = discover(&sources, &[], |_, _| panic!("partial binding")).unwrap_err();
        assert_eq!(actual, expected);
    }
}
