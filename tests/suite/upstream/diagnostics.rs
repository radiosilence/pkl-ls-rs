//! What is reported about each snippet, shown under the lines it is about.

use std::fmt::Write;

use pkl_ls::{
    analysis::Analysis,
    diagnostics::{self, Diagnostic},
    syntax::Encoding,
    workspace::{File, Place, Workspace},
};

use super::snippets;

#[test]
fn every_problem_is_reported() {
    snippets::check("diagnostics", |path, _| {
        let workspace = Workspace::new(Vec::new());
        let file = workspace.module(&Place::disk(path)).unwrap();
        let analysis = Analysis::new(&workspace, file);
        render(file, &diagnostics::check(&analysis, file))
    });
}

fn render(file: &File, problems: &[Diagnostic<'_>]) -> String {
    let mut output = String::new();
    for (line, text) in file.text().split('\n').enumerate() {
        let shown: Vec<_> = problems
            .iter()
            .filter_map(|problem| render_on(file, problem, line))
            .collect();
        writeln!(output, " {text}").unwrap();
        if !shown.is_empty() {
            writeln!(output, "{}", shown.join("\n")).unwrap();
        }
    }
    output
}

/// What there is to show of a problem below a line.
fn render_on(file: &File, problem: &Diagnostic<'_>, line: usize) -> Option<String> {
    let range = file.range(problem.range.clone(), Encoding::Utf16);
    let (first, last) = (range.start.line as usize, range.end.line as usize);
    if !(first..=last).contains(&line) {
        return None;
    }
    let width = file.lines.line_range(file.text(), line).len();
    let start = if line == first {
        range.start.character as usize
    } else {
        0
    };
    let end = if line == last {
        range.end.character as usize
    } else {
        width
    };
    let mut shown = " ".repeat(start + 1) + &"^".repeat(end - start);
    if line == last {
        let mut message = problem
            .message
            .lines()
            .filter(|line| !line.trim().is_empty());
        let first = message.next().unwrap_or_default();
        write!(shown, "\n| {:?}: {first}", problem.severity).unwrap();
        for line in message {
            write!(shown, "\n| {line}").unwrap();
        }
    }
    Some(shown)
}
