//! Permutation tests for every rule.
//!
//! Each case lists source variants (simple, complex, whitespace-heavy,
//! multi-line, backslash-continued, ...) that must all produce the same number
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

use super::*;

struct Case {
    code: &'static str,
    path: &'static str,
    expected: usize,
    variants: &'static [&'static str],
}

const fn case(
    code: &'static str,
    path: &'static str,
    expected: usize,
    variants: &'static [&'static str],
) -> Case {
    Case {
        code,
        path,
        expected,
        variants,
    }
}

/// Strips the leading newline and common indentation of a raw-string fixture.
fn dedent(source: &str) -> String {
    let source = source.strip_prefix('\n').unwrap_or(source);
    let indentation = source
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let mut out = source
        .lines()
        .map(|line| line.get(indentation..).unwrap_or("").trim_end_matches(' '))
        .collect::<Vec<_>>()
        .join("\n");
    out = out.trim_end().to_string();
    out.push('\n');
    out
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
        Some(format!(
            "#!/usr/bin/env python\n\"\"\"Module docstring.\"\"\"\n\nfrom __future__ import annotations\n\n{s}"
        ))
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

fn analyze_code(case: &Case, source: &str, config: &Config, strict: bool) -> Vec<Finding> {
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

fn check_variant(case: &Case, variant: &str, failures: &mut Vec<String>) {
    let source = dedent(variant);
    let config = Config::default();
    let fail = |failures: &mut Vec<String>, what: &str, src: &str, got: &[Finding]| {
        failures.push(format!(
            "[{} expected {}] {what}\n--- source ---\n{src}--- findings: {}\n",
            case.code,
            case.expected,
            describe(got)
        ));
    };

    let baseline = analyze_code(case, &source, &config, false);
    if baseline.len() != case.expected {
        fail(failures, "baseline", &source, &baseline);
        return;
    }

    for (name, transform) in LINE_PRESERVING {
        let Some(transformed) = transform(&source) else {
            continue;
        };
        let got = analyze_code(case, &transformed, &config, false);
        if got.len() != case.expected
            || lines_of(&got) != lines_of(&baseline)
            || messages_of(&got) != messages_of(&baseline)
        {
            fail(failures, &format!("transform {name}"), &transformed, &got);
        }
    }
    for (name, transform) in LINE_SHIFTING {
        let Some(transformed) = transform(&source) else {
            continue;
        };
        let got = analyze_code(case, &transformed, &config, false);
        if got.len() != case.expected || messages_of(&got) != messages_of(&baseline) {
            fail(failures, &format!("transform {name}"), &transformed, &got);
        }
    }

    if case.expected == 0 {
        return;
    }

    let disabled = Config {
        rules: HashMap::from([(case.code.to_string(), false)]),
        ..Config::default()
    };
    let got = analyze_code(case, &source, &disabled, false);
    if !got.is_empty() {
        fail(failures, "disabled in [rules]", &source, &got);
    }
    let got = analyze_code(case, &source, &disabled, true);
    if got.len() != case.expected {
        fail(failures, "--strict re-enables", &source, &got);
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

fn run(cases: &[Case]) {
    let mut failures = Vec::new();
    let mut checked = 0;
    for case in cases {
        for variant in case.variants {
            check_variant(case, variant, &mut failures);
            checked += 1;
        }
    }
    assert!(checked > 0);
    assert!(
        failures.is_empty(),
        "{} permutation failure(s):\n\n{}",
        failures.len(),
        failures.join("\n")
    );
}

// API-001 predicate-in-function ---------------------------------------------

#[test]
fn api001_permutations() {
    run(&[
        case(
            "API-001",
            "app.py",
            1,
            &[
                r#"
            def run(value):
                if not value:
                    return
                work()
            "#,
                r#"
            def run(value):
                if not value: return
                work()
            "#,
                r#"
            def run(value):
                if value is None:
                    return None
                work()
            "#,
                r#"
            def run(value):
                """Run the value."""
                if not value:
                    return
                work()
            "#,
                r#"
            def run(value):
                """Run the value.

                Longer description.
                """
                # Guard clause.
                if not value:
                    return  # nothing to do
                work()
            "#,
                r#"
            def run(value, other):
                if (
                    not value
                    and other
                ):
                    return
                work()
            "#,
                r#"
            def run(value, other):
                if not value and \
                        other:
                    return
                work()
            "#,
                r#"
            async def run(value):
                if not value:
                    return
                await work()
            "#,
                r#"
            class Runner:
                def run(self, value):
                    if not value:
                        return
                    work()
            "#,
                r#"
            def outer():
                def inner(value):
                    if not value:
                        return
                    work()
                inner(1)
            "#,
                r#"
            def run(  value  ):
                if    not   value   :
                    return
                work( )
            "#,
            ],
        ),
        case(
            "API-001",
            "app.py",
            0,
            &[
                r#"
            def run(value):
                if value.returned:
                    work()
            "#,
                r#"
            def run(value):
                if value == "return":
                    work()
            "#,
                r#"
            def run(value):
                if not value:
                    return
                else:
                    work()
            "#,
                r#"
            def run(value):
                if not value:
                    return
                elif value > 1:
                    work()
            "#,
                r#"
            def run(value):
                if not value:
                    log("skipped")
                    return
                work()
            "#,
                r#"
            def run(value):
                prepare()
                if not value:
                    return
            "#,
                r#"
            def run(value):
                """Return early when needed."""
                work()
            "#,
            ],
        ),
    ]);
}

// API-002 loft-from-caller --------------------------------------------------

#[test]
fn api002_permutations() {
    run(&[
        case(
            "API-002",
            "app.py",
            1,
            &[
                r#"
            def run(thing):
                value = thing.get_value()
                use(value)
            "#,
                r#"
            def run(thing=None):
                use(thing.get_value())
            "#,
                r#"
            def run(thing: Thing = None):
                use(thing.get_value())
            "#,
                r#"
            def run(thing: Thing):
                use(thing.get_value())
            "#,
                r#"
            def run(thing):
                consume(
                    thing.value(),
                )
            "#,
                r#"
            def run( thing ):
                consume( thing . value ( ) )
            "#,
                r#"
            def run(thing):
                result = \
                    thing.value()
                consume(result)
            "#,
                r#"
            def run(
                thing,
                *,
                flag=False,
            ):
                consume(thing.value(), flag)
            "#,
                r#"
            class Runner:
                def run(self, thing):
                    self.consume(thing.value())
            "#,
                r#"
            async def run(thing):
                await consume(thing.value())
            "#,
                r#"
            def run(thing):
                log("thing.value() is logged")  # thing.other()
                use(thing.value())
            "#,
                r#"
            def run(left, right):
                consume(left.value(), right.value())
            "#,
                r#"
            def run(thing):
                consume(key=thing.value())
            "#,
            ],
        ),
        case(
            "API-002",
            "app.py",
            0,
            &[
                r#"
            def run(thing):
                first = thing.first()
                second = thing.second()
                use(first, second)
            "#,
                r#"
            def run(thing):
                use(thing)
            "#,
                r#"
            def run(thing):
                use(thing.value(), thing)
            "#,
                r#"
            def run(thing):
                use(thing.value)
            "#,
                r#"
            def _run(thing):
                use(thing.value())
            "#,
                r#"
            class Window(Base):
                @override
                def event(self, event):
                    self.handle(event.type())
            "#,
                r#"
            def run(*things, **options):
                use(options.get("x"))
            "#,
                r#"
            def run(self):
                self.value()
            "#,
            ],
        ),
    ]);
}

/// Accesses that read one value out of `thing`.
const API002_READS: &[&str] = &[
    // One key or index.
    r#"thing["foo"]"#,
    "thing['foo']",
    r#"thing[b"foo"]"#,
    r#"thing["foo" "bar"]"#,
    "thing[0]",
    "thing[-1]",
    "thing[1.5]",
    "thing[True]",
    "thing[None]",
    "thing[0, -1]",
    "thing[(0, 1)]",
    r#"thing [ "foo" ]"#,
    "thing[\n        -1\n    ]",
    // Hard-coded slices.
    "thing[1:]",
    "thing[:-1]",
    "thing[1:3]",
    "thing[::2]",
    "thing[::-1]",
    "thing[ 1 : ]",
    "thing[:, 0]",
    "thing.foo[1:]",
    r#"thing["foo"][1:]"#,
    r#"thing[1:][0]["foo"]"#,
    // Nested keys and indices.
    r#"thing["foo"]["bar"]"#,
    r#"thing["foo"][-1]"#,
    r#"thing[-1]["foo"]"#,
    r#"thing[0][1]["foo"][-1]"#,
    r#"(thing["foo"])["bar"]"#,
    "thing[\"foo\"][\n        \"bar\"\n    ][\n        -1\n    ]",
    // Nested attributes.
    "thing.foo.bar",
    "thing.foo.bar.fizz",
    "thing . foo . bar",
    // Method calls.
    "thing.foo()",
    "thing.foo(key)",
    "thing.foo.bar()",
    "thing.foo().bar",
    "thing.foo().bar()",
    // Mixtures.
    r#"thing.foo["bar"]"#,
    "thing.foo[-1]",
    r#"thing["foo"].bar"#,
    r#"thing["foo"]()"#,
    r#"thing["foo"].bar()"#,
    r#"thing.foo()["bar"]"#,
    r#"thing.foo[0].bar()["fizz"][-1].buzz"#,
];

/// Accesses that do not single out one value the caller could pass instead.
const API002_OTHER_USES: &[&str] = &[
    // The whole object, or a plain attribute.
    "thing",
    "thing()",
    "thing.foo",
    "(thing.foo)",
    // The key may only be known inside of the function.
    "thing[key]",
    "thing[-key]",
    "thing[key.name]",
    "thing[key()]",
    "thing[key + 1]",
    "thing[0, key]",
    r#"thing[f"{key}"]"#,
    r#"thing[key]["foo"]"#,
    "thing[key].foo.bar()",
    "thing.foo[key]",
    "thing[key:]",
    "thing[:key]",
    "thing[1:key]",
    "thing[::key]",
    "thing[1:-key]",
    "thing[:, key]",
    "thing.foo[key:]",
    // A full slice is still everything.
    "thing[:]",
    "thing[::]",
    "thing[:, :]",
    "thing.foo[:]",
    // `thing` is the key, not the object.
    "other[thing]",
    r#"other["foo"][thing]"#,
    "other.thing[0]",
    // More than one use.
    r#"thing["foo"], thing["bar"]"#,
    r#"thing["foo"][thing["bar"]]"#,
    r#"thing["foo"], thing"#,
];

/// Lookups that are written in an unusual way, and how a message names them.
const API002_SPELLINGS: &[(&str, &str)] = &[
    (r#"thing [ "foo" ]"#, r#"thing["foo"]"#),
    ("thing[\n        -1\n    ]", "thing[-1]"),
    ("thing[ 1 : ]", "thing[1:]"),
    (r#"(thing["foo"])["bar"]"#, r#"thing["foo"]["bar"]"#),
    (
        "thing[\"foo\"][\n        \"bar\"\n    ][\n        -1\n    ]",
        r#"thing["foo"]["bar"][-1]"#,
    ),
    ("thing . foo . bar", "thing.foo.bar"),
];

/// The message for `thing`, when it is only used to get `value`.
fn api002_message(value: &str, consumer: Option<&str>) -> String {
    let value = API002_SPELLINGS
        .iter()
        .find(|(spelling, _)| *spelling == value)
        .map_or(value, |(_, name)| name);
    let consumer = consumer.map_or(String::new(), |name| format!(" for `{name}`"));
    format!(
        "parameter `thing` is only used to get `{value}`{consumer}; let the caller pass that value instead"
    )
}

/// Every way of writing `access`, with the message colint must report for it.
fn api002_consumers(access: &str) -> Vec<(String, String)> {
    let to_consume = Some("consume");
    let to_caller = None;
    [
        ("def run(thing, key):\n    consume({})\n", to_consume),
        ("def run(thing, key):\n    consume(({}))\n", to_consume),
        ("def run(thing, key):\n    self.consume({})\n", to_consume),
        (
            "def run(thing, key):\n    consume(1, name={})\n",
            to_consume,
        ),
        (
            "def run(thing, key):\n    value = {}\n    consume(value)\n",
            to_consume,
        ),
        (
            "def run(thing, key):\n    value: int = {}\n    consume(name=value)\n",
            to_consume,
        ),
        (
            "async def run(thing: Thing, key: int = 0) -> None:\n    await consume({})\n",
            to_consume,
        ),
        (
            "class Runner:\n    def run(self, thing, key):\n        consume({})\n",
            to_consume,
        ),
        ("def run(thing, key):\n    return {}\n", to_caller),
        (
            "def run(thing, key):\n    if {}:\n        work()\n",
            to_caller,
        ),
        (
            "def run(thing, key):\n    for item in ({}):\n        work(item)\n",
            to_caller,
        ),
        (
            "def run(thing, key):\n    return [item for item in ({})]\n",
            to_caller,
        ),
        ("def run(thing, key):\n    return 1 + ({})\n", to_caller),
    ]
    .into_iter()
    .map(|(template, consumer)| {
        (
            template.replace("{}", access),
            api002_message(access, consumer),
        )
    })
    .collect()
}

#[test]
fn api002_reads_are_reported_in_every_position() {
    let mut failures = Vec::new();
    for access in API002_READS {
        for (source, message) in api002_consumers(access) {
            let case = case("API-002", "app.py", 1, &[]);
            check_variant(&case, &source, &mut failures);
            let messages = messages_of(&analyze_code(&case, &source, &Config::default(), false));
            if messages != [message.as_str()] {
                failures.push(format!("expected {message:?}, got {messages:?}\n{source}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn api002_other_uses_are_never_reported() {
    let mut failures = Vec::new();
    for access in API002_OTHER_USES {
        for (source, _) in api002_consumers(access) {
            // NOTE: These are only valid as arguments.
            if access.contains(", ") && !source.contains("consume(thing") {
                continue;
            }
            check_variant(&case("API-002", "app.py", 0, &[]), &source, &mut failures);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Statements that write to `{}` instead of reading it.
const API002_WRITES: &[&str] = &[
    "{} = 1",
    "{}: int = 1",
    "{} += 1",
    "other = {} = 1",
    "{}, other = work()",
    "other, *{} = work()",
    "(other, {}) = work()",
    "[other, {}] = work()",
    "del {}",
    "del ({})",
    "del other, {}",
    "for {} in work():\n        pass",
    "for other, {} in work():\n        pass",
    "with work() as {}:\n        pass",
    "with work() as (other, {}):\n        pass",
    "work(other for {} in values)",
];

/// Places inside of `thing`, and how many findings writing to them gives.
const API002_WRITE_TARGETS: &[(&str, Option<&str>)] = &[
    // Only `thing`, or a plain attribute, holds what is written.
    (r#"thing["foo"]"#, None),
    ("thing[-1]", None),
    ("thing[key]", None),
    ("thing[1:]", None),
    (r#"thing[key]["foo"]"#, None),
    ("thing.foo", None),
    ("thing.foo.bar", None),
    (r#"thing.foo["bar"]"#, None),
    ("thing.foo[key]", None),
    // The caller could pass the part that is written to.
    (r#"thing["foo"]["bar"]"#, Some(r#"thing["foo"]"#)),
    (r#"thing["foo"][key]"#, Some(r#"thing["foo"]"#)),
    (r#"thing["foo"][key]["bar"]"#, Some(r#"thing["foo"]"#)),
    (r#"thing["foo"][1:]"#, Some(r#"thing["foo"]"#)),
    (r#"thing["foo"].bar"#, Some(r#"thing["foo"]"#)),
    ("thing[-1].foo", Some("thing[-1]")),
    ("thing.foo.bar.fizz", Some("thing.foo.bar")),
    (r#"thing.foo()["bar"]"#, Some("thing.foo()")),
    ("thing.foo().bar", Some("thing.foo()")),
];

/// Calls, and how many findings they give when their result is discarded.
const API002_ACTIONS: &[(&str, Option<&str>)] = &[
    // Acts on `thing`, or on a plain attribute.
    ("thing()", None),
    (r#"thing.set_foo("bar")"#, None),
    ("thing.set_foo(key)", None),
    ("thing . set_foo ( 1 )", None),
    ("thing.set_foo(\n        1,\n    )", None),
    ("thing.append(1)", None),
    ("thing.foo.append(1)", None),
    ("thing[key].append(1)", None),
    ("thing.foo[key].append(1)", None),
    // The caller could pass the part that is acted on.
    (r#"thing["foo"]()"#, Some(r#"thing["foo"]"#)),
    (r#"thing["foo"].append(1)"#, Some(r#"thing["foo"]"#)),
    (r#"(thing["foo"]).append(1)"#, Some(r#"thing["foo"]"#)),
    (r#"thing["foo"][key].append(1)"#, Some(r#"thing["foo"]"#)),
    ("thing[-1].set_foo(1)", Some("thing[-1]")),
    ("thing[1:].sort()", Some("thing[1:]")),
    ("thing.foo.bar.append(1)", Some("thing.foo.bar")),
    ("thing.foo().append(1)", Some("thing.foo()")),
];

/// Places where the result of the call `{}` is discarded.
const API002_ACTION_BODIES: &[&str] = &[
    "def run(thing, key):\n    {}\n",
    "def run(thing, key):\n    ({})\n",
    "def run(thing, key):\n    work()\n    {}\n    return key\n",
    "def run(thing, key):\n    if key:\n        {}\n",
    "def run(thing, key):\n    with work():\n        {}\n",
    "async def run(thing, key):\n    await {}\n",
    "async def run(thing, key):\n    await ({})\n",
    "class Runner:\n    def run(self, thing, key):\n        {}\n",
];

/// Checks that `source` is reported for `value`, or not at all without one.
fn check_api002_value(source: &str, value: Option<&str>, failures: &mut Vec<String>) {
    let case = case("API-002", "app.py", usize::from(value.is_some()), &[]);
    check_variant(&case, source, failures);
    let messages = messages_of(&analyze_code(&case, source, &Config::default(), false));
    let expected = value.map(|value| api002_message(value, None));
    if messages != Vec::from_iter(expected) {
        failures.push(format!("got {messages:?}\n{source}"));
    }
}

#[test]
fn api002_writes_only_need_the_part_that_they_change() {
    let mut failures = Vec::new();
    for statement in API002_WRITES {
        for (target, value) in API002_WRITE_TARGETS {
            let source = format!(
                "def run(thing, key):\n    {}\n",
                statement.replace("{}", target)
            );
            check_api002_value(&source, *value, &mut failures);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn api002_actions_only_need_the_part_that_they_act_on() {
    let mut failures = Vec::new();
    for body in API002_ACTION_BODIES {
        for (action, value) in API002_ACTIONS {
            check_api002_value(&body.replace("{}", action), *value, &mut failures);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn api002_repeated_writes_and_actions() {
    let mut failures = Vec::new();
    for (first, second, expected) in [
        // Everything happens inside of one hard-coded value.
        (r#"thing["foo"]["a"] = 1"#, r#"thing["foo"]["b"] = 2"#, 1),
        (r#"thing["foo"].append(1)"#, r#"thing["foo"].append(2)"#, 1),
        (r#"thing["foo"]["a"] = 1"#, r#"thing["foo"].append(2)"#, 1),
        (r#"thing["foo"][key] = 1"#, r#"consume(thing["foo"])"#, 1),
        // These need `thing` itself.
        ("thing.append(1)", "thing.append(2)", 0),
        ("thing.set_foo(1)", "thing.set_bar(2)", 0),
        (r#"thing["foo"] = 1"#, r#"thing["foo"] = 2"#, 0),
        (r#"thing["foo"] = 1"#, r#"consume(thing["foo"])"#, 0),
        (r#"thing["foo"]["a"] = 1"#, r#"thing["foo"] = 2"#, 0),
        (r#"thing["foo"]["a"] = 1"#, r#"thing["bar"]["a"] = 2"#, 0),
        (r#"thing["foo"].append(1)"#, r#"thing["bar"].append(1)"#, 0),
        (r#"thing["foo"].append(1)"#, "thing.append(1)", 0),
    ] {
        for (first, second) in [(first, second), (second, first)] {
            let source = format!("def run(thing, key):\n    {first}\n    {second}\n");
            let case = case("API-002", "app.py", expected, &[]);
            check_variant(&case, &source, &mut failures);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn api002_private_definitions_may_write_and_act() {
    let checked = Config {
        api002_skip_private_definitions: false,
        ..Config::default()
    };
    let writes = API002_WRITES.iter().flat_map(|statement| {
        API002_WRITE_TARGETS.iter().map(|(target, value)| {
            (
                statement.replace("{}", target),
                usize::from(value.is_some()),
            )
        })
    });
    let actions = API002_ACTIONS
        .iter()
        .map(|(action, value)| (action.to_string(), usize::from(value.is_some())));
    for (statement, expected) in writes.chain(actions) {
        for template in [
            "def _run(thing, key):\n    {}\n",
            "class Public:\n    def _run(self, thing, key):\n        {}\n",
            "class _Private:\n    def run(self, thing, key):\n        {}\n",
        ] {
            let source = template.replace("{}", &statement);
            let case = case("API-002", "app.py", 0, &[]);
            for strict in [false, true] {
                let got = analyze_code(&case, &source, &Config::default(), strict);
                assert!(got.is_empty(), "{}\n{source}", describe(&got));
            }
            let got = analyze_code(&case, &source, &checked, false);
            assert_eq!(expected, got.len(), "{source}");
        }
    }
}

/// Functions that use `thing` twice, as `{0}` and `{1}`, and where the value
/// belongs when both uses are the same.
const API002_TWO_USES: &[(&str, Option<&str>)] = &[
    (
        "def run(thing, key):\n    consume({0}, {1})\n",
        Some("consume"),
    ),
    (
        "def run(thing, key):\n    consume({0})\n    consume({1})\n",
        Some("consume"),
    ),
    (
        "def run(thing, key):\n    first = {0}\n    second = {1}\n    consume(first, second)\n",
        Some("consume"),
    ),
    (
        "def run(thing, key):\n    if {0}:\n        return {1}\n    return None\n",
        None,
    ),
    (
        "def run(thing, key):\n    return {0} if key else {1}\n",
        None,
    ),
    (
        "def run(thing, key):\n    for item in ({0}):\n        consume(item, {1})\n",
        None,
    ),
    (
        "def run(thing, key):\n    def inner():\n        return {0}\n\n    return inner, {1}\n",
        None,
    ),
    ("def run(thing, key):\n    other[{0}] = {1}\n", None),
    (
        "class Runner:\n    def run(self, thing, key):\n        self.consume({0}, name={1})\n",
        Some("consume"),
    ),
];

#[test]
fn api002_uses_of_different_values_are_never_reported() {
    let mut failures = Vec::new();
    let mut check = |template: &str, first: &str, second: &str| {
        let source = template.replace("{0}", first).replace("{1}", second);
        let got = analyze_code(
            &case("API-002", "app.py", 0, &[]),
            &source,
            &Config::default(),
            false,
        );
        if !got.is_empty() {
            failures.push(format!("{}\n{source}", describe(&got)));
        }
    };
    for (template, _) in API002_TWO_USES {
        for access in API002_READS {
            for other in [
                r#"thing["other"]"#,
                "thing[-2]",
                "thing[2:]",
                "thing[key]",
                r#"thing["foo"]["other"]"#,
                "thing.other",
                "thing.other()",
                "thing",
            ] {
                check(template, access, other);
                check(template, other, access);
            }
        }
    }
    for access in API002_READS {
        for write in API002_WRITES {
            let template = format!(
                "def run(thing, key):\n    consume({{0}})\n    {}\n",
                write.replace("{}", "{1}")
            );
            check(&template, access, r#"thing["other"]"#);
            // Reading and writing the same place needs the object too.
            if !access.contains("()") && !access.contains("(key)") {
                check(&template, access, access);
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Pairs of uses that both read the same hard-coded value.
const API002_SAME_VALUE: &[(&str, &str)] = &[
    // Different spellings of one lookup.
    (r#"thing["foo"]"#, "thing['foo']"),
    (r#"thing["foo"]"#, r#"thing [ "foo" ]"#),
    (r#"thing["foo"]"#, r#"thing["""foo"""]"#),
    (r#"thing["foo"]"#, r#"(thing["foo"])"#),
    (r#"thing[b"foo"]"#, "thing[B'foo']"),
    (r#"thing["foo"]["bar"]"#, r#"(thing["foo"])["bar"]"#),
    (
        r#"thing["foo"][-1]"#,
        "thing[\n        'foo'\n    ][\n        - 1\n    ]",
    ),
    ("thing[1:]", "thing[ 1 : ]"),
    ("thing.foo.bar", "thing . foo . bar"),
    // One value that is then used in different ways.
    (r#"thing["foo"]"#, r#"thing["foo"][key]"#),
    (r#"thing["foo"][key]"#, r#"thing["foo"][-key]"#),
    (r#"thing["foo"]"#, r#"thing["foo"].upper()"#),
    (r#"thing["foo"].upper()"#, r#"thing["foo"].lower(key)"#),
    (r#"thing["foo"]()"#, r#"thing["foo"](key)["bar"]"#),
    ("thing.foo.bar.upper()", "thing.foo.bar"),
];

/// Pairs of uses that need `thing`, however similar they look.
const API002_DIFFERENT_VALUES: &[(&str, &str)] = &[
    (r#"thing["0"]"#, "thing[0]"),
    (r#"thing["foo"]"#, r#"thing[b"foo"]"#),
    (r#"thing["\n"]"#, r#"thing[r"\n"]"#),
    (r#"thing["a\n"]"#, r#"thing["b\n"]"#),
    (r#"thing["foo"]"#, r#"thing["Foo"]"#),
    (r#"thing[""]"#, r#"thing[" "]"#),
    ("thing[1]", "thing[-1]"),
    ("thing[0]", "thing[0,]"),
    ("thing[1:]", "thing[:1]"),
    ("thing[1:2]", "thing[1::2]"),
    (r#"thing["foo"]["bar"]"#, r#"thing["foo"]"#),
    (r#"thing["foo"]["bar"]"#, r#"thing["foo"]["fizz"]"#),
    (r#"thing["foo"]["bar"]"#, r#"thing["bar"]["foo"]"#),
    (r#"thing["foo"]["bar"]"#, r#"thing["foo"].bar"#),
    ("thing.foo.bar", "thing.foo.fizz"),
    // Each call may return something else.
    ("thing.foo()", "thing.foo()"),
    ("thing.foo(1)", "thing.foo(1)"),
    ("thing.foo.bar()", "thing.foo.bar()"),
    (r#"thing.foo()["bar"]"#, r#"thing.foo()["bar"]"#),
    // The same use, but not of a hard-coded value.
    ("thing", "thing"),
    ("thing.foo", "thing.foo"),
    ("thing[key]", "thing[key]"),
    ("thing[key:]", "thing[key:]"),
    ("thing[:]", "thing[:]"),
];

#[test]
fn api002_repeating_one_lookup_is_reported() {
    let mut failures = Vec::new();
    for (template, consumer) in API002_TWO_USES {
        for access in API002_READS {
            // NOTE: Repeated calls are covered by `API002_DIFFERENT_VALUES`.
            if access.contains("()") || access.contains("(key)") {
                continue;
            }
            let source = template.replace("{0}", access).replace("{1}", access);
            let case = case("API-002", "app.py", 1, &[]);
            check_variant(&case, &source, &mut failures);
            let messages = messages_of(&analyze_code(&case, &source, &Config::default(), false));
            if messages != [api002_message(access, *consumer)] {
                failures.push(format!("got {messages:?}\n{source}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn api002_repeated_lookups_are_compared_by_value() {
    let mut failures = Vec::new();
    for (pairs, expected) in [(API002_SAME_VALUE, 1), (API002_DIFFERENT_VALUES, 0)] {
        for (left, right) in pairs {
            for (first, second) in [(left, right), (right, left)] {
                for (template, _) in API002_TWO_USES {
                    let source = template.replace("{0}", first).replace("{1}", second);
                    let case = case("API-002", "app.py", expected, &[]);
                    check_variant(&case, &source, &mut failures);
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn api002_messages_name_the_value() {
    let one = |parameter: &str, value: &str| {
        format!("parameter {parameter} is only used to get {value}; let the caller pass that value instead")
    };
    let two = |values: &str| {
        format!("parameters `left` and `right` are only used to get {values}; let the caller pass those values instead")
    };
    for (source, message) in [
        // Repeated lookups.
        (
            "def run(rows):\n    first(rows[1:])\n    second(rows[1:])\n    third(rows[1:])\n",
            one("`rows`", "`rows[1:]`"),
        ),
        (
            "def run(rows):\n    use(rows[1:])\n    use(rows[1:])\n    use(rows[1:])\n",
            one("`rows`", "`rows[1:]` for `use`"),
        ),
        (
            "def run(config):\n    config['paths'].append(1)\n    config[\"paths\"][\"cache\"] = 2\n",
            one("`config`", "`config['paths']`"),
        ),
        // Several parameters.
        (
            "def run(left, right):\n    use(left[0], left[0], right[0], right[0])\n",
            two("`left[0]` and `right[0]` for `use`"),
        ),
        (
            "def run(left, right):\n    use(left[0], right[\"a\"].b, right[\"a\"].b)\n",
            two("`left[0]` and `right[\"a\"].b` for `use`"),
        ),
        (
            "def run(left, right):\n    first(left[0])\n    second(right[0])\n",
            two("`left[0]` and `right[0]`"),
        ),
        // Deeply nested lookups.
        (
            "def run(app):\n    return app.state[\"users\"][0].profile().settings[\"theme\"][-1]\n",
            one("`app`", "`app.state[\"users\"][0].profile().settings[\"theme\"][-1]`"),
        ),
        (
            "def run(app, name):\n    return app.state[\"users\"][0][name].theme\n",
            one("`app`", "`app.state[\"users\"][0]`"),
        ),
        // Arguments are kept while they are short.
        (
            "def run(thing):\n    use(thing.get( \"name\",  None ))\n",
            one("`thing`", "`thing.get(\"name\",  None)` for `use`"),
        ),
        (
            "def run(thing):\n    use(thing.get(\n        \"name\",\n    ))\n",
            one("`thing`", "`thing.get(...)` for `use`"),
        ),
        (
            "def run(thing):\n    use(thing.get(\"a name that is far too long to repeat\", None).name)\n",
            one("`thing`", "`thing.get(...).name` for `use`"),
        ),
        (
            "def run(thing):\n    use(thing.get(  # Nothing else.\n    ))\n",
            one("`thing`", "`thing.get(...)` for `use`"),
        ),
        // Keys stay on one line.
        (
            "def run(thing):\n    use(thing[0,1][\"a\"   'b'][  # Last.\n        - 1\n    ])\n",
            one("`thing`", "`thing[0, 1][\"a\" 'b'][-1]` for `use`"),
        ),
        (
            "def run(thing):\n    use(thing[\"\"\"a\nb\"\"\"])\n",
            one("`thing`", "`thing[...]` for `use`"),
        ),
    ] {
        let findings = analyze(Path::new("app.py"), source, &Config::default(), false);
        let messages = findings
            .iter()
            .filter(|finding| finding.code == "API-002")
            .map(|finding| finding.message.as_str())
            .collect::<Vec<_>>();
        assert_eq!(vec![message], messages, "{source}");
    }
}

#[test]
fn api002_reports_the_fixed_part_of_a_partly_computed_access() {
    let mut failures = Vec::new();
    for (access, value) in [
        (r#"thing["foo"][key]"#, r#"thing["foo"]"#),
        (r#"thing["foo"][key:]"#, r#"thing["foo"]"#),
        (r#"thing["foo"][:]"#, r#"thing["foo"]"#),
        ("thing[1:][key]", "thing[1:]"),
        ("thing.foo.bar[key]", "thing.foo.bar"),
        ("thing.foo()[key]", "thing.foo()"),
        (r#"thing["foo"][key]["bar"]"#, r#"thing["foo"]"#),
    ] {
        let source = format!("def run(thing, key):\n    consume({access})\n");
        let case = case("API-002", "app.py", 1, &[]);
        check_variant(&case, &source, &mut failures);
        // `consume` receives something else than the value to loft.
        assert_eq!(
            vec![api002_message(value, None)],
            messages_of(&analyze_code(&case, &source, &Config::default(), false)),
            "{source}"
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn api002_private_definitions_may_look_up_values() {
    let checked = Config {
        api002_skip_private_definitions: false,
        ..Config::default()
    };
    let mut failures = Vec::new();
    let example = r#"foo.do_something()["crazy"]["here"]"#.replace("foo", "thing");
    for access in API002_READS.iter().copied().chain([example.as_str()]) {
        for template in [
            "def _get_something(thing, key):\n    return {}\n",
            "async def _get_something(thing, key):\n    return {}\n",
            "def __get_something(thing, key):\n    return {}\n",
            "class Public:\n    def _get(self, thing, key):\n        return {}\n",
            "class _Private:\n    def get(self, thing, key):\n        return {}\n",
        ] {
            let source = template.replace("{}", access);
            let case = case("API-002", "app.py", 0, &[]);
            check_variant(&case, &source, &mut failures);
            // The same code is reported once private definitions are checked.
            assert_eq!(
                1,
                analyze_code(&case, &source, &checked, false).len(),
                "{source}"
            );
            // `--strict` turns rules on, but does not change their settings.
            assert!(
                analyze_code(&case, &source, &Config::default(), true).is_empty(),
                "{source}"
            );
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn api002_targets_survive_layout() {
    for source in [
        "def run(thing):\n    consume(\n        thing.value()\n    )\n",
        "def run(thing):\n    value = (\n        thing.value()\n    )\n    consume(\n        value\n    )\n",
        "def run(thing):\n    value = thing.value()\n    consume(key=value)\n",
        "def run(thing):\n    self.consume(thing.value())\n",
    ] {
        let findings = analyze(Path::new("app.py"), source, &Config::default(), false);
        assert_eq!(
            vec![api002_message("thing.value()", Some("consume"))],
            findings
                .iter()
                .filter(|f| f.code == "API-002")
                .map(|f| f.message.clone())
                .collect::<Vec<_>>(),
            "{source}"
        );
    }
}

// API-003 redundant-type-hint -----------------------------------------------

#[test]
fn api003_permutations() {
    run(&[
        case(
            "API-003",
            "app.py",
            1,
            &[
                r#"
            def make() -> list[str]:
                return []

            def run():
                value: list[str] = make()
            "#,
                r#"
            def make()->list[ str ]:
                return []

            def run():
                value :list[str]=make( )
            "#,
                r#"
            def make() -> list[str]:
                return []

            def run():
                value: "list[str]" = make()
            "#,
                r#"
            def make(first, second) -> dict[str, int]:
                return {}

            def run():
                value: dict[
                    str,
                    int,
                ] = make(
                    1,
                    2,
                )
            "#,
                r#"
            def make() -> int:
                return 1

            def run():
                value: int = \
                    make()
            "#,
                r#"
            def make() -> int:
                return 1

            def run():
                value: int = (make())
            "#,
                r#"
            async def make() -> int:
                return 1

            async def run():
                value: int = await make()
            "#,
                r#"
            class Factory:
                def make(self) -> int:
                    return 1

                def run(self):
                    value: int = self.make()
            "#,
            ],
        ),
        case(
            "API-003",
            "app.py",
            0,
            &[
                r#"
            def make() -> list[str]:
                return []

            def run():
                value: list[int] = make()
            "#,
                r#"
            def run():
                value: int = imported()
            "#,
                r#"
            def make() -> int:
                return 1

            def run():
                value = make()
            "#,
                r#"
            def make() -> int:
                return 1

            def run(other):
                value: int = other.make()
            "#,
                r#"
            def make() -> int:
                return 1

            class Factory:
                def run(self):
                    value: int = self.make()
            "#,
                r#"
            def make() -> int:
                return 1

            def run():
                value: int = make() + 1
            "#,
            ],
        ),
    ]);
}

// API-004 empty-string-return -----------------------------------------------

#[test]
fn api004_permutations() {
    run(&[
        case(
            "API-004",
            "app.py",
            1,
            &[
                r#"
            def find() -> str | None:
                return ""
            "#,
                r#"
            def find() -> str | None:
                return ''
            "#,
                r#"
            def find() -> str | None:
                return ("")
            "#,
                r#"
            def find() -> str | None:
                return (
                    ""
                )
            "#,
                r#"
            def find() -> str | None:
                return \
                    ""
            "#,
                r#"
            def find() -> str | None:
                return u""
            "#,
                r#"
            def find() -> str | None:
                return r''
            "#,
                r#"
            def find() -> str | None:
                return """"""
            "#,
                r#"
            def find() -> str | None:
                return "" ''
            "#,
                r#"
            def find(items) -> str | None:
                for item in items:
                    if item:
                        return item
                return ""  # not found
            "#,
                r#"
            class Finder:
                async def find(self) -> str | None:
                    return ""
            "#,
                r#"
            def outer() -> str:
                def inner() -> str:
                    return ""
                return inner()
            "#,
            ],
        ),
        case(
            "API-004",
            "app.py",
            2,
            &[r#"
            def find(value) -> str:
                if value:
                    return ""
                return ''
            "#],
        ),
        case(
            "API-004",
            "app.py",
            0,
            &[
                r#"
            def find() -> str:
                return " "
            "#,
                r#"
            def find() -> bytes:
                return b""
            "#,
                r#"
            def find(value) -> str:
                return f"{value}"
            "#,
                r#"
            def find() -> str | None:
                return None
            "#,
                r#"
            def find(value) -> str:
                return "" + value
            "#,
                r#"
            def find() -> str:
                empty = ""
                return empty.strip() or "x"
            "#,
                r#"
            def find():
                handler = lambda: ""
                return handler
            "#,
            ],
        ),
    ]);
}

#[test]
fn api004_message_depends_on_annotation() {
    let message = |source: &str| {
        analyze(Path::new("app.py"), source, &Config::default(), false)
            .into_iter()
            .find(|f| f.code == "API-004")
            .unwrap()
            .message
    };
    for allows_none in [
        "def f() -> str | None:\n    return ''\n",
        "def f() -> Optional[str]:\n    return ''\n",
        "def f() -> typing.Optional[str]:\n    return ''\n",
        "def f() -> Union[str, None]:\n    return ''\n",
        "def f():\n    return ''\n",
    ] {
        assert_eq!(
            "empty string is returned; use `return None`",
            message(allows_none),
            "{allows_none}"
        );
    }
    assert_eq!(
        "empty string is returned; use `return None` and add `None` to this function's return annotation",
        message("def f() -> str:\n    return ''\n")
    );
}

// API-005 assert-in-production ----------------------------------------------

const ASSERT_VARIANTS: &[&str] = &[
    "assert ready\n",
    "assert ready, \"message\"\n",
    r#"
    assert (
        ready
        and other
    ), "message"
    "#,
    r#"
    assert ready \
        and other
    "#,
    r#"
    def run(value):
        assert value
    "#,
    r#"
    class Runner:
        async def run(self, value):
            for item in value:
                assert   item  ,  "item"
    "#,
];

#[test]
fn api005_permutations() {
    run(&[
        case("API-005", "app.py", 1, ASSERT_VARIANTS),
        case("API-005", "latest.py", 1, ASSERT_VARIANTS),
        case("API-005", "contest/app.py", 1, ASSERT_VARIANTS),
        case("API-005", "src/attestation.py", 1, ASSERT_VARIANTS),
        case("API-005", "pytest_plugin.py", 1, ASSERT_VARIANTS),
        case("API-005", "test_app.py", 0, ASSERT_VARIANTS),
        case("API-005", "app_test.py", 0, ASSERT_VARIANTS),
        case("API-005", "conftest.py", 0, ASSERT_VARIANTS),
        case("API-005", "tests/helpers.py", 0, ASSERT_VARIANTS),
        case("API-005", "project/Tests/helpers.py", 0, ASSERT_VARIANTS),
        case("API-005", "testing/fixtures.py", 0, ASSERT_VARIANTS),
        case(
            "API-005",
            "app.py",
            2,
            &[r#"
            assert first
            assert second
            "#],
        ),
        case(
            "API-005",
            "app.py",
            0,
            &["value = 'assert ready'\n", "# assert ready\n"],
        ),
    ]);
}

// API-006 none-polymorphism -------------------------------------------------

#[test]
fn api006_permutations() {
    run(&[
        case(
            "API-006",
            "app.py",
            1,
            &[
                r#"
            def run(value: Thing | None):
                if value is not None:
                    use(value)
            "#,
                r#"
            def run(value: Thing|None):
                if value is None:
                    use(value)
            "#,
                r#"
            def run(value: None | Thing):
                if value   is   not   None:
                    use(value)
            "#,
                r#"
            def run(value: Optional[Thing]):
                if value is not None:
                    use(value)
            "#,
                r#"
            def run(value: Union[Thing, None]):
                if value is not None:
                    use(value)
            "#,
                r#"
            def run(value: Thing | None = None):
                if None is not value:
                    use(value)
            "#,
                r#"
            def run(value: Thing | None, flag):
                if flag:
                    pass
                elif value is None:
                    use(value)
            "#,
                r#"
            def run(value: Thing | None, flag):
                if flag:
                    if value is None:
                        use(value)
            "#,
                r#"
            def run(value: Thing | None):
                if (
                    value
                    is not None
                ):
                    use(value)
            "#,
                r#"
            def run(value: Thing | None):
                if value \
                        is not None:
                    use(value)
            "#,
                r#"
            def run(
                value: (
                    Thing
                    | None
                ),
            ):
                if value is not None:
                    use(value)
            "#,
                r#"
            def run():
                value: Thing | None = find()
                if value is not None:
                    use(value)
            "#,
                r#"
            class Runner:
                async def run(self, value: Thing | None, flag: bool):
                    if flag and value is not None:
                        use(value)
            "#,
            ],
        ),
        case(
            "API-006",
            "app.py",
            2,
            &[r#"
            def run(value: Thing | None, other: Thing | None):
                if value is None or other is None:
                    use(value)
            "#],
        ),
        case(
            "API-006",
            "app.py",
            0,
            &[
                r#"
            def run(value: Thing):
                if value is not None:
                    use(value)
            "#,
                r#"
            def run(value):
                if value is not None:
                    use(value)
            "#,
                r#"
            def run(value: Thing, other: Thing | None):
                if value is not None:
                    use(other)
            "#,
                r#"
            def run(value: Thing | None):
                if value == None:
                    use(value)
            "#,
                r#"
            def run(value: Thing | None):
                while value is not None:
                    value = value.parent
            "#,
                r#"
            def run(value: Thing | None):
                if value:
                    use(value is None)
            "#,
                r#"
            value: Thing | None = None
            if value is None:
                use(value)
            "#,
            ],
        ),
    ]);
}

// API-007 bare-reraise -------------------------------------------------------

#[test]
fn api007_permutations() {
    run(&[
        case(
            "API-007",
            "app.py",
            1,
            &[
                r#"
            try:
                foo.bar()
            except TypeError:
                something.real()
            except ValueError:
                raise
            "#,
                r#"
            try:
                work()
            except:
                raise
            "#,
                r#"
            try:
                work()
            except ValueError: raise
            "#,
                r#"
            try:
                work()
            except (
                TypeError,
                ValueError,
            ):
                raise
            "#,
                r#"
            try:
                work()
            except (TypeError, ValueError) as error:
                raise
            "#,
                r#"
            try:
                work()
            except ValueError as error:
                raise error
            "#,
                r#"
            try:
                work()
            except   ValueError   as   error  :
                raise   ( error )
            "#,
                r#"
            try:
                work()
            except ValueError as error:
                raise \
                    error
            "#,
                r#"
            try:
                work()
            except* ValueError:
                raise
            "#,
                r#"
            try:
                work()
            except* ValueError as error:
                raise error
            "#,
                r#"
            try:
                work()
            except ValueError:
                # A comment is not enough.
                raise  # Nor is this.
            "#,
                r#"
            class Runner:
                def run(self):
                    try:
                        work()
                    except ValueError:
                        raise
                    finally:
                        close()
            "#,
            ],
        ),
        case(
            "API-007",
            "app.py",
            0,
            &[
                r#"
            try:
                work()
            except ValueError:
                logger.exception("Failed")
                raise
            "#,
                r#"
            try:
                work()
            except ValueError:
                count += 1
                raise
            "#,
                r#"
            try:
                work()
            except ValueError:
                if fatal:
                    raise
            "#,
                r#"
            try:
                work()
            except ValueError:
                raise RuntimeError("Failed")
            "#,
                r#"
            try:
                work()
            except ValueError as error:
                raise RuntimeError("Failed") from error
            "#,
                r#"
            try:
                work()
            except ValueError as error:
                raise error from None
            "#,
                r#"
            try:
                work()
            except ValueError as error:
                raise other
            "#,
                r#"
            try:
                work()
            except ValueError:
                pass
            "#,
            ],
        ),
        case(
            "API-007",
            "app.py",
            2,
            &[r#"
            try:
                work()
            except TypeError:
                raise
            except ValueError as error:
                # Nothing below handles it differently.
                raise error
            "#],
        ),
        case(
            "API-007",
            "app.py",
            1,
            &[
                r#"
            try:
                work()
            except KeyboardInterrupt:
                raise
            except TypeError:
                log()
            except ValueError:
                raise
            else:
                finish()
            "#,
                r#"
            try:
                try:
                    work()
                except ValueError:
                    raise
            except Exception:
                log()
            "#,
            ],
        ),
        case(
            "API-007",
            "app.py",
            0,
            &[
                r#"
            try:
                work()
            except KeyboardInterrupt:
                raise
            except BaseException:
                log()
            "#,
                r#"
            try:
                work()
            except KeyboardInterrupt:
                raise
            # Everything else is logged.
            except:
                log()
            finally:
                close()
            "#,
                r#"
            try:
                work()
            except KeyError:
                raise
            except IndexError as error:
                raise error
            except LookupError:
                # NOTE: Optional.
                pass
            "#,
                r#"
            try:
                work()
            except* TypeError:
                raise
            except* Exception:
                log()
            "#,
            ],
        ),
    ]);
}

// API-008 silent-pass --------------------------------------------------------

#[test]
fn api008_permutations() {
    run(&[
        case(
            "API-008",
            "app.py",
            1,
            &[
                r#"
            try:
                work()
            except ValueError:
                pass
            "#,
                r#"
            try:
                work()
            except ValueError: pass
            "#,
                r#"
            try:
                work()
            except ValueError:
                ...
            "#,
                r#"
            try:
                work()
            except* ValueError:
                pass
            "#,
                r#"
            try:
                work()
            except ValueError:
                # Not important.
                pass
            "#,
                r#"
            try:
                work()
            except ValueError:
                # NOTE:
                pass
            "#,
                r#"
            try:
                work()
            except ValueError:
                pass

            # NOTE: Unrelated.
            run()
            "#,
                r#"
            try:
                work()
            except:
                pass
            "#,
                r#"
            try:
                work()
            except Exception:
                pass
            "#,
            ],
        ),
        case(
            "API-008",
            "app.py",
            0,
            &[
                r#"
            try:
                work()
            except:
                # NOTE: Optional.
                pass
            "#,
                r#"
            try:
                work()
            except Exception:
                # NOTE: Optional.
                pass
            "#,
                r#"
            try:
                work()
            except BaseException as error:
                # NOTE: Optional.
                pass
            "#,
                r#"
            try:
                work()
            except ( Exception ):
                # NOTE: Optional.
                pass
            "#,
                r#"
            try:
                work()
            except (
                ValueError,
                Exception,
            ):
                # NOTE: Optional.
                pass
            "#,
                r#"
            try:
                work()
            except builtins . Exception:
                # NOTE: Optional.
                pass
            "#,
                r#"
            try:
                work()
            except ValueError:
                # NOTE: Optional.
                pass
            "#,
                r#"
            try:
                work()
            except ValueError:
                #note : Optional.
                pass
            "#,
                r#"
            try:
                work()
            except ValueError:
                # NOTE: Optional, because
                # nothing reads it.
                pass
            "#,
                r#"
            try:
                work()
            except ValueError:
                pass  # NOTE: Optional.
            "#,
                r#"
            try:
                work()
            except ValueError:  # NOTE: Optional.
                pass
            "#,
                r#"
            try:
                work()
            except (
                TypeError,
                ValueError,
            ) as error:
                # NOTE: Optional.
                pass
            "#,
                r#"
            try:
                work()
            except library.Exception:
                # NOTE: Optional.
                pass
            "#,
                r#"
            try:
                work()
            except Exception:
                log()
            "#,
                r#"
            try:
                work()
            except ValueError:
                raise
            "#,
            ],
        ),
    ]);
}

// API-009 broad-suppress -----------------------------------------------------

#[test]
fn api009_permutations() {
    run(&[
        case(
            "API-009",
            "app.py",
            1,
            &[
                r#"
            with contextlib.suppress(Exception):
                work()
            "#,
                r#"
            with contextlib.suppress(BaseException):
                work()
            "#,
                r#"
            with contextlib . suppress( ValueError,  Exception ):
                work()
            "#,
                r#"
            with contextlib.suppress(
                ValueError,
                builtins.Exception,  # Everything.
            ):
                work()
            "#,
                r#"
            with contextlib.suppress( \
                    Exception):
                work()
            "#,
                r#"
            from contextlib import suppress

            with suppress(Exception):
                work()
            "#,
                r#"
            from contextlib import (
                closing,
                suppress as ignore,
            )

            with ignore(Exception):
                work()
            "#,
                r#"
            async def run():
                with contextlib.suppress(Exception):
                    await work()
            "#,
            ],
        ),
        case(
            "API-009",
            "app.py",
            0,
            &[
                r#"
            with contextlib.suppress(FileNotFoundError):
                work()
            "#,
                r#"
            with contextlib.suppress(TypeError, ValueError):
                work()
            "#,
                r#"
            with contextlib.suppress():
                work()
            "#,
                r#"
            with contextlib.suppress(library.Exception):
                work()
            "#,
                r#"
            from other import suppress

            with suppress(Exception):
                work()
            "#,
                r#"
            with warnings.suppress(Exception):
                work()
            "#,
            ],
        ),
    ]);
}

// DOC-001 docstring-convention ----------------------------------------------

#[test]
fn doc001_permutations() {
    run(&[
        case(
            "DOC-001",
            "app.py",
            1,
            &[
                r#"
            def create(task):
                """Create *task*."""
            "#,
                r#"
            def create(task):
                """Create **task**."""
            "#,
                r#"
            def create(task):
                r"""Create *task*."""
            "#,
                r#"
            def create(task):
                '''Create *task*.'''
            "#,
                r#"
            def create(task=None):
                """Create *task*."""
            "#,
                r#"
            def create(task: Task | None = None):
                """Create *task*."""
            "#,
                r#"
            def create(*items):
                """Create every one of *items*."""
            "#,
                r#"
            def create(x):
                """Create *x*."""
            "#,
                r#"
            def create(
                task,
                owner,
            ):
                """Create a task.

                The new item is assigned to *owner*
                and *task* is scheduled.
                """
            "#,
                r#"
            class Factory:
                async def create(self, task):
                    """Create *task*."""
            "#,
            ],
        ),
        case(
            "DOC-001",
            "app.py",
            0,
            &[
                r#"
            def create(task):
                """Create `task`."""
            "#,
                r#"
            def create(task):
                """Create *other*."""
            "#,
                r#"
            def create(task):
                """Create *tasks*."""
            "#,
                r#"
            def create(x):
                """Compute 2*x*3."""
            "#,
                r#"
            def create(task):
                # Create *task*.
                pass
            "#,
                r#"
            def create(task):
                run()
                """Create *task*."""
            "#,
            ],
        ),
    ]);
}

#[test]
fn doc001_is_silent_for_other_conventions() {
    let config = Config {
        docstring_convention: "Google".into(),
        ..Config::default()
    };
    assert!(!analyze(
        Path::new("app.py"),
        "def create(task):\n    \"\"\"Create *task*.\"\"\"\n",
        &config,
        false
    )
    .iter()
    .any(|f| f.code == "DOC-001"));
}

// DOC-002 direct-raises-only ------------------------------------------------

#[test]
fn doc002_permutations() {
    run(&[
        case(
            "DOC-002",
            "app.py",
            1,
            &[
                r#"
            def run():
                """Run.

                Raises:
                    ValueError: When broken.
                """
                dependency()
            "#,
                r#"
            def outer():
                """Outer.

                Raises:
                    ValueError: Never directly raised.
                """
                def inner():
                    raise ValueError()
                inner()
            "#,
                r#"
            def outer():
                """Outer.

                Raises:
                    ValueError: Never directly raised.
                """
                class Inner:
                    def run(self):
                        raise ValueError()
                Inner().run()
            "#,
                r#"
            def run(value):
                """Run.

                Raises:
                    ValueError: When the value is bad.
                    KeyError: When the key is missing,
                        which only a dependency reports.
                """
                if not value:
                    raise ValueError(
                        "bad value"
                    )
                dependency(value)
            "#,
                r#"
            def run():
                r'''Run.

                Raises:

                    errors.ValueError: When broken.

                '''
                try:
                    dependency()
                except KeyError:
                    raise
            "#,
                r#"
            class Runner:
                async def run(self):
                    """Run.

                    Raises:
                        ValueError: When broken.
                    """
                    await dependency()
            "#,
                r#"
            def collapse(path):
                """Collapse a path.

                Raises: IndexError if too many '..' occur within the path.
                """
                return dependency(path)
            "#,
            ],
        ),
        case(
            "DOC-002",
            "app.py",
            0,
            &[
                r#"
            def collapse(parts):
                """Collapse a path.

                Raises: IndexError if too many '..' occur within the path.
                """
                if not parts:
                    raise IndexError("empty")
            "#,
                r#"
            def run():
                """Run.

                Raises:
                    ValueError: When broken.
                """
                raise ValueError()
            "#,
                r#"
            def run():
                """Run.

                Raises:
                    ValueError: When broken.
                """
                raise ValueError
            "#,
                r#"
            def run():
                """Run.

                Raises:
                    errors.ValueError: When broken.
                """
                raise errors.ValueError(
                    "broken"
                ) from None
            "#,
                r#"
            def run():
                """Run.

                Raises:
                    ValueError: When broken.
                """
                try:
                    dependency()
                except (KeyError, ValueError):
                    raise
            "#,
                r#"
            def run():
                """Run.

                Raises:
                    ValueError: When broken.
                """
                try:
                    dependency()
                except ValueError as error:
                    log(error)
                    raise error
            "#,
                r#"
            def run(error):
                """Run.

                Raises:
                    ValueError: When broken.
                """
                raise error
            "#,
                r#"
            class BrokenError(ValueError):
                pass

            def run():
                """Run.

                Raises:
                    ValueError: When broken.
                """
                raise BrokenError()
            "#,
                r#"
            def outer():
                """Outer."""
                def inner():
                    """Inner.

                    Raises:
                        ValueError: When broken.
                    """
                    raise ValueError()
                inner()
            "#,
                r#"
            def run():
                """Run.

                See the Raises: section of the dependency.
                """
                dependency()
            "#,
                r#"
            def run():
                # Raises:
                #     ValueError: When broken.
                dependency()
            "#,
            ],
        ),
    ]);
}

#[test]
fn doc002_names_indirect_exceptions() {
    let source = "def run():\n    \"\"\"Run.\n\n    Raises:\n        ValueError: Bad.\n        KeyError: Missing.\n        OSError: Disk.\n    \"\"\"\n    raise ValueError()\n";
    let findings = analyze(Path::new("app.py"), source, &Config::default(), false);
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
    run(&[
        case(
            "STY-001",
            "app.py",
            1,
            &[
                r#"
            def run():
                import os
            "#,
                r#"
            def run():
                from os import path
            "#,
                r#"
            def run():
                from os import (
                    path,
                    sep,
                )
            "#,
                r#"
            def run():
                from os import path, \
                    sep
            "#,
                r#"
            def run():
                import   os.path   as   osp
            "#,
                r#"
            class Loader:
                import json
            "#,
                r#"
            class Loader:
                async def load(self):
                    if ready():
                        import json
            "#,
                r#"
            def run():
                # This does not denote anything.
                import os
            "#,
                r#"
            def run():
                # Notes are not NOTE comments.
                import os
            "#,
                r#"
            def run():
                # NOTE:
                import os
            "#,
                r#"
            def run():
                # NOTE
                import os
            "#,
                r#"
            def run():
                # NOTE os is optional.
                import os
            "#,
                r#"
            def run():
                # NOTE: os is optional.
                import os
                prepare()
                import sys
            "#,
                r#"
            def run():
                value = 1  # NOTE: not a standalone comment
                import os
            "#,
            ],
        ),
        case(
            "STY-001",
            "app.py",
            2,
            &[
                r#"
            def run():
                import os
                import sys
            "#,
                r#"
            def run():
                import os

                # Unrelated comment.
                from sys import (
                    argv,
                )
            "#,
            ],
        ),
        case(
            "STY-001",
            "app.py",
            0,
            &[
                r#"
            def run():
                # NOTE: optional dependency.
                import os
            "#,
                r#"
            def run():
                # note: optional dependency.
                import os
            "#,
                r#"
            def run():
                #NOTE: optional dependency.
                import os
            "#,
                r#"
            def run():
                # NOTE: platform-dependent imports
                # stay local to avoid startup cost.
                import os
                import sys

                from json import (
                    dumps,
                    loads,
                )
                from pathlib import Path, \
                    PurePath
            "#,
                r#"
            def run():
                # NOTE: optional dependency.

                import os
            "#,
                r#"
            def run():
                import os  # colint: ignore[STY-001]
            "#,
                r#"
            def run():
                # NOTE: grouped.
                import os
                # A plain comment inside the group.
                import sys
            "#,
                r#"
            def run():
                prepare()
                # NOTE: the second import is justified too.
                import sys
            "#,
                r#"
            import os
            from json import (
                dumps,
            )
            "#,
                r#"
            from typing import TYPE_CHECKING

            if TYPE_CHECKING:
                from os import PathLike
            "#,
                r#"
            try:
                import yaml
            except ImportError:
                yaml = None
            "#,
                r#"
            def run():
                return "import os"
            "#,
            ],
        ),
    ]);
}

// STY-002 pytest-expected-left ----------------------------------------------

const PYTEST_BAD: &[&str] = &[
    r#"
    def test_value():
        assert actual == ["expected"]
    "#,
    r#"
    def test_value():
        assert actual == 1, "message"
    "#,
    r#"
    def test_value():
        assert compute(left, right) == 3
    "#,
    r#"
    def test_value():
        assert result.value == "x"
    "#,
    r#"
    def test_value():
        assert actual == -1.5
    "#,
    r#"
    def test_value():
        assert   actual==True
    "#,
    r#"
    def test_value():
        assert (actual == 1)
    "#,
    r#"
    def test_value():
        assert actual == {
            "key": 1,
        }
    "#,
    r#"
    def test_value():
        assert actual \
            == 1
    "#,
    r#"
    class TestValue:
        async def test_value(self):
            assert self.actual == ("a", "b")
    "#,
];

#[test]
fn sty002_permutations() {
    run(&[
        case("STY-002", "test_app.py", 1, PYTEST_BAD),
        case("STY-002", "tests/helpers.py", 1, PYTEST_BAD),
        case("STY-002", "app_test.py", 1, PYTEST_BAD),
        case("STY-002", "app.py", 0, PYTEST_BAD),
        case("STY-002", "latest.py", 0, PYTEST_BAD),
        case(
            "STY-002",
            "test_app.py",
            0,
            &[
                r#"
            def test_value():
                assert ["expected"] == actual
            "#,
                r#"
            def test_value():
                assert expected == actual
            "#,
                r#"
            def test_value():
                assert actual != 1
            "#,
                r#"
            def test_value():
                assert actual is None
            "#,
                r#"
            def test_value():
                assert left == right == 1
            "#,
                r#"
            def test_value():
                assert 1 == 1
            "#,
                r#"
            def test_value():
                assert actual
            "#,
                r#"
            def test_value():
                assert "==" in actual
            "#,
            ],
        ),
    ]);
}

// STY-003 logging-dynamic-quote ---------------------------------------------

#[test]
fn sty003_permutations() {
    run(&[
        case(
            "STY-003",
            "app.py",
            1,
            &[
                "logger.error('Could not load %s', name)\n",
                "logging.info(\"Could not load %s\", name)\n",
                "logger.error(\"%s could not load\", name)\n",
                "self.logger.warning(\"Could not load %s\", name)\n",
                "self._log.debug(\"Could not load %s\", name)\n",
                "LOGGER.info(\"Could not load %s\", name)\n",
                "_logger.info(\"Could not load %s\", name)\n",
                "logging.getLogger(__name__).info(\"Could not load %s\", name)\n",
                "logger.log(logging.INFO, \"Could not load %s\", name)\n",
                "logger.info(\"Could not load %(name)s\", {\"name\": name})\n",
                "logger.info(\"Could not load %-10s\", name)\n",
                "logger.info(\"Could not load \\\"%s\\\" from %s\", name, path)\n",
                "logger.info(\"Could not load '%s\\\"\", name)\n",
                "logger  .  info  (  'Could not load %s'  ,  name  )\n",
                r#"
            logger.error(
                "Could not load %s "
                "from the cache",
                name,
            )
            "#,
                r#"
            logger.error("Could not load %s", \
                name)
            "#,
                r#"
            logger.error(
                """Could not load
                %s""",
                name,
            )
            "#,
                "notify(logger.info(\"Could not load %s\", name))\n",
                r#"
            class Loader:
                async def load(self, name):
                    self.log.exception("Could not load %s", name)
            "#,
            ],
        ),
        case(
            "STY-003",
            "app.py",
            0,
            &[
                "logger.error('Could not load \"%s\"', name)\n",
                "logger.error(\"Could not load '%s'\", name)\n",
                "logger.error(\"Could not load \\\"%s\\\"\", name)\n",
                "logger.error(\"Could not load %r\", name)\n",
                "logger.error(\"Loaded %d items\", count)\n",
                "logger.error(\"Loaded 100%%s\")\n",
                "logger.error(f\"Could not load {name}\")\n",
                "logger.error(message, name)\n",
                "logger.error(\"Could not load\")\n",
                "catalog.info(\"Could not load %s\", name)\n",
                "dialog.warning(\"Could not load %s\", name)\n",
                "print(\"Could not load %s\" % name)\n",
                "logger.info(\"Could not load %(name)r\", {\"name\": name})\n",
                "logger.info(\"%s\".join(names))\n",
                r#"
            logger.error(
                "Could not load '%s' "
                "from \"%s\"",
                name,
                path,
            )
            "#,
            ],
        ),
    ]);
}

// STY-004 module-order ------------------------------------------------------

#[test]
fn sty004_permutations() {
    run(&[
        case(
            "STY-004",
            "app.py",
            1,
            &[
                r#"
            def make():
                pass

            VALUE = 1
            "#,
                r#"
            class Thing:
                pass

            import os
            "#,
                r#"
            def make():
                pass

            class Thing:
                pass
            "#,
                r#"
            def make():
                pass

            @dataclass(
                frozen=True,
            )
            class Thing:
                pass
            "#,
                r#"
            @decorator
            def make():
                pass

            VALUE = 1
            "#,
                r#"
            def make():
                pass

            VALUE = [
                1,
                2,
            ]
            "#,
                r#"
            def make():
                pass

            VALUE = 1 + \
                2
            "#,
                r#"
            async def make():
                pass

            register(make)
            "#,
            ],
        ),
        case(
            "STY-004",
            "app.py",
            2,
            &[r#"
            def make():
                pass

            class Thing:
                pass

            VALUE = 1
            "#],
        ),
        case(
            "STY-004",
            "app.py",
            0,
            &[
                r#"
            """Module docstring."""

            import os

            VALUE = 1

            @dataclass
            class Thing:
                pass

            class Other:
                pass

            @decorator
            def make():
                pass

            def other():
                pass
            "#,
                r#"
            def main():
                pass

            if __name__ == "__main__":
                main()
            "#,
                r#"
            def main():
                pass

            if __name__ == '__main__':
                main()
            "#,
                r#"
            def main():
                pass

            if "__main__"   ==   __name__:
                main()
            "#,
                r#"
            def main():
                pass

            # Trailing comment.
            "#,
            ],
        ),
    ]);
}

// GUI-001 widget-tooltip ----------------------------------------------------

#[test]
fn gui001_permutations() {
    run(&[
        case(
            "GUI-001",
            "app.py",
            1,
            &[
                r#"
            def build():
                button = QPushButton()
            "#,
                r#"
            def build(self):
                self.button = QPushButton()
            "#,
                r#"
            def build():
                button = QPushButton()
                button.setToolTip("")
            "#,
                r#"
            def build(text):
                button = QPushButton()
                button.setToolTip(text or "")
            "#,
                r#"
            def build():
                button: QPushButton = QPushButton()
            "#,
                r#"
            def build(parent):
                button = QtWidgets.QPushButton(
                    "Open",
                    parent,
                )
            "#,
                r#"
            def build():
                button = \
                    QPushButton()
            "#,
                r#"
            def build():
                button = QPushButton(toolTip="")
            "#,
                r#"
            def build():
                button = QPushButton()
                other_button.setToolTip("Other")
            "#,
                r#"
            def build():
                def inner():
                    button = QPushButton()
                inner()
            "#,
                r#"
            button = QPushButton()
            "#,
                r#"
            class Window:
                def __init__(self):
                    self.button = QPushButton()

                def _unused(self):
                    self.button.setToolTip("Open")
            "#,
                r#"
            class Window:
                def __init__(self):
                    pass

                def build_menu(self):
                    self.menu_button = QToolButton()
            "#,
                r#"
            class CustomWidget(QtWidgets.QWidget):
                def __init__(self):
                    self.label = QtWidgets.QLabel()
                    self.label.setToolTip("Label")

            widget = CustomWidget()
            "#,
            ],
        ),
        case(
            "GUI-001",
            "app.py",
            2,
            &[r#"
            def build():
                first = QPushButton()
                second = QLabel()
            "#],
        ),
        case(
            "GUI-001",
            "app.py",
            0,
            &[
                r#"
            def build():
                button = QPushButton()
                button.setToolTip("Open")
            "#,
                r#"
            def build():
                button = QPushButton()
                button . setToolTip ( "Open" )
            "#,
                r#"
            def build():
                button = QPushButton()
                button.setToolTip(
                    "Open the selected item"
                )
            "#,
                r#"
            def build(self):
                self.button = QPushButton()
                self.button.setToolTip("Open")
            "#,
                r#"
            def build():
                button: QPushButton = QPushButton()
                button.setToolTip("Open")
            "#,
                r#"
            def build():
                button = QPushButton(toolTip="Open")
            "#,
                r#"
            def build():
                # NOTE: The icon is self-explanatory.
                button = QPushButton()
            "#,
                r#"
            def build(layout):
                layout.addWidget(QPushButton())
                first, second = QPushButton(), QPushButton()
            "#,
                r#"
            class Window:
                def __init__(self):
                    self.button = QPushButton()
                    self._configure()

                def _configure(self):
                    self._set_tooltip()

                def _set_tooltip(self):
                    self._configure()
                    self.button.setToolTip("Open")
            "#,
                r#"
            class Window:
                def __init__(self):
                    self._build()
                    self.button.setToolTip("Open")

                def _build(self):
                    self.button = QPushButton()
            "#,
                r#"
            class Window(QtWidgets.QWidget):
                def __init__(self):
                    super().__init__()
            "#,
                r#"
            widget = CustomClass()
            widget.setToolTip("Tip")
            "#,
            ],
        ),
        case(
            "GUI-001",
            "app.py",
            0,
            &[
                r#"
            def build():
                button = QPushButton()  # NOTE: The icon is self-explanatory.
            "#,
                r#"
            def build():
                # NOTE: The icon is self-explanatory, so
                # a tooltip adds nothing.
                button = QPushButton()
            "#,
                r#"
            def build():
                button = QPushButton(
                    icon,  # note: The icon is self-explanatory.
                )
            "#,
                r#"
            class Window:
                def __init__(self):
                    # NOTE: Only shows the text next to it.
                    self._label = QLabel()
            "#,
            ],
        ),
        case(
            "GUI-001",
            "app.py",
            1,
            &[
                r#"
            def build():
                # no tooltip: The icon is self-explanatory.
                button = QPushButton()
            "#,
                r#"
            def build():
                # TODO: There is no tooltip yet.
                button = QPushButton()
            "#,
                r#"
            def build():
                # NOTE:
                button = QPushButton()
            "#,
                r#"
            def build():
                # NOTE: This only covers the first widget.
                first = QPushButton()
                second = QPushButton()
            "#,
                r#"
            def build():
                # NOTE: This describes the next call.
                prepare()
                button = QPushButton()
            "#,
                r#"
            def build():
                button = QPushButton()
                # NOTE: This comes too late.
                prepare()
            "#,
            ],
        ),
    ]);
}

#[test]
fn gui001_fixture_permutations() {
    run(&[case(
        "GUI-001",
        "tip.py",
        0,
        &[include_str!("../tests/fixtures/tip.txt")],
    )]);
}

// GUI-002 qt-model-parent ---------------------------------------------------

#[test]
fn gui002_permutations() {
    run(&[
        case(
            "GUI-002",
            "app.py",
            1,
            &[
                "model = QStandardItemModel()\n",
                "model = QStandardItemModel( )\n",
                "model = QStandardItemModel(parent=None)\n",
                "model = QStandardItemModel(parent = None)\n",
                "model = QStandardItemModel(0, 3)\n",
                "model = QtGui.QStandardItemModel()\n",
                "model = QStringListModel([\"a\", \"b\"])\n",
                r#"
            model = QStandardItemModel(
                0,
                3,
            )
            "#,
                r#"
            proxy = \
                QSortFilterProxyModel()
            "#,
                "view.setModel(QSortFilterProxyModel())\n",
                "use(QIdentityProxyModel(), other())\n",
                r#"
            class Model(QStandardItemModel):
                pass
            "#,
                r#"
            class Model(QtGui.QStandardItemModel):
                def __init__(self):
                    super().__init__()
            "#,
                r#"
            class Model(QAbstractListModel):
                def __init__(self, parent=None):
                    super().__init__()
                    self.parent_name = parent
            "#,
                r#"
            class Model(
                QAbstractTableModel,
            ):
                def __init__(self, rows):
                    super().__init__(rows)
            "#,
            ],
        ),
        case(
            "GUI-002",
            "app.py",
            0,
            &[
                "model = QStandardItemModel(self)\n",
                "model = QStandardItemModel(parent=self)\n",
                "model = QStandardItemModel(0, 3, self)\n",
                "model = QStandardItemModel(parent)\n",
                "model = QSortFilterProxyModel(parent=self.view)\n",
                "model = QStandardItemModel(*args)\n",
                r#"
            model = QStandardItemModel(
                parent=self,
            )
            "#,
                "model = CustomModel()\n",
                "model = QStandardItem()\n",
                r#"
            class Model(QStandardItemModel):
                def __init__(self, parent=None):
                    super().__init__(parent)
            "#,
                r#"
            class Model(QStandardItemModel):
                def __init__(self, parent: QObject | None = None) -> None:
                    super().__init__(parent=parent)
            "#,
                r#"
            class Model(QStandardItemModel):
                def __init__(self, parent=None):
                    super().__init__(
                        parent,
                    )
            "#,
                r#"
            class Model(QStandardItemModel):
                def __init__(self, parent=None):
                    super(Model, self).__init__(parent)
            "#,
                r#"
            class Model(QStandardItemModel):
                def __init__(self, parent=None):
                    QStandardItemModel.__init__(self, parent)
            "#,
                r#"
            class Model(QSortFilterProxyModel):
                def __init__(self, *args, **kwargs):
                    super().__init__(*args, **kwargs)
            "#,
                r#"
            class Model(QSortFilterProxyModel):
                def __init__(self, rows, *, parent):
                    super().__init__(parent)
                    self.rows = rows
            "#,
            ],
        ),
    ]);
}
