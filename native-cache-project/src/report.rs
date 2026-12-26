//! The shared writer requires an executed row. Empty selections and a
//! guarded fixture have no executed rows, even when a report is retained.
use crate::{ASSEMBLY, CLASS, METHOD, display_name};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Write},
    path::Path,
};
use uuid::Uuid;

// Stable logical identity for this single native fact, independent of run IDs.
pub fn identity() -> String {
    let hash = Sha256::digest(display_name());
    Uuid::new_v8(hash[..16].try_into().unwrap()).to_string()
}

fn text(s: &str) -> String {
    s.replace(|c:char|matches!(c,'\u{0}'..='\u{8}'|'\u{b}'|'\u{c}'|'\u{e}'..='\u{1f}'|'\u{fffe}'|'\u{ffff}'),"\u{fffd}")
        .replace('&',"&amp;").replace('<',"&lt;").replace('>',"&gt;").replace('\r',"&#13;")
}

pub fn unexecuted(directory: &Path, reason: Option<&str>) -> io::Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(directory)?;
    let total = usize::from(reason.is_some());
    writeln!(
        tmp,
        r#"<TestRun id="{}" xmlns="http://microsoft.com/schemas/VisualStudio/TeamTest/2010">"#,
        Uuid::new_v4()
    )?;
    let id = identity();
    let execution = Uuid::new_v4();
    if let Some(message) = reason {
        writeln!(
            tmp,
            r#"<Results><UnitTestResult executionId="{execution}" testId="{id}" testName="{}" outcome="NotExecuted"><Output><ErrorInfo><Message>{}</Message></ErrorInfo></Output></UnitTestResult></Results>
<TestDefinitions><UnitTest id="{id}" name="{}" storage="{}.dll"><Execution id="{execution}"/><TestMethod codeBase="{ASSEMBLY}.dll" className="{CLASS}" name="{METHOD}"/></UnitTest></TestDefinitions>"#,
            display_name(),
            text(message),
            display_name(),
            ASSEMBLY.to_ascii_lowercase()
        )?;
    }
    writeln!(
        tmp,
        r#"<ResultSummary outcome="Completed"><Counters total="{total}" executed="0" passed="0" failed="0" error="0" timeout="0" aborted="0" notExecuted="{total}"/></ResultSummary></TestRun>"#
    )?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(directory.join("canonical.trx"))
        .map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timeout_is_unresolved() {
        let dir = tempfile::tempdir().unwrap();
        let reason = "infrastructure-hang-guard expired for shared build fixture: elan run <pin> lake build\nstdout:\nA&B";
        unexecuted(dir.path(), Some(reason)).unwrap();
        let s = std::fs::read_to_string(dir.path().join("canonical.trx")).unwrap();
        let doc = roxmltree::Document::parse(&s).unwrap();
        let element = |name: &str| {
            doc.descendants()
                .find(|n| n.tag_name().name() == name)
                .unwrap()
        };
        assert_eq!(
            element("UnitTestResult").attribute("outcome"),
            Some("NotExecuted")
        );
        assert_eq!(element("Counters").attribute("executed"), Some("0"));
        assert_eq!(element("Message").text(), Some(reason));
        assert!(unexecuted(dir.path(), None).is_err());
    }
}
