//! TRX 2010 projection. All three sections traverse the same ordered rows.
use crate::{Outcome, Row, Run, Summary, policy};
use chrono::{DateTime, Local};
use std::{
    fmt::{self, Write as _},
    io::{self, Write},
    time::{Duration, UNIX_EPOCH},
};
use uuid::Uuid;

const LIST: &str = "8c84fa94-04c1-424b-9868-57a2d4851a1d";
const ALL: &str = "19431567-8539-422a-85d7-44ee4e166bda";
const UNIT: &str = "13cdc9d9-ddb5-4fa4-a97d-d965ccfc6d4b";

// References preserve CR and attribute whitespace across XML normalization.
enum Xml<'a> {
    Attribute(&'a str),
    Diagnostic(&'a str),
    // Use literal tabs, line feeds and quotes in VSTest diagnostic elements.
    VstestText(&'a str),
}

impl fmt::Display for Xml<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Self::Attribute(s) | Self::Diagnostic(s) | Self::VstestText(s) => s,
        };
        for c in text.chars() {
            if !matches!(self, Self::Attribute(_)) {
                if let Some(unit) = policy::diagnostic_unit(c as u32) {
                    write!(f, "\\u{unit:04x}")?;
                    continue;
                }
                if let Some((hi, lo)) = policy::diagnostic_pair(c as u32) {
                    write!(f, "\\u{hi:04x}\\u{lo:04x}")?;
                    continue;
                }
            }
            match c {
                '&' => f.write_str("&amp;")?,
                '<' => f.write_str("&lt;")?,
                '>' => f.write_str("&gt;")?,
                '\r' if matches!(self, Self::VstestText(_)) => f.write_str("&#xD;")?,
                _ if matches!(self, Self::VstestText(_)) => f.write_char(c)?,
                '"' => f.write_str("&quot;")?,
                '\'' => f.write_str("&apos;")?,
                '\r' => f.write_str("&#13;")?,
                '\n' => f.write_str("&#10;")?,
                '\t' => f.write_str("&#9;")?,
                _ => f.write_char(c)?,
            }
        }
        Ok(())
    }
}

fn timestamp(t: Duration) -> String {
    let local = DateTime::<Local>::from(UNIX_EPOCH + t);
    format!(
        "{}.{:07}{}",
        local.format("%Y-%m-%dT%H:%M:%S"),
        t.subsec_nanos() / 100,
        local.format("%:z")
    )
}

fn interval(t: Duration) -> String {
    let s = t.as_secs();
    let days = if s >= 86400 {
        format!("{}.", s / 86400)
    } else {
        String::new()
    };
    format!(
        "{days}{:02}:{:02}:{:02}.{:07}",
        s / 3600 % 24,
        s / 60 % 60,
        s % 60,
        t.subsec_nanos() / 100
    )
}

fn result(out: &mut impl Write, row: &Row<'_>, computer: &Xml<'_>) -> io::Result<()> {
    let case = &row.case;
    let execution = row.execution;
    let state = case.outcome.state().label();
    write!(
        out,
        r#"    <UnitTestResult executionId="{execution}" testId="{}" testName="{}" computerName="{computer}" duration="{}" startTime="{}" endTime="{}" testType="{UNIT}" outcome="{state}" testListId="{LIST}" relativeResultsDirectory="{execution}""#,
        case.test_id,
        Xml::Attribute(&case.display_name),
        interval(row.elapsed),
        timestamp(row.start),
        timestamp(row.end)
    )?;
    let output = &case.output;
    let message = case.outcome.message();
    let error_info = message.is_some() || !output.stack_trace.is_empty();
    if !error_info && output.stdout.is_empty() && output.stderr.is_empty() {
        if matches!(case.outcome, Outcome::Passed) {
            return writeln!(out, " />");
        }
        return writeln!(out, ">\n      <Output></Output>\n    </UnitTestResult>");
    }
    writeln!(out, ">\n      <Output>")?;
    if !output.stdout.is_empty() {
        writeln!(
            out,
            "        <StdOut>{}</StdOut>",
            Xml::Diagnostic(&output.stdout)
        )?;
    }
    if !output.stderr.is_empty() {
        writeln!(
            out,
            "        <StdErr>{}</StdErr>",
            Xml::Diagnostic(&output.stderr)
        )?;
    }
    if error_info {
        let diagnostic = if case.outcome.vstest_text() {
            Xml::VstestText
        } else {
            Xml::Diagnostic
        };
        writeln!(out, "        <ErrorInfo>")?;
        if let Some(text) = message {
            writeln!(
                out,
                "          <Message>{}{}</Message>",
                case.outcome.message_prefix(),
                diagnostic(text)
            )?;
        }
        if !output.stack_trace.is_empty() {
            writeln!(
                out,
                "          <StackTrace>{}</StackTrace>",
                diagnostic(&output.stack_trace)
            )?;
        }
        writeln!(out, "        </ErrorInfo>")?;
    }
    writeln!(out, "      </Output>\n    </UnitTestResult>")
}

pub(super) fn write(
    out: &mut impl Write,
    run: &Run<'_>,
    id: Uuid,
    settings: Uuid,
    end: Duration,
    counts: &Summary,
) -> io::Result<()> {
    let computer = Xml::Attribute(&run.computer);
    let start = timestamp(run.started);
    let finish = timestamp(end);
    let date = DateTime::<Local>::from(UNIX_EPOCH + run.started);
    let name = date.format("%Y-%m-%d %H:%M:%S");
    let deployment = date.format("%Y-%m-%d_%H_%M_%S");
    out.write_all(b"\xef\xbb\xbf")?;
    writeln!(
        out,
        r#"<?xml version="1.0" encoding="utf-8"?>
<TestRun id="{id}" name="@{computer} {name}" xmlns="http://microsoft.com/schemas/VisualStudio/TeamTest/2010">
  <Times creation="{start}" queuing="{start}" start="{start}" finish="{finish}" />
  <TestSettings name="default" id="{settings}">
    <Deployment runDeploymentRoot="_{computer}_{deployment}" />
  </TestSettings>
  <Results>"#
    )?;
    for row in &run.rows {
        result(out, row, &computer)?;
    }
    writeln!(out, "  </Results>\n  <TestDefinitions>")?;
    for row in &run.rows {
        let case = &row.case;
        let assembly = case.assembly;
        writeln!(
            out,
            r#"    <UnitTest name="{}" storage="{}.dll" id="{}">
      <Execution id="{}" />
      <TestMethod codeBase="{assembly}.dll" adapterTypeName="executor://xunit/VsTestRunner3/netcore/" className="{}" name="{}" />
    </UnitTest>"#,
            Xml::Attribute(&case.display_name),
            assembly.to_ascii_lowercase(),
            case.test_id,
            row.execution,
            case.class_name,
            case.method_name
        )?;
    }
    writeln!(out, "  </TestDefinitions>\n  <TestEntries>")?;
    for row in &run.rows {
        writeln!(
            out,
            r#"    <TestEntry testId="{}" executionId="{}" testListId="{LIST}" />"#,
            row.case.test_id, row.execution
        )?;
    }
    let Summary {
        total,
        passed,
        failed,
        error,
    } = counts;
    let outcome = counts.label();
    writeln!(
        out,
        r#"  </TestEntries>
  <TestLists>
    <TestList name="Results Not in a List" id="{LIST}" />
    <TestList name="All Loaded Results" id="{ALL}" />
  </TestLists>
  <ResultSummary outcome="{outcome}">
    <Counters total="{total}" executed="{total}" passed="{passed}" failed="{failed}" error="{error}" timeout="0" aborted="0" inconclusive="0" passedButRunAborted="0" notRunnable="0" notExecuted="0" disconnected="0" warning="0" completed="0" inProgress="0" pending="0" />
  </ResultSummary>
</TestRun>"#
    )
}
