//! Permutation tests for every rule.
//!
//! Each folder of fixtures lists source variants (simple, complex,
//! whitespace-heavy, multi-line, ...) that must all produce the same number
//! of findings for one rule. Every variant is then re-run under layout
//! transformations that must not change the result:
//!
//! * line-preserving ones (CRLF, tabs, two-space indentation, trailing
//!   whitespace, no final newline, comments after block headers) must report
//!   the same lines and messages;
//! * line-shifting ones (a module preamble, doubled blank lines) must report
//!   the same messages.
//!
//! Every positive variant is also checked against each suppression comment
//! form, against `[rules]` disabling, and against `--strict` re-enabling.

use super::fixtures::{fixture, fixtures_in, pairs_of, statements_of, Fixture};
use super::*;
use std::sync::LazyLock;

/// What a source must report when it is saved as `path`.
#[derive(Clone, Copy)]
struct Case {
    code: &'static str,
    path: &'static str,
    expected: usize,
}

type Transform = fn(&str) -> Option<String>;

/// Transformations that keep every statement on its original line.
const LINE_PRESERVING: &[(&str, Transform)] = &[
    ("crlf", |s| Some(s.replace('\n', "\r\n"))),
    ("tabs", |s| {
        Some(map_indentation(s, |n| {
            "\t".repeat(n / 4) + &" ".repeat(n % 4)
        }))
    }),
    ("two-space", |s| {
        Some(map_indentation(s, |n| " ".repeat(n / 2 + n % 2)))
    }),
    ("trailing-whitespace", |s| {
        Some(map_lines(s, |line| {
            if line.trim().is_empty() || line.ends_with('\\') {
                line.to_string()
            } else {
                format!("{line}   ")
            }
        }))
    }),
    ("no-final-newline", |s| {
        Some(s.trim_end_matches('\n').to_string())
    }),
    ("header-comments", |s| {
        Some(map_lines(s, |line| {
            let trimmed = line.trim_start();
            let header = [
                "def ",
                "async def ",
                "class ",
                "if ",
                "elif ",
                "else:",
                "try:",
                "for ",
                "with ",
            ]
            .iter()
            .any(|keyword| trimmed.starts_with(keyword));
            if header && line.ends_with(':') {
                format!("{line}  # layout comment")
            } else {
                line.to_string()
            }
        }))
    }),
];

/// Transformations that move statements to other lines.
const LINE_SHIFTING: &[(&str, Transform)] = &[
    ("preamble", |s| {
        static PREAMBLE: LazyLock<String> = LazyLock::new(|| fixture("templates/preamble"));
        Some(format!("{}\n{s}", *PREAMBLE))
    }),
    ("blank-lines", |s| {
        Some(map_lines(s, |line| {
            if line.ends_with('\\') {
                line.to_string()
            } else {
                format!("{line}\n")
            }
        }))
    }),
];

fn map_lines(source: &str, f: impl Fn(&str) -> String) -> String {
    let mut out = source.lines().map(f).collect::<Vec<_>>().join("\n");
    if source.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn map_indentation(source: &str, f: impl Fn(usize) -> String) -> String {
    map_lines(source, |line| {
        let content = line.trim_start_matches(' ');
        let width = line.len() - content.len();
        format!("{}{content}", f(width))
    })
}

fn analyze_code(case: Case, source: &str, config: &Config, strict: bool) -> Vec<Finding> {
    analyze(Path::new(case.path), source, config, strict)
        .into_iter()
        .filter(|finding| finding.code == case.code)
        .collect()
}

fn describe(findings: &[Finding]) -> String {
    findings
        .iter()
        .map(|f| format!("{}:{} {}", f.line, f.column, f.message))
        .collect::<Vec<_>>()
        .join("; ")
}

fn lines_of(findings: &[Finding]) -> Vec<usize> {
    let mut lines = findings.iter().map(|f| f.line).collect::<Vec<_>>();
    lines.sort_unstable();
    lines
}

fn messages_of(findings: &[Finding]) -> Vec<String> {
    let mut messages = findings
        .iter()
        .map(|f| f.message.clone())
        .collect::<Vec<_>>();
    messages.sort();
    messages
}

/// The messages, with the code on a line in place of each line number. Adding lines
/// changes the numbers, but not the code that they must point at.
fn messages_quoting_lines(findings: &[Finding], source: &str) -> Vec<String> {
    let lines = source.lines().collect::<Vec<_>>();
    let quote = |message: String| {
        let mut parts = message.split("line ");
        let mut out = parts.next().unwrap_or_default().to_string();
        for part in parts {
            let digits = part.chars().take_while(char::is_ascii_digit).count();
            let (number, rest) = part.split_at(digits);
            let code = number
                .parse()
                .map_or("", |row: usize| lines[row - 1].trim());
            out.push_str(&format!("line <{code}>{rest}"));
        }
        out
    };
    messages_of(findings).into_iter().map(quote).collect()
}

/// Whether line `row` (0-based) of `source` ends in a real comment containing
/// `marker`, rather than the marker landing inside a string literal.
fn has_comment_on_row(source: &str, row: usize, marker: &str) -> bool {
    let mut parser = TsParser::new();
    parser
        .set_language(&tree_sitter_python::LANGUAGE.into())
        .unwrap();
    let tree = parser.parse(source, None).unwrap();
    let mut comments = Vec::new();
    collect_comments_on_row(tree.root_node(), row, source, &mut comments);
    comments.iter().any(|comment| comment.contains(marker))
}

fn suppression_comments(code: &str) -> Vec<(String, bool)> {
    let name = rule(code).name;
    let other = if code == "STY-001" {
        "API-005"
    } else {
        "STY-001"
    };
    vec![
        ("# noqa".into(), true),
        ("# NOQA".into(), true),
        ("#noqa".into(), true),
        (format!("# noqa: {code}"), true),
        (format!("# noqa:{other},{code}"), true),
        ("# noqa: E501".into(), false),
        (format!("# colint: ignore[{code}]"), true),
        (format!("# colint: ignore[{name}]"), true),
        (
            format!("#colint:ignore[ {} ]", code.to_ascii_lowercase()),
            true,
        ),
        (format!("# colint: ignore[{other}, {name}]"), true),
        (format!("# colint: ignore[{other}]"), false),
    ]
}

fn check_variant(case: Case, fixture: &Fixture, failures: &mut Vec<String>) {
    let Fixture { name, source } = fixture;
    let config = Config::default();
    let fail = |failures: &mut Vec<String>, what: &str, src: &str, got: &[Finding]| {
        failures.push(format!(
            "[{name} as {}, {} expected {}] {what}\n--- source ---\n{src}--- findings: {}\n",
            case.path,
            case.code,
            case.expected,
            describe(got)
        ));
    };

    let baseline = analyze_code(case, source, &config, false);
    if baseline.len() != case.expected {
        fail(failures, "baseline", source, &baseline);
        return;
    }

    for (layout, transform) in LINE_PRESERVING {
        let Some(transformed) = transform(source) else {
            continue;
        };
        let got = analyze_code(case, &transformed, &config, false);
        if got.len() != case.expected
            || lines_of(&got) != lines_of(&baseline)
            || messages_of(&got) != messages_of(&baseline)
        {
            fail(failures, &format!("transform {layout}"), &transformed, &got);
        }
    }
    for (layout, transform) in LINE_SHIFTING {
        let Some(transformed) = transform(source) else {
            continue;
        };
        let got = analyze_code(case, &transformed, &config, false);
        if got.len() != case.expected
            || messages_quoting_lines(&got, &transformed)
                != messages_quoting_lines(&baseline, source)
        {
            fail(failures, &format!("transform {layout}"), &transformed, &got);
        }
    }

    if case.expected == 0 {
        return;
    }

    let disabled = Config {
        rules: HashMap::from([(case.code.to_string(), false)]),
        ..Config::default()
    };
    let got = analyze_code(case, source, &disabled, false);
    if !got.is_empty() {
        fail(failures, "disabled in [rules]", source, &got);
    }
    let got = analyze_code(case, source, &disabled, true);
    if got.len() != case.expected {
        fail(failures, "--strict re-enables", source, &got);
    }

    let mut rows = baseline.iter().map(|f| f.line - 1).collect::<Vec<_>>();
    rows.dedup();
    for row in rows {
        for (comment, suppresses) in suppression_comments(case.code) {
            let lines = source.lines().collect::<Vec<_>>();
            if lines[row].ends_with('\\') {
                continue;
            }
            let mut edited = lines.clone();
            let line = format!("{}  {comment}", lines[row]);
            edited[row] = &line;
            let edited = edited.join("\n") + "\n";
            if !has_comment_on_row(&edited, row, comment.trim_start_matches('#').trim()) {
                continue;
            }
            let remaining = analyze_code(case, &edited, &config, false)
                .into_iter()
                .filter(|f| f.line == row + 1)
                .collect::<Vec<_>>();
            if suppresses != remaining.is_empty() {
                fail(
                    failures,
                    &format!(
                        "suppression `{comment}` should {}suppress line {}",
                        if suppresses { "" } else { "not " },
                        row + 1
                    ),
                    &edited,
                    &remaining,
                );
            }
        }
    }
}

/// Checks folders of a rule's fixtures against the number of findings that each
/// file must give.
fn run(code: &'static str, path: &'static str, folders: &[(&str, usize)]) {
    let mut failures = Vec::new();
    for (folder, expected) in folders {
        let case = Case {
            code,
            path,
            expected: *expected,
        };
        for fixture in fixtures_in(&format!("{code}/{folder}")) {
            check_variant(case, &fixture, &mut failures);
        }
    }
    assert_no_failures(&failures);
}

fn assert_no_failures(failures: &[String]) {
    assert!(
        failures.is_empty(),
        "{} permutation failure(s):\n\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Checks that private definitions are only reported with `checked`, which must
/// turn off the setting that skips them.
fn check_private(code: &'static str, checked: &Config) {
    let mut failures = Vec::new();
    for fixture in fixtures_in(&format!("{code}/good/private")) {
        let case = |expected| Case {
            code,
            path: "app.py",
            expected,
        };
        check_variant(case(0), &fixture, &mut failures);
        let findings = analyze_code(case(1), &fixture.source, checked, false);
        assert_eq!(1, findings.len(), "{}", fixture.name);
    }
    assert_no_failures(&failures);
}

/// The folder of a fixture must say what to expect from it. Templates are neither
/// good nor bad until they are filled in.
#[test]
fn every_fixture_is_in_a_folder_that_names_its_outcome() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for entry in WalkDir::new(&root) {
        let entry = entry.expect("readable entry");
        let path = entry
            .path()
            .strip_prefix(&root)
            .expect("path below the root");
        if !path.extension().is_some_and(|extension| extension == "py") {
            continue;
        }
        let folders = path
            .components()
            .filter(|part| {
                ["good", "bad", "templates"]
                    .iter()
                    .any(|name| part.as_os_str() == *name)
            })
            .count();
        assert_eq!(
            1,
            folders,
            "{} must be in good, bad, or templates",
            path.display()
        );
    }
}

const GOOD: (&str, usize) = ("good", 0);
const BAD: (&str, usize) = ("bad", 1);
const BAD_TWICE: (&str, usize) = ("bad/two_findings", 2);

#[test]
fn api002_skips_test_functions_in_test_files_only() {
    run("API-002", "test_app.py", &[("good/test_files", 0)]);
    run("API-002", "app.py", &[("good/test_files", 1)]);
}

// API-001 predicate-in-function ---------------------------------------------

#[test]
fn api001_permutations() {
    run("API-001", "app.py", &[BAD, GOOD]);
}

#[test]
fn api001_messages_name_every_check() {
    let one = "let the caller check that first";
    let several = "let the caller make these checks first, in this order";
    for (name, checks, advice) in [
        ("guard_clause", "when `not value`", one),
        ("return_none", "when `value is None`", one),
        ("only_if", "unless `value.returned`", one),
        ("only_if_with_result", "unless `value`", one),
        // These stop at the first branch that does or decides something.
        ("guard_then_work_then_elif_guard", "when `other`", one),
        ("guard_then_result", "when `value is None`", one),
        ("guard_then_validator", "when `value is None`", one),
        // Moving one check exposes the next.
        (
            "guard_then_guard",
            "when `not value` (line 2) or when `not other` (line 5)",
            several,
        ),
        (
            "guard_then_elif_guard",
            "when `other` (line 2) or when `not value` (line 4)",
            several,
        ),
        (
            "guard_then_elif_guard_and_else",
            "when `other` (line 2) or when `not value` (line 4)",
            several,
        ),
        (
            "guard_then_guard_in_else",
            "when `other` (line 2) or when `not value` (line 5)",
            several,
        ),
        (
            "guard_then_only_if",
            "when `not value` (line 2) or unless `other` (line 4)",
            several,
        ),
        (
            "with_elif",
            "when `not value` (line 2) or unless `value > 1` (line 4)",
            several,
        ),
        (
            "nested_only_ifs",
            "unless `value` (line 2) or unless `other` (line 3)",
            several,
        ),
        (
            "only_if_then_guard",
            "unless `value` (line 2) or when `not other` (line 3)",
            several,
        ),
        (
            "every_kind_of_check",
            "when `not user` (line 3), when `not items` (line 5), when `other` (line 8), \
             unless `user.active` (line 11), or unless `user.name` (line 12)",
            several,
        ),
        // Conditions stay short and on one line.
        ("loose_whitespace", "when `not value`", one),
        ("continued_condition", "when `not value and other`", one),
        ("multiline_condition", "when `not value and other`", one),
        (
            "commented_condition",
            "when `not value and check(other, \"a  b\",)`",
            one,
        ),
        ("long_condition", "when the condition on line 2 is met", one),
        (
            "long_condition_then_guard",
            "when the condition on line 2 is met or when `not value` (line 4)",
            several,
        ),
        (
            "multiline_string_condition",
            "when the condition on line 2 is met",
            one,
        ),
    ] {
        let case = Case {
            code: "API-001",
            path: "app.py",
            expected: 1,
        };
        let source = fixture(&format!("API-001/bad/{name}"));
        let findings = analyze_code(case, &source, &Config::default(), false);
        assert_eq!(
            vec![format!("`run` does nothing {checks}; {advice}")],
            messages_of(&findings),
            "{name}"
        );
    }
}

#[test]
fn api001_private_definitions_are_only_checked_on_request() {
    let checked = Config {
        api001_skip_private_definitions: false,
        ..Config::default()
    };
    check_private("API-001", &checked);
}

// API-002 loft-from-caller --------------------------------------------------

/// The function that receives a template's value, by the template's folder.
const API002_CONSUMERS: &[(&str, Option<&str>)] = &[
    ("passed_to_consume", Some("consume")),
    ("used_in_place", None),
];

const fn api002(expected: usize) -> Case {
    Case {
        code: "API-002",
        path: "app.py",
        expected,
    }
}

fn api002_checking_private_definitions() -> Config {
    Config {
        api002_skip_private_definitions: false,
        ..Config::default()
    }
}

/// Lookups of one hard-coded value, each with the value that the message names.
fn api002_values() -> Vec<(String, String)> {
    [
        named_as_written("API-002/bad/snippets/one_value"),
        pairs_of("API-002/bad/snippets/unusual_spelling"),
    ]
    .concat()
}

/// The same as `api002_values`, along with lookups that call something.
fn api002_lookups() -> Vec<(String, String)> {
    let calls = named_as_written("API-002/bad/snippets/one_value_through_calls");
    [api002_values(), calls].concat()
}

fn named_as_written(snippets: &str) -> Vec<(String, String)> {
    statements_of(snippets)
        .into_iter()
        .map(|lookup| (lookup.clone(), lookup))
        .collect()
}

fn without_values(lookups: Vec<(String, String)>) -> Vec<String> {
    lookups.into_iter().map(|(lookup, _)| lookup).collect()
}

/// The message for `thing`, when it is only used to get `value`.
fn api002_message(value: &str, consumer: Option<&str>) -> String {
    let consumer = consumer.map_or(String::new(), |name| format!(" for `{name}`"));
    format!("parameter `thing` is only used to get `{value}`{consumer}; let the caller pass that value instead")
}

/// Checks that `fixture` gives one finding, with this message.
fn check_api002_message(fixture: &Fixture, message: &str, failures: &mut Vec<String>) {
    check_variant(api002(1), fixture, failures);
    let findings = analyze_code(api002(1), &fixture.source, &Config::default(), false);
    let messages = messages_of(&findings);
    if messages != [message] {
        failures.push(format!(
            "[{}] expected {message:?}, got {messages:?}\n{}",
            fixture.name, fixture.source
        ));
    }
}

fn check_api002_is_silent(fixture: &Fixture, failures: &mut Vec<String>) {
    let findings = analyze_code(api002(0), &fixture.source, &Config::default(), false);
    if !findings.is_empty() {
        failures.push(format!(
            "[{}] {}\n{}",
            fixture.name,
            describe(&findings),
            fixture.source
        ));
    }
}

#[test]
fn api002_permutations() {
    run("API-002", "app.py", &[BAD, GOOD]);
}

#[test]
fn api002_lookups_are_reported_in_every_position() {
    let mut failures = Vec::new();
    for (folder, consumer) in API002_CONSUMERS {
        for template in fixtures_in(&format!("API-002/templates/one_use/{folder}")) {
            for (lookup, value) in api002_lookups() {
                let fixture = template.with("VALUE", &lookup);
                check_api002_message(&fixture, &api002_message(&value, *consumer), &mut failures);
            }
        }
    }
    assert_no_failures(&failures);
}

#[test]
fn api002_other_uses_are_never_reported() {
    let mut failures = Vec::new();
    for (folder, _) in API002_CONSUMERS {
        for template in fixtures_in(&format!("API-002/templates/one_use/{folder}")) {
            for lookup in statements_of("API-002/good/snippets/not_one_value") {
                check_variant(api002(0), &template.with("VALUE", &lookup), &mut failures);
            }
        }
    }
    assert_no_failures(&failures);
}

#[test]
fn api002_reports_the_fixed_part_of_a_partly_computed_lookup() {
    let mut failures = Vec::new();
    for template in fixtures_in("API-002/templates/one_use/passed_to_consume") {
        for (lookup, value) in pairs_of("API-002/bad/snippets/partly_computed") {
            // `consume` receives something else than the value to pass.
            check_api002_message(
                &template.with("VALUE", &lookup),
                &api002_message(&value, None),
                &mut failures,
            );
        }
    }
    assert_no_failures(&failures);
}

/// Checks templates that change `placeholder` instead of using its value.
fn check_api002_changes(templates: &str, placeholder: &str, snippets: &str) {
    let mut failures = Vec::new();
    for template in fixtures_in(&format!("API-002/templates/{templates}")) {
        for target in statements_of(&format!("API-002/good/snippets/{snippets}")) {
            check_variant(
                api002(0),
                &template.with(placeholder, &target),
                &mut failures,
            );
        }
        for (target, value) in pairs_of(&format!("API-002/bad/snippets/{snippets}")) {
            check_api002_message(
                &template.with(placeholder, &target),
                &api002_message(&value, None),
                &mut failures,
            );
        }
    }
    assert_no_failures(&failures);
}

#[test]
fn api002_writes_only_need_the_part_that_they_change() {
    check_api002_changes("write", "TARGET", "writes");
}

#[test]
fn api002_actions_only_need_the_part_that_they_act_on() {
    check_api002_changes("action", "ACTION", "actions");
}

#[test]
fn api002_private_definitions_are_only_checked_on_request() {
    check_private("API-002", &api002_checking_private_definitions());
}

#[test]
fn api002_private_definitions_may_use_a_value_in_any_way() {
    let checked = api002_checking_private_definitions();
    let one_value = without_values(api002_values());
    let calls = statements_of("API-002/bad/snippets/one_value_through_calls");
    let bad_writes = without_values(pairs_of("API-002/bad/snippets/writes"));
    let good_writes = statements_of("API-002/good/snippets/writes");
    let bad_actions = without_values(pairs_of("API-002/bad/snippets/actions"));
    let good_actions = statements_of("API-002/good/snippets/actions");
    for (templates, placeholder, values, expected) in [
        ("one_use/passed_to_consume", "VALUE", &one_value, 1),
        ("one_use/used_in_place", "VALUE", &one_value, 1),
        ("one_use/used_in_place", "VALUE", &calls, 1),
        ("write", "TARGET", &bad_writes, 1),
        ("write", "TARGET", &good_writes, 0),
        ("action", "ACTION", &bad_actions, 1),
        ("action", "ACTION", &good_actions, 0),
    ] {
        for template in fixtures_in(&format!("API-002/templates/{templates}")) {
            for value in values {
                let Fixture { name, source } = template.with(placeholder, value);
                let mut private = vec![source.replace("def run(", "def _run(")];
                if source.contains("class Runner:") {
                    private.push(source.replace("class Runner:", "class _Runner:"));
                }
                for source in private {
                    // `--strict` turns rules on, but does not change their settings.
                    for strict in [false, true] {
                        let got = analyze_code(api002(0), &source, &Config::default(), strict);
                        assert!(got.is_empty(), "[{name}] {}\n{source}", describe(&got));
                    }
                    let got = analyze_code(api002(expected), &source, &checked, false);
                    assert_eq!(expected, got.len(), "[{name}]\n{source}");
                }
            }
        }
    }
}

#[test]
fn api002_uses_of_different_values_are_never_reported() {
    let mut failures = Vec::new();
    let lookups = without_values(api002_lookups());
    let others = statements_of("API-002/good/snippets/beside_one_value");
    for (folder, _) in API002_CONSUMERS {
        for template in fixtures_in(&format!("API-002/templates/two_uses/{folder}")) {
            for lookup in &lookups {
                for other in &others {
                    for (first, second) in [(lookup, other), (other, lookup)] {
                        let fixture = template.with("FIRST", first).with("SECOND", second);
                        check_api002_is_silent(&fixture, &mut failures);
                    }
                }
            }
        }
    }
    assert_no_failures(&failures);
}

#[test]
fn api002_reads_beside_writes_are_never_reported() {
    let mut failures = Vec::new();
    for template in fixtures_in("API-002/templates/read_and_write") {
        for (lookup, _) in api002_lookups() {
            for target in statements_of("API-002/good/snippets/writes") {
                let fixture = template.with("VALUE", &lookup).with("TARGET", &target);
                check_api002_is_silent(&fixture, &mut failures);
            }
        }
        for (lookup, _) in api002_values() {
            let fixture = template.with("VALUE", &lookup).with("TARGET", &lookup);
            check_api002_is_silent(&fixture, &mut failures);
        }
    }
    assert_no_failures(&failures);
}

#[test]
fn api002_repeating_one_lookup_is_reported() {
    let mut failures = Vec::new();
    for (folder, consumer) in API002_CONSUMERS {
        for template in fixtures_in(&format!("API-002/templates/two_uses/{folder}")) {
            for (lookup, value) in api002_values() {
                let fixture = template.with("FIRST", &lookup).with("SECOND", &lookup);
                check_api002_message(&fixture, &api002_message(&value, *consumer), &mut failures);
            }
        }
    }
    assert_no_failures(&failures);
}

#[test]
fn api002_repeated_lookups_are_compared_by_value() {
    let mut failures = Vec::new();
    for (pairs, expected) in [
        ("bad/snippets/same_value", 1),
        ("good/snippets/different_values", 0),
    ] {
        for (left, right) in pairs_of(&format!("API-002/{pairs}")) {
            for (folder, _) in API002_CONSUMERS {
                for template in fixtures_in(&format!("API-002/templates/two_uses/{folder}")) {
                    for (first, second) in [(&left, &right), (&right, &left)] {
                        let fixture = template.with("FIRST", first).with("SECOND", second);
                        check_variant(api002(expected), &fixture, &mut failures);
                    }
                }
            }
        }
    }
    assert_no_failures(&failures);
}

#[test]
fn api002_messages_name_the_value() {
    for (name, parameter, value) in [
        ("local_as_keyword", "thing", "`thing.value()` for `consume`"),
        ("method_call", "thing", "`thing.value()` for `consume`"),
        (
            "multiline_argument",
            "thing",
            "`thing.value()` for `consume`",
        ),
        ("multiline_local", "thing", "`thing.value()` for `consume`"),
        ("one_value_for_three_consumers", "rows", "`rows[1:]`"),
        ("one_value_for_one_consumer", "rows", "`rows[1:]` for `use`"),
        (
            "action_then_write_on_one_value",
            "config",
            r#"`config["paths"]`"#,
        ),
        ("one_value_in_mixed_quotes", "config", "`config['paths']`"),
        (
            "deeply_nested",
            "app",
            r#"`app.state["users"][0].profile().settings["theme"][-1]`"#,
        ),
        (
            "deeply_nested_then_computed",
            "app",
            r#"`app.state["users"][0]`"#,
        ),
        // Arguments are only repeated when they are short.
        (
            "short_call_arguments",
            "thing",
            r#"`thing.get("name",  None)` for `use`"#,
        ),
        (
            "multiline_call_arguments",
            "thing",
            "`thing.get(...)` for `use`",
        ),
        (
            "long_call_arguments",
            "thing",
            "`thing.get(...).name` for `use`",
        ),
        (
            "commented_call_arguments",
            "thing",
            "`thing.get(...)` for `use`",
        ),
        // Keys stay on one line.
        (
            "loose_key_layout",
            "thing",
            r#"`thing[0, 1]["a" 'b'][-1]` for `use`"#,
        ),
        ("multiline_string_key", "thing", "`thing[...]` for `use`"),
    ] {
        check_api002_file(name, &format!("parameter `{parameter}` is only used to get {value}; let the caller pass that value instead"));
    }
}

#[test]
fn api002_messages_advise_from_type_hints() {
    for (name, message) in [
        (
            "hinted_list_index",
            "pass `rows[0]` to `run` instead of `rows`, so that it takes `str` instead of `list[str]`",
        ),
        ("hinted_list_slice", "pass `rows[1:]` to `run` instead of `rows`"),
        (
            "hinted_tuple_index",
            "pass `pair[-1]` to `run` instead of `pair`, so that it takes `int` instead of `tuple[str, int]`",
        ),
        (
            "hinted_nested_keys",
            "pass `config[\"a\"][\"b\"]` to `run` instead of `config`, so that it takes `Path` instead of `dict[str, dict[str, Path]]`",
        ),
        (
            "hinted_dictionary_items",
            "pass `prices.items()` to `run` instead of `prices`, so that it takes `collections.abc.Iterable[tuple[str, int]]` instead of `dict[str, int]`",
        ),
        (
            "hinted_dictionary_keys",
            "pass `prices.keys()` to `run` instead of `prices`, so that it takes `collections.abc.Iterable[str]` instead of `Mapping[str, int]`",
        ),
        (
            "hinted_dictionary_size",
            "pass `prices.values()` to `run` instead of `prices`, so that it takes `collections.abc.Collection[int]` instead of `dict[str, int]`",
        ),
        (
            "hinted_path_stem",
            "pass `path.stem` to `run` instead of `path`, so that it takes `str` instead of `Path`",
        ),
        (
            "hinted_two_parameters",
            "pass `rows[0]` to `run` instead of `rows`, so that it takes `str` instead of `list[str]`; pass `path.parent` to `run` instead of `path`",
        ),
    ] {
        check_api002_file(name, message);
    }
}

#[test]
fn api002_messages_name_the_values_of_several_parameters() {
    for (name, values) in [
        (
            "two_repeated_parameters",
            "`left[0]` and `right[0]` for `use`",
        ),
        (
            "one_of_two_parameters_is_repeated",
            "`left[0]` and `right[0]` for `use`",
        ),
        (
            "two_parameters_with_different_lookups",
            r#"`left[0]` and `right["a"].b` for `use`"#,
        ),
        (
            "two_parameters_for_two_consumers",
            "`left[0]` and `right[0]`",
        ),
    ] {
        check_api002_file(name, &format!("parameters `left` and `right` are only used to get {values}; let the caller pass those values instead"));
    }
}

fn check_api002_file(name: &str, message: &str) {
    let source = fixture(&format!("API-002/bad/{name}"));
    let findings = analyze_code(api002(1), &source, &Config::default(), false);
    assert_eq!(vec![message], messages_of(&findings), "{name}");
}

// API-003 redundant-type-hint -----------------------------------------------

#[test]
fn api003_permutations() {
    run("API-003", "app.py", &[BAD, GOOD]);
}

// API-004 empty-string-return -----------------------------------------------

#[test]
fn api004_permutations() {
    run("API-004", "app.py", &[BAD, BAD_TWICE, GOOD]);
}

#[test]
fn api004_message_depends_on_annotation() {
    for (folder, message) in [
        (
            "annotation_allows_none",
            "empty string is returned; use `return None`",
        ),
        (
            "annotation_needs_none",
            "empty string is returned; use `return None` and add `None` to this function's return annotation",
        ),
    ] {
        for Fixture { name, source } in fixtures_in(&format!("API-004/bad/{folder}")) {
            let messages = analyze(Path::new("app.py"), &source, &Config::default(), false)
                .into_iter()
                .filter(|finding| finding.code == "API-004")
                .map(|finding| finding.message)
                .collect::<Vec<_>>();
            assert_eq!(vec![message], messages, "{name}");
        }
    }
}

// API-005 assert-in-production ----------------------------------------------

#[test]
fn api005_permutations() {
    run("API-005", "app.py", &[BAD, BAD_TWICE, GOOD]);
    for path in [
        "latest.py",
        "contest/app.py",
        "src/attestation.py",
        "pytest_plugin.py",
    ] {
        run("API-005", path, &[BAD]);
    }
}

#[test]
fn api005_allows_the_same_asserts_in_tests() {
    for path in [
        "test_app.py",
        "app_test.py",
        "conftest.py",
        "tests/helpers.py",
        "project/Tests/helpers.py",
        "testing/fixtures.py",
    ] {
        run("API-005", path, &[("bad", 0)]);
    }
}

// API-006 none-polymorphism -------------------------------------------------

#[test]
fn api006_permutations() {
    run("API-006", "app.py", &[BAD, BAD_TWICE, GOOD]);
}

// API-007 bare-reraise -------------------------------------------------------

#[test]
fn api007_permutations() {
    run("API-007", "app.py", &[BAD, BAD_TWICE, GOOD]);
}

// API-008 silent-pass --------------------------------------------------------

#[test]
fn api008_permutations() {
    run("API-008", "app.py", &[BAD, GOOD]);
}

// API-009 broad-suppress -----------------------------------------------------

#[test]
fn api009_permutations() {
    run("API-009", "app.py", &[BAD, GOOD]);
}

// DOC-001 docstring-convention ----------------------------------------------

#[test]
fn doc001_permutations() {
    run("DOC-001", "app.py", &[BAD, BAD_TWICE, GOOD]);
}

#[test]
fn doc001_respects_configured_markup() {
    let config = Config {
        docstring_variable_markup: VariableMarkup {
            start: "``".into(),
            end: "``".into(),
        },
        ..Config::default()
    };
    let findings = |source: &str| {
        analyze(Path::new("app.py"), source, &config, false)
            .into_iter()
            .filter(|f| f.code == "DOC-001")
            .count()
    };
    assert_eq!(0, findings(&fixture("DOC-001/bad/double_backticks")));
    assert_eq!(1, findings(&fixture("DOC-001/good/backticks")));
}

// DOC-002 direct-raises-only ------------------------------------------------

#[test]
fn doc002_permutations() {
    run("DOC-002", "app.py", &[BAD, GOOD]);
}

#[test]
fn doc002_names_indirect_exceptions() {
    let source = fixture("DOC-002/bad/several_indirect_exceptions");
    let findings = analyze(Path::new("app.py"), &source, &Config::default(), false);
    assert_eq!(
        vec!["docstring documents `KeyError` and `OSError` in Raises but this function does not raise them directly"],
        findings
            .iter()
            .filter(|f| f.code == "DOC-002")
            .map(|f| f.message.as_str())
            .collect::<Vec<_>>()
    );
}

// STY-001 nested-import -----------------------------------------------------

#[test]
fn sty001_permutations() {
    run("STY-001", "app.py", &[BAD, BAD_TWICE, GOOD]);
}

// STY-002 pytest-expected-left ----------------------------------------------

#[test]
fn sty002_permutations() {
    run("STY-002", "test_app.py", &[BAD, GOOD]);
    for path in ["tests/helpers.py", "app_test.py"] {
        run("STY-002", path, &[BAD]);
    }
}

#[test]
fn sty002_allows_the_same_asserts_outside_of_tests() {
    for path in ["app.py", "latest.py"] {
        run("STY-002", path, &[("bad", 0)]);
    }
}

// STY-003 logging-dynamic-quote ---------------------------------------------

#[test]
fn sty003_permutations() {
    run("STY-003", "app.py", &[BAD, GOOD]);
}

// STY-004 module-order ------------------------------------------------------

#[test]
fn sty004_permutations() {
    run("STY-004", "app.py", &[BAD, BAD_TWICE, GOOD]);
}

// GUI-001 widget-tooltip ----------------------------------------------------

#[test]
fn gui001_permutations() {
    run("GUI-001", "app.py", &[BAD, BAD_TWICE, GOOD]);
}

// GUI-002 qt-model-parent ---------------------------------------------------

#[test]
fn gui002_permutations() {
    run("GUI-002", "app.py", &[BAD, GOOD]);
}
