//! A conversion report as one self-contained HTML page.
//!
//! The page needs no network, scripts or other files, so it can be attached to a bug report or opened offline. It
//! follows the reader's light or dark setting. Its text is English, like the rest of the toolchain's messages.

use std::fmt::Write as _;

use crate::{ChangeKind, FileReport, Report, Target};

/// What the page says about the conversion besides the report itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportPage<'a> {
    /// What was converted, such as a file name. Shown in the title.
    pub source: &'a str,
    /// The playfield the charts were converted to.
    pub target: Target,
}

const STYLE: &str = "\
:root { color-scheme: light dark; --muted: #666; --line: #ddd; --lost: #b3261e; --approx: #8a5a00; \
--cosmetic: #555; }
@media (prefers-color-scheme: dark) { :root { --muted: #aaa; --line: #444; --lost: #f2b8b5; \
--approx: #f5c26b; --cosmetic: #bbb; } }
body { font: 15px/1.5 system-ui, sans-serif; margin: 2rem auto; max-width: 70rem; padding: 0 1rem; }
h1 { font-size: 1.4rem; margin-bottom: 0.25rem; }
p.lead { color: var(--muted); margin-top: 0; }
table { border-collapse: collapse; width: 100%; margin: 0.5rem 0 1.5rem; }
th, td { border-bottom: 1px solid var(--line); padding: 0.5rem; text-align: left; vertical-align: top; }
th { font-weight: 600; }
td.count { font-variant-numeric: tabular-nums; text-align: right; }\n\
h1, td, code { overflow-wrap: anywhere; }\n\
h2 { font-size: 1.1rem; margin: 1.75rem 0 0; }\n\
@media (max-width: 38rem) { body { padding: 0 0.5rem; } th, td { padding: 0.3rem; font-size: 0.85rem; } }
code { font: 13px ui-monospace, monospace; }
h2.lost { color: var(--lost); } h2.approximated { color: var(--approx); } h2.cosmetic { color: var(--cosmetic); }
";

/// Writes the report as an HTML page. The same report always gives the same page.
pub fn render(report: &Report, page: &ReportPage<'_>) -> String {
    render_file(&FileReport::new(report, &[]), page)
}

/// Renders a saved report with the file and transformation diagnostics kept separate from playfield changes.
pub fn render_file(report: &FileReport, page: &ReportPage<'_>) -> String {
    let source = escape(&urg_logging::Redactor::new().redact(page.source));
    let target = match page.target {
        Target::Ring => "the ring",
        Target::Lines => "judgment lines",
    };
    let summary = &report.summary;
    let mut html = String::new();
    html.push_str("<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    html.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    let _ = writeln!(html, "<title>Conversion report: {}</title>", source);
    let _ = writeln!(html, "<style>\n{STYLE}</style>\n</head>\n<body>");
    let _ = writeln!(html, "<h1>Conversion report: {}</h1>", source);
    if summary.source_objects == 0 && summary.target_objects == 0 && report.entries.is_empty() {
        let _ = writeln!(
            html,
            "<p class=\"lead\">No playfield objects were remapped to {target}.</p>"
        );
    } else {
        let _ = writeln!(
            html,
            "<p class=\"lead\">Converted to {target}. {} object(s) became {}.</p>",
            summary.source_objects, summary.target_objects
        );
        html.push_str("<table class=\"summary\">\n<tr><th>Playfield mapping</th><th>Count</th></tr>\n");
        for (label, count) in [
            ("Carried over exactly", summary.exact),
            ("Approximated", summary.approximated),
            ("Lost", summary.lost),
            ("Changed in looks only", summary.cosmetic),
        ] {
            let _ = writeln!(html, "<tr><td>{label}</td><td class=\"count\">{count}</td></tr>");
        }
        html.push_str("</table>\n");
        if report.entries.is_empty() && report.diagnostics.is_empty() {
            html.push_str("<p>No playfield changes were reported.</p>\n");
        }
    }
    if !report.entries.is_empty() {
        html.push_str("<h2>Changes by code</h2>\n<table>\n");
        html.push_str("<tr><th>Code</th><th>Approximated</th><th>Lost</th><th>Cosmetic</th></tr>\n");
        for (code, counts) in crate::changes_by_code(&report.entries) {
            let _ = writeln!(
                html,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                escape(code),
                counts.approximated,
                counts.lost,
                counts.cosmetic
            );
        }
        html.push_str("</table>\n");
    }
    for (kind, class, heading) in [
        (ChangeKind::Lost, "lost", "Lost"),
        (ChangeKind::Approximated, "approximated", "Approximated"),
        (ChangeKind::Cosmetic, "cosmetic", "Changed in looks only"),
    ] {
        let entries: Vec<_> = report.entries.iter().filter(|entry| entry.kind == kind).collect();
        if entries.is_empty() {
            continue;
        }
        let _ = writeln!(html, "<h2 class=\"{class}\">{heading} ({})</h2>", entries.len());
        html.push_str("<table>\n<tr><th>Where</th><th>What changed</th><th>Code</th><th>Made into</th></tr>\n");
        for entry in entries {
            let location = entry
                .diagnostic
                .location
                .as_ref()
                .map_or_else(String::new, ToString::to_string);
            let produced: Vec<String> = entry.produced.iter().map(ToString::to_string).collect();
            let _ = writeln!(
                html,
                "<tr><td>{}</td><td>{}</td><td><code>{}</code></td><td>{}</td></tr>",
                escape(&location),
                escape(&entry.diagnostic.message),
                escape(&entry.diagnostic.code),
                escape(&produced.join(" "))
            );
        }
        html.push_str("</table>\n");
    }
    if !report.diagnostics.is_empty() {
        let count = report.diagnostics.len();
        let _ = writeln!(html, "<h2>Read, transform and write diagnostics ({count})</h2>");
        html.push_str("<table>\n<tr><th>Level</th><th>Where</th><th>Message</th><th>Code</th></tr>\n");
        for diagnostic in &report.diagnostics {
            let location = diagnostic
                .location
                .as_ref()
                .map_or_else(String::new, ToString::to_string);
            let _ = writeln!(
                html,
                "<tr><td>{}</td><td>{}</td><td>{}</td><td><code>{}</code></td></tr>",
                diagnostic.severity,
                escape(&location),
                escape(&diagnostic.message),
                escape(&diagnostic.code),
            );
        }
        html.push_str("</table>\n");
    }
    html.push_str("</body>\n</html>\n");
    html
}

/// Escapes text for use in HTML element content and quoted attribute values.
fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use urg_core::Location;

    use super::*;
    use crate::{ReportEntry, Summary};

    fn page() -> ReportPage<'static> {
        ReportPage {
            source: "<song>.txt",
            target: Target::Lines,
        }
    }

    #[test]
    fn text_from_charts_is_escaped() {
        let mut report = Report::default();
        report.entries.push(ReportEntry::new(
            ChangeKind::Lost,
            "convert.test",
            "a <script>alert('x')</script> & more",
            Location::Path("notes[0]".into()),
        ));
        let html = render(&report, &page());
        assert!(!html.contains("<script>"));
        assert!(html.contains("a &lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt; &amp; more"));
        assert!(html.contains("<title>Conversion report: &lt;song&gt;.txt</title>"));
        assert!(html.contains("<h2 class=\"lost\">Lost (1)</h2>"));
        assert!(!html.contains("Approximated ("), "empty sections are left out");
    }

    #[test]
    fn a_file_only_conversion_shows_escaped_diagnostics_and_does_not_claim_to_be_lossless() {
        let diagnostic =
            urg_core::Diagnostic::warning("writer.a&b", "value <&> \"song\"").at(Location::Path("x</td>".into()));
        let file = FileReport::new(&Report::default(), &[diagnostic]);
        let html = render_file(
            &file,
            &ReportPage {
                source: "author@example.com",
                target: Target::Lines,
            },
        );
        assert!(html.contains("No playfield objects were remapped"));
        assert!(!html.contains("0 object(s) became 0") && !html.contains("Nothing changed"));
        assert!(!html.contains("author@example.com"));
        assert!(html.contains("&lt;email&gt;"));
        assert!(html.contains("writer.a&amp;b"));
        assert!(html.contains("x&lt;/td&gt;"));
        assert!(html.contains("value &lt;&amp;&gt; &quot;song&quot;"));
    }

    #[test]
    fn an_exact_conversion_says_so() {
        let report = Report {
            entries: Vec::new(),
            summary: Summary {
                source_objects: 3,
                target_objects: 3,
                exact: 3,
                ..Summary::default()
            },
            origins: Vec::new(),
            merged: Vec::new(),
            slide_points: Vec::new(),
        };
        let html = render(&report, &page());
        assert!(html.contains("3 object(s) became 3"));
        assert!(html.contains("No playfield changes were reported."));
        assert!(!html.contains("http"), "the page loads nothing");
    }
}
