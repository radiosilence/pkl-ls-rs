//! Formatting against upstream's own files, and against source meant to break it.
//!
//! `tests/snippets/format` is what `pkl format` is tested with; the rest are the promises an editor
//! relies on: formatting twice changes nothing, no token is lost, and no source panics.

use std::{fs, path::Path, thread};

use pkl_ls::format::{GrammarVersion, SyntaxError, format};

const SNIPPETS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snippets/format");
const STDLIB: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/stdlib");

/// The `.pkl` files of a directory as names and contents, in order of name.
fn pkl_files(directory: impl AsRef<Path>) -> Vec<(String, String)> {
    let mut files: Vec<_> = fs::read_dir(directory)
        .expect("the directory is in the repository")
        .map(|entry| entry.expect("the directory is readable").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "pkl"))
        .map(|path| {
            let source = fs::read_to_string(&path).expect("the file is UTF-8");
            (path.display().to_string(), source)
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no Pkl files to test with");
    files
}

fn latest(source: &str) -> Result<String, SyntaxError> {
    format(source, GrammarVersion::V2)
}

fn message(source: &str) -> String {
    latest(source)
        .expect_err("the source is not valid")
        .to_string()
}

/// The characters formatting has to keep: all but space, commas and semicolons.
fn significant(source: &str) -> Vec<char> {
    source
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, ',' | ';'))
        .collect()
}

/// The same in whatever order, since imports and modifiers are sorted.
fn sorted_significant(source: &str) -> Vec<char> {
    let mut characters = significant(source);
    characters.sort_unstable();
    characters
}

/// Formats on a thread with the stack Rust gives a thread by default.
fn format_on_small_stack(source: String) -> Result<String, SyntaxError> {
    thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || latest(&source))
        .expect("the thread starts")
        .join()
        .expect("formatting does not panic")
}

/// If `source` can be formatted at all, the result keeps its tokens and can be formatted again.
fn assert_sound(source: &str) {
    for version in [GrammarVersion::V1, GrammarVersion::V2] {
        let Ok(formatted) = format(source, version) else {
            continue;
        };
        assert_eq!(
            sorted_significant(source),
            sorted_significant(&formatted),
            "tokens changed\n--- source\n{source}\n--- formatted\n{formatted}"
        );
        if let Err(error) = format(&formatted, version) {
            panic!("{error}\n--- source\n{source}\n--- formatted\n{formatted}");
        }
    }
}

#[test]
fn every_snippet_formats_as_upstream_formats_it() {
    let outputs = pkl_files(format!("{SNIPPETS}/output"));
    for (input, output) in pkl_files(format!("{SNIPPETS}/input")).iter().zip(&outputs) {
        let formatted = latest(&input.1).unwrap_or_else(|error| panic!("{}: {error}", input.0));
        assert_eq!(output.1, formatted, "{}", input.0);
    }
}

#[test]
fn formatting_the_output_again_changes_nothing() {
    for (name, source) in pkl_files(format!("{SNIPPETS}/output")) {
        assert_eq!(latest(&source).as_ref(), Ok(&source), "{name}");
    }
}

#[test]
fn formatting_the_standard_library_twice_is_formatting_it_once() {
    for (name, source) in pkl_files(STDLIB) {
        for version in [GrammarVersion::V1, GrammarVersion::V2] {
            let once = format(&source, version).unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(format(&once, version).as_ref(), Ok(&once), "{name}");
        }
    }
}

#[test]
fn every_token_survives_formatting() {
    for (name, source) in pkl_files(format!("{SNIPPETS}/input"))
        .into_iter()
        .chain(pkl_files(STDLIB))
    {
        let formatted = latest(&source).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            sorted_significant(&source),
            sorted_significant(&formatted),
            "{name}"
        );
        // Files whose imports or modifiers are not already in order.
        if ![
            "imports.pkl",
            "line-breaks.pkl",
            "line-breaks2.pkl",
            "modifiers.pkl",
        ]
        .iter()
        .any(|reordered| name.ends_with(reordered))
        {
            assert_eq!(significant(&source), significant(&formatted), "{name}");
        }
    }
}

#[test]
fn a_multiline_string_must_start_on_a_new_line() {
    assert_eq!(
        message("foo = \"\"\"line1\n  line 2\n  \"\"\""),
        "The content of a multi-line string must begin on a new line."
    );
}

#[test]
fn a_multiline_string_must_end_on_a_new_line() {
    let expected = "The closing delimiter of a multi-line string must begin on a new line.";
    assert_eq!(message("foo = \"\"\"\n  line1\n  line 2\"\"\""), expected);
    assert_eq!(message("foo = \"\"\"\n  \\(bar)  \"\"\""), expected);
}

#[test]
fn a_multiline_string_must_be_indented_as_far_as_its_last_line() {
    assert_eq!(
        message("foo = \"\"\"\n  line1\nline 2\n  \"\"\""),
        "Line must match or exceed indentation of the String's last line."
    );
}

#[test]
fn a_file_of_only_whitespace_formats_to_a_newline() {
    for source in ["", ";;;", "\n", "\n\n\n", "\t"] {
        assert_eq!(latest(source).as_deref(), Ok("\n"), "{source:?}");
    }
}

#[test]
fn space_around_a_property_is_normalised() {
    assert_eq!(latest("  x  =  42").as_deref(), Ok("x = 42\n"));
}

#[test]
fn trailing_commas_are_only_written_for_grammars_that_allow_them() {
    let argument = "a".repeat(60);
    let source = format!("x = foo({argument}, {argument})");
    let expected = |comma| format!("x =\n  foo(\n    {argument},\n    {argument}{comma}\n  )\n");
    assert_eq!(format(&source, GrammarVersion::V1), Ok(expected("")));
    assert_eq!(format(&source, GrammarVersion::V2), Ok(expected(",")));
}

#[test]
fn an_error_covers_the_bytes_at_fault() {
    let error = latest("naïve = 1\nx = \"é\" )\n").expect_err("a parenthesis is unopened");
    assert_eq!(&"naïve = 1\nx = \"é\" )\n"[error.start..error.end], ")");
    assert_eq!(
        error.message,
        "Invalid token at position. Expected a class, typealias, method, or property."
    );
}

#[test]
fn a_comment_never_swallows_the_code_after_it() {
    for (source, expected) in [
        (
            "x {\n  local // c\n  foo = 1\n}",
            "x {\n  // c\n  local foo = 1\n}\n",
        ),
        (
            "x = foo // c\n  .bar().qux",
            "x =\n  foo // c\n    .bar()\n    .qux\n",
        ),
        ("x = \"\\(foo // c\n)\"", "x =\n  \"\\(foo // c\n  )\"\n"),
        (
            "x =\n  \"\"\"\n  a \\( // c\n  foo)\n  \"\"\"",
            "x =\n  \"\"\"\n  a \\( // c\nfoo)\n  \"\"\"\n",
        ),
    ] {
        assert_eq!(latest(source).as_deref(), Ok(expected), "{source}");
    }
}

#[test]
fn tokens_that_would_be_read_as_one_stay_apart() {
    for (source, expected) in [
        ("a = ! !b", "a = ! !b\n"),
        ("a: Int? ?", "a: Int? ?\n"),
        (
            "y = x is Foo?\n  .implies(z)",
            "y = x is Foo? .implies(z)\n",
        ),
        (
            "y = x as Foo?\n  .bar.map((it) -> it).filter((it) -> it)",
            "y =\n  x as Foo? .bar\n    .map((it) -> it)\n    .filter((it) -> it)\n",
        ),
    ] {
        let formatted = latest(source);
        assert_eq!(formatted.as_deref(), Ok(expected), "{source}");
        assert_eq!(latest(expected).as_deref(), Ok(expected), "{source}");
    }
}

#[test]
fn a_comparison_never_becomes_type_arguments() {
    for source in ["x = foo(a < b, c >\n  (d))", "x = a\n  < b > (c)"] {
        let error = message(source);
        assert!(error.starts_with("Formatting would turn"), "{error}");
    }
    assert_eq!(latest("x = a < b").as_deref(), Ok("x = a < b\n"));
}

#[test]
fn a_comment_before_the_first_parameter_is_where_pkl_puts_it() {
    let name = "a".repeat(90);
    for (source, expected) in [
        (
            format!("function f(\n// c\n{name}) = 1"),
            format!("function f(\n// c\n  {name},\n) = 1\n"),
        ),
        (
            format!("x = (\n// c\n{name}) -> 1"),
            format!("x = (\n  // c\n  {name},\n) -> 1\n"),
        ),
    ] {
        assert_eq!(latest(&source), Ok(expected), "{source}");
    }
}

#[test]
fn members_with_a_comment_between_them_stay_apart() {
    for (source, expected) in [
        (
            "x { a = b /* c */; [0] = 1 }",
            "x { a = b /* c */; [0] = 1 }\n",
        ),
        ("x { a; /* c */ (b) }", "x { a /* c */; (b) }\n"),
        ("x { a; /* c */ -1 }", "x { a /* c */; -1 }\n"),
        ("x { /* c */ -1 }", "x { /* c */ -1 }\n"),
    ] {
        assert_eq!(latest(source).as_deref(), Ok(expected), "{source}");
    }
}

#[test]
fn a_semicolon_after_an_import_is_dropped() {
    assert_eq!(
        latest("import \"b\"; // c\nimport \"a\";\n;import \"c\"").as_deref(),
        Ok("import \"a\"\nimport \"b\" // c\nimport \"c\"\n")
    );
}

#[test]
fn numbers_in_imports_sort_by_value() {
    assert_eq!(
        latest("import \"a10\"\nimport \"a9\"\nimport \"a1c\"\nimport \"a001\"\nimport \"a1b\"")
            .as_deref(),
        Ok("import \"a001\"\nimport \"a1b\"\nimport \"a1c\"\nimport \"a9\"\nimport \"a10\"\n")
    );
}

#[test]
fn deep_nesting_formats_or_is_an_error_but_never_overflows_the_stack() {
    let shapes: [(&str, &str, &str, &str); 9] = [
        ("x = ", "(", "1", ")"),
        ("x: ", "List<", "Int", ">"),
        ("x ", "{ y ", "{}", " }"),
        ("x = ", "\"\\(", "1", ")\""),
        ("x = ", "if (a) b else ", "c", ""),
        ("x = ", "let (a = 1) ", "a", ""),
        ("x = ", "(a) -> ", "a", ""),
        ("x = ", "a ?? ", "a", ""),
        ("x: ", "A(new { y: ", "Int", " = 1 })"),
    ];
    for (before, open, middle, close) in shapes {
        let nest = |depth: usize| {
            let (open, close) = (open.repeat(depth), close.repeat(depth));
            format_on_small_stack(format!("{before}{open}{middle}{close}"))
        };
        assert!(nest(50).is_ok(), "{open}: {:?}", nest(50));
        for depth in [100, 200, 400, 800, 1_600] {
            // Either answer will do; the thread must live to give it.
            let _ = nest(depth);
        }
        let error = nest(10_000).expect_err("nested ten thousand deep");
        assert!(
            error.message.contains("nested too deeply"),
            "{open}: {error}"
        );
    }
}

#[test]
fn long_chains_format_or_are_an_error_but_never_overflow_the_stack() {
    let chain = |before: &str, link: &str, after: &str| {
        format_on_small_stack(format!("{before}{}{after}", link.repeat(100_000)))
    };
    assert!(chain("x = ", "1 + ", "1").is_ok());
    assert!(chain("x = a", ".b", "").is_ok());
    for (before, link) in [
        ("x = a", "[1]"),
        ("x: Int", "(isPositive)"),
        ("x: Int", "? "),
        ("x = a", "!!"),
        ("x = (a)", "{}"),
    ] {
        let error = chain(before, link, "").expect_err("nested a hundred thousand deep");
        assert!(
            error.message.contains("nested too deeply"),
            "{link}: {error}"
        );
    }
}

/// Snippets which between them use most of the grammar, and are short enough to format thousands
/// of times.
const VARIED: [&str; 9] = [
    "comment-interleaved.pkl",
    "expr-chain-grouping.pkl",
    "imports.pkl",
    "method-call-trailing-lambdas.pkl",
    "module-definitions.pkl",
    "multi-line-strings.pkl",
    "object-members.pkl",
    "string-interpolation.pkl",
    "when.pkl",
];

fn varied_sources() -> impl Iterator<Item = String> {
    VARIED.iter().map(|name| {
        fs::read_to_string(format!("{SNIPPETS}/input/{name}")).expect("the snippet exists")
    })
}

#[test]
fn every_prefix_of_a_file_formats_or_is_an_error() {
    for source in varied_sources() {
        for (end, _) in source.char_indices() {
            assert_sound(&source[..end]);
        }
    }
}

#[test]
fn a_comment_can_go_between_any_two_characters() {
    for source in varied_sources() {
        for (at, _) in source.char_indices() {
            for comment in [" /* c */ ", " // c\n", ";"] {
                assert_sound(&format!("{}{comment}{}", &source[..at], &source[at..]));
            }
        }
    }
}

#[test]
fn any_mutation_of_a_file_formats_or_is_an_error() {
    const FRAGMENTS: [&str; 40] = [
        "(", ")", "{", "}", "[", "]", "[[", "]]", "<", ">", "\"", "\"\"\"", "\\(", "\\", "#", "#!",
        "/*", "*/", "//", "///", ";", ",", "->", "=", ":", "|", "?", "*", "@", ".", "...", "\r\n",
        "\n", "\t", "é", "𝒳", "\u{3000}", "0x", "new ", "local ",
    ];
    // xorshift, seeded so that a failure replays.
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut below = |limit: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state % limit as u64).expect("below a usize")
    };
    for source in varied_sources() {
        let characters: Vec<char> = source.chars().collect();
        for _ in 0..1_500 {
            let mut mutated = characters.clone();
            for _ in 0..=below(3) {
                let at = below(mutated.len());
                match below(3) {
                    0 => {
                        mutated.splice(at..at, FRAGMENTS[below(FRAGMENTS.len())].chars());
                    }
                    1 => {
                        let end = (at + 1 + below(8)).min(mutated.len());
                        mutated.drain(at..end);
                    }
                    _ => {
                        let other = below(mutated.len());
                        mutated.swap(at, other);
                    }
                }
            }
            assert_sound(&String::from_iter(mutated));
        }
    }
}
