#![allow(clippy::too_many_arguments)]

mod config;

use clap::Parser;
use config::{Config, ConfigResolver, VariableMarkup};
use regex::Regex;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
};
use tree_sitter::{Node, Parser as TsParser, Point};
use walkdir::{DirEntry, WalkDir};

/// A regex compiled once, on first use.
macro_rules! static_regex {
    ($pattern:expr) => {{
        static REGEX: std::sync::LazyLock<Regex> =
            std::sync::LazyLock::new(|| Regex::new($pattern).expect("valid regex"));
        &*REGEX
    }};
}

const RULES: &[Rule] = &[
    // API — function design and correctness
    Rule::new("API-001", "predicate-in-function", Severity::Warning, "Move each check to where its value comes from, so that this function always does its work."),
    Rule::new("API-002", "loft-from-caller", Severity::Warning, "Take the value as a parameter when the rest of the object is not needed."),
    Rule::new("API-003", "redundant-type-hint", Severity::Error, "Remove the redundant local annotation; the locally defined callee already provides its return type."),
    Rule::new("API-004", "empty-string-return", Severity::Error, "Return None for a not-found result and include None in the return annotation."),
    Rule::new("API-005", "assert-in-production", Severity::Error, "Instead of assert, raise a meaningful exception that fits the failure, such as ValueError, TypeError or RuntimeError, never AssertionError. Give it a message saying what was wrong."),
    Rule::new("API-006", "none-polymorphism", Severity::Warning, "Prefer a polymorphic truthiness check (`if value:`) for a Foo | None value."),
    Rule::new("API-007", "bare-reraise", Severity::Warning, "Do something before re-raising, such as logging the exception, or remove the except clause."),
    Rule::new("API-008", "silent-pass", Severity::Warning, "Explain why the exception is ignored with `# NOTE: reason`, or use `contextlib.suppress(...)`."),
    Rule::new("API-009", "broad-suppress", Severity::Warning, "Pass only the specific exceptions that are safe to ignore to `contextlib.suppress(...)`."),
    // DOC — documentation
    Rule::new("DOC-001", "docstring-convention", Severity::Warning, "Wrap parameter names in docstrings with the configured variable markup (backticks by default)."),
    Rule::new("DOC-002", "direct-raises-only", Severity::Error, "Document Raises only for exceptions raised directly by this function."),
    // STY — style and organization
    Rule::new("STY-001", "nested-import", Severity::Error, "Move the import to module scope, or add an immediately preceding NOTE comment explaining why it is nested."),
    Rule::new("STY-002", "pytest-expected-left", Severity::Warning, "Put the expected value on the left side of a pytest equality assertion."),
    Rule::new("STY-003", "logging-dynamic-quote", Severity::Warning, "Wrap a logging placeholder in quotes, for example `message \"%s\"`."),
    Rule::new("STY-004", "module-order", Severity::Warning, "Keep module declarations ordered as globals, classes, then functions."),
    // GUI — Qt/PySide widgets
    Rule::new("GUI-001", "widget-tooltip", Severity::Warning, "Set a non-empty static tooltip, or explain why the widget has none with `# NOTE: reason` directly above it."),
    Rule::new("GUI-002", "qt-model-parent", Severity::Error, "Construct Qt models and proxies with a parent; subclasses should forward parent to super().__init__()."),
];

#[derive(Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Severity {
    Warning,
    Error,
}
#[derive(Clone, Copy)]
struct Rule {
    code: &'static str,
    name: &'static str,
    severity: Severity,
    recommendation: &'static str,
}
impl Rule {
    const fn new(
        code: &'static str,
        name: &'static str,
        severity: Severity,
        recommendation: &'static str,
    ) -> Self {
        Self {
            code,
            name,
            severity,
            recommendation,
        }
    }
}
fn rule(code: &str) -> &'static Rule {
    RULES
        .iter()
        .find(|r| r.code == code)
        .expect("registered rule")
}

#[derive(Parser)]
#[command(version, about = "Opinionated Python static analysis")]
struct Cli {
    /// Files or directories to analyze (defaults to current directory)
    #[arg(default_value = ".")]
    paths: Vec<PathBuf>,
    /// Enable every rule and treat warnings as errors
    #[arg(long)]
    strict: bool,
    /// Emit machine-readable diagnostics
    #[arg(long)]
    json: bool,
    /// Prepend guidance for reading and suppressing diagnostics
    #[arg(long)]
    include_header: bool,
    /// Use this configuration file for every path instead of discovering
    /// .colint.toml or pyproject.toml
    #[arg(long)]
    config: Option<PathBuf>,
}
#[derive(Serialize)]
struct Finding {
    path: String,
    line: usize,
    column: usize,
    code: String,
    name: String,
    severity: Severity,
    message: String,
    recommendation: String,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(status) => ExitCode::from(status),
        Err(error) => {
            eprintln!("colint: {error}");
            ExitCode::from(2)
        }
    }
}

fn run(cli: &Cli) -> Result<u8, String> {
    let mut resolver = ConfigResolver::new(cli.config.as_deref())?;
    let mut sources = Vec::new();
    let mut configs = Vec::new();
    for path in python_files(&cli.paths) {
        match fs::read_to_string(&path) {
            Ok(source) => {
                configs.push(resolver.for_file(&path)?);
                sources.push((path, source));
            }
            Err(e) => eprintln!("colint: cannot read {}: {e}", path.display()),
        }
    }
    let mut discovery_sources = sources.clone();
    discovery_sources.extend(import_path_sources(
        configs.iter().flat_map(|config| &config.import_paths),
    ));
    let qt_model_classes = qt_model_classes(&discovery_sources);
    let mut findings = Vec::new();
    let mut warnings_as_errors = cli.strict;
    for ((path, source), config) in sources.iter().zip(&configs) {
        let found =
            analyze_with_qt_model_classes(path, source, config, cli.strict, &qt_model_classes);
        // Projects may differ, so only warnings from a project that asked for
        // it are escalated.
        warnings_as_errors |= config.warnings_as_errors
            && found
                .iter()
                .any(|finding| finding.severity == Severity::Warning);
        findings.extend(found);
    }
    findings.sort_by(|a, b| {
        (&a.path, a.line, a.column, &a.code).cmp(&(&b.path, b.line, b.column, &b.code))
    });
    if cli.json {
        println!("{}", serde_json::to_string_pretty(&findings).unwrap());
    } else {
        print!("{}", format_human_output(&findings, cli.include_header));
    }
    Ok(exit_status(&findings, warnings_as_errors))
}

fn format_human_finding(finding: &Finding) -> String {
    format!(
        "{}:{}:{}: {} - {} [{}]\n  recommendation: {}",
        finding.path,
        finding.line,
        finding.column,
        finding.code,
        finding.message,
        match finding.severity {
            Severity::Warning => "warning",
            Severity::Error => "error",
        },
        finding.recommendation
    )
}

const HUMAN_OUTPUT_HEADER: &str = "colint diagnostics\n\
Suppress a finding on its line with `# noqa`, or selected codes or rule\n\
names with `# colint: ignore[STY-001,API-005]` or\n\
`# colint: ignore[nested-import]`. For STY-001 nested imports, use\n\
`# NOTE: reason` immediately above one import or an import group; blank lines\n\
do not end that group. For API-008 silent passes, use `# NOTE: reason` inside\n\
the except clause. For GUI-001 widgets without a tooltip, use it directly above\n\
the widget.\n\n";

fn format_human_output(findings: &[Finding], include_header: bool) -> String {
    let mut output = String::new();
    if include_header {
        output.push_str(HUMAN_OUTPUT_HEADER);
    }
    for finding in findings {
        output.push_str(&format_human_finding(finding));
        output.push('\n');
    }
    output
}

fn exit_status(findings: &[Finding], warnings_as_errors: bool) -> u8 {
    if findings
        .iter()
        .any(|finding| finding.severity == Severity::Error)
    {
        2
    } else if warnings_as_errors
        && findings
            .iter()
            .any(|finding| finding.severity == Severity::Warning)
    {
        1
    } else {
        0
    }
}

fn import_path_sources<'a>(
    import_paths: impl Iterator<Item = &'a PathBuf>,
) -> Vec<(PathBuf, String)> {
    let mut roots = import_paths.cloned().collect::<Vec<_>>();
    if let Some(paths) = env::var_os("PYTHONPATH") {
        roots.extend(env::split_paths(&paths));
    }
    roots.sort();
    roots.dedup();
    python_files(&roots)
        .into_iter()
        .filter_map(|path| fs::read_to_string(&path).ok().map(|source| (path, source)))
        .collect()
}
fn ignored(entry: &DirEntry) -> bool {
    entry.file_type().is_dir()
        && matches!(
            entry.file_name().to_string_lossy().as_ref(),
            ".git"
                | ".venv"
                | "venv"
                | "env"
                | "__pycache__"
                | "build"
                | "dist"
                | "node_modules"
                | ".tox"
                | ".mypy_cache"
                | ".pytest_cache"
        )
}
fn python_files(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths
        .iter()
        .flat_map(|p| {
            if p.is_file() {
                vec![p.clone()]
            } else {
                WalkDir::new(p)
                    .into_iter()
                    .filter_entry(|e| !ignored(e))
                    .filter_map(Result::ok)
                    .filter(|e| {
                        e.file_type().is_file() && e.path().extension().is_some_and(|x| x == "py")
                    })
                    .map(|e| e.into_path())
                    .collect()
            }
        })
        .collect()
}

#[cfg(test)]
fn analyze(path: &Path, src: &str, config: &Config, strict: bool) -> Vec<Finding> {
    analyze_with_qt_model_classes(path, src, config, strict, &HashSet::new())
}

fn analyze_with_qt_model_classes(
    path: &Path,
    src: &str,
    config: &Config,
    strict: bool,
    qt_model_classes: &HashSet<String>,
) -> Vec<Finding> {
    let mut parser = TsParser::new();
    parser
        .set_language(&tree_sitter_python::LANGUAGE.into())
        .unwrap();
    let tree = match parser.parse(src, None) {
        Some(t) => t,
        None => return vec![],
    };
    let root = tree.root_node();
    let mut lint = Linter {
        path,
        src,
        cfg: config,
        strict,
        is_test: is_test_path(path),
        pytest_fixtures: pytest_fixture_names(root, src),
        ignored: config.ignored_rules(path),
        out: Vec::new(),
    };
    let functions = local_return_types(root, src);
    let methods = local_method_return_types(root, src);
    let widget_classes = custom_widget_classes(root, src);
    let class_bases = local_class_bases(root, src);
    let suppress_names = suppress_names(root, src);
    walk(root, &mut |n| match n.kind() {
        "import_statement" | "import_from_statement" => lint.check_nested_import(n),
        "assert_statement" => {
            lint.check_assert(n);
            lint.check_pytest_assertion(n);
        }
        "assignment" => {
            lint.check_redundant_annotation(n, &functions, &methods);
            lint.check_widget_assignment(n, &widget_classes);
        }
        "call" => {
            lint.check_logging_call(n);
            lint.check_model_construction(n, qt_model_classes);
            lint.check_empty_tooltip(n);
            lint.check_broad_suppress(n, &suppress_names);
        }
        "except_clause" | "except_group_clause" => {
            lint.check_bare_reraise(n);
            lint.check_silent_pass(n);
        }
        "function_definition" => lint.check_function(n, &class_bases),
        "class_definition" => lint.check_qt_model_subclass(n, qt_model_classes),
        "if_statement" => lint.check_none_comparison(n),
        _ => {}
    });
    lint.check_module_order(root);
    lint.out
}

/// Per-file state shared by every check.
struct Linter<'a> {
    path: &'a Path,
    src: &'a str,
    cfg: &'a Config,
    strict: bool,
    is_test: bool,
    pytest_fixtures: HashSet<String>,
    /// Rules that `per-file-ignores` turns off here, even with `--strict`.
    ignored: HashSet<&'static str>,
    out: Vec<Finding>,
}

impl<'a> Linter<'a> {
    fn text(&self, node: Node) -> &'a str {
        text(node, self.src)
    }

    fn report(&mut self, node: Node, code: &str, message: &str) {
        self.report_with_advice(node, code, message, rule(code).recommendation);
    }

    fn report_with_advice(&mut self, node: Node, code: &str, message: &str, advice: &str) {
        if !enabled(code, self.cfg, self.strict)
            || self.ignored.contains(code)
            || suppressed(node, self.src, code)
        {
            return;
        }
        self.push(node.start_position(), code, message, advice);
    }

    /// Records a finding at `p` without checking enablement or suppressions.
    fn push(&mut self, p: Point, code: &str, message: &str, advice: &str) {
        let r = rule(code);
        self.out.push(Finding {
            path: self.path.display().to_string(),
            line: p.row + 1,
            column: p.column + 1,
            code: code.into(),
            name: r.name.into(),
            severity: r.severity,
            message: message.into(),
            recommendation: advice.into(),
        });
    }

    fn check_function(&mut self, function: Node, class_bases: &HashMap<String, Vec<String>>) {
        self.check_predicate_guard(function);
        self.check_lofting(function);
        self.check_empty_string_returns(function);
        self.check_docstring_markup(function);
        self.check_raises_documentation(function, class_bases);
    }

    // API-001 -------------------------------------------------------------

    /// Reports a function that starts with checks that decide whether it does
    /// anything. All of them are in one finding, at the first check.
    fn check_predicate_guard(&mut self, function: Node) {
        if self.cfg.api001_skip_private_definitions && is_private_definition(function, self.src) {
            return;
        }
        let (Some(name), Some(body)) = (
            function.child_by_field_name("name"),
            function.child_by_field_name("body"),
        ) else {
            return;
        };
        let skip = usize::from(docstring(function).is_some());
        let statements = code_children(body).split_off(skip);
        let Some(&first) = statements.first() else {
            return;
        };
        let checks = preconditions(statements);
        if !checks.is_empty() {
            let message = preconditions_message(text(name, self.src), &checks, self.src);
            self.report(first, "API-001", &message);
        }
    }

    // API-002 -------------------------------------------------------------

    fn check_lofting(&mut self, function: Node) {
        if self.cfg.api002_skip_private_definitions
            && (is_private_definition(function, self.src)
                || enclosing_definition(function)
                    .is_some_and(|parent| parent.kind() == "function_definition"))
        {
            return;
        }
        if has_fixed_signature(function, self.src, &self.pytest_fixtures) {
            return;
        }
        // pytest chooses what to pass to a test by the names of its parameters.
        let is_test_function = function
            .child_by_field_name("name")
            .is_some_and(|name| text(name, self.src).starts_with("test_"));
        if self.is_test && is_test_function {
            return;
        }
        let Some(parameters) = function.child_by_field_name("parameters") else {
            return;
        };
        let Some(body) = function.child_by_field_name("body") else {
            return;
        };
        let mut candidates = Vec::new();
        let parameters = code_children(parameters);
        let mut method_owner = None;
        for &parameter in &parameters {
            let Some((name, splat)) = parameter_name(parameter, self.src) else {
                continue;
            };
            if splat || name == "self" || name == "cls" {
                continue;
            }
            // A simple value is not a larger object that the function could do without.
            let is_simple = parameter_annotation(parameter)
                .is_some_and(|annotation| is_simple_value(text(annotation, self.src)));
            if is_simple {
                continue;
            }
            let uses = references(body, name, self.src);
            let is_path = parameter_annotation(parameter)
                .is_some_and(|annotation| is_path(text(annotation, self.src)));
            let Some(lookups) = lookups_of_one_value(&uses, function, is_path, self.src) else {
                continue;
            };
            // A projection of one object's state may belong on that object.
            // Keep the ordinary advice for queries like index.match(request).
            if parameters.len() == 1
                && lookups.iter().any(|lookup| {
                    lookup
                        .last()
                        .is_some_and(|value| returns_view_of_items(*value, body, self.src))
                })
            {
                method_owner = parameter_annotation(parameter)
                    .map(|annotation| text(annotation, self.src))
                    .filter(|name| {
                        name.starts_with(char::is_uppercase)
                            && name.chars().all(|c| c.is_alphanumeric() || c == '_')
                            && !matches!(*name, "Any" | "Self")
                    });
            }
            let targets = lookups
                .iter()
                .filter_map(|lookup| lookup.last())
                .map(|query| lofting_target(*query, body, self.src))
                .collect::<HashSet<_>>();
            let advice = parameter_annotation(parameter).and_then(|annotation| {
                type_change(text(annotation, self.src), &lookups[0], self.src)
            });
            candidates.push(Loftable {
                advice,
                name,
                value: lookup_text(name, &lookups[0], self.src),
                target: match targets.len() {
                    1 => targets.into_iter().next().flatten(),
                    _ => None,
                },
            });
        }
        if candidates.is_empty() {
            return;
        }
        let quote_all = |text: fn(&Loftable) -> String| {
            let items = candidates.iter().map(text).collect::<Vec<_>>();
            join_human(&items, "and")
        };
        let names = quote_all(|candidate| format!("`{}`", candidate.name));
        let values = quote_all(|candidate| format!("`{}`", candidate.value));
        let targets = candidates
            .iter()
            .map(|candidate| candidate.target.as_deref())
            .collect::<HashSet<_>>();
        let consumer = match targets.into_iter().collect::<Vec<_>>().as_slice() {
            [Some(target)] => format!(" for `{target}`"),
            _ => String::new(),
        };
        if let (Some(owner), Some(name)) = (method_owner, function.child_by_field_name("name")) {
            let name = text(name, self.src);
            let message = format!("parameter {names} is only used to get {values}");
            let advice = format!("If `{name}` needs to know how `{owner}` stores its data, consider making it a method on `{owner}`. Otherwise, pass {values} directly.");
            self.report_lofting(function, &message, &advice);
            return;
        }
        let function_name = function
            .child_by_field_name("name")
            .map_or("", |name| text(name, self.src));
        let advice = candidates
            .iter()
            .map(|candidate| candidate.advise(function_name))
            .collect::<Option<Vec<_>>>();
        let message = if let Some(advice) = advice {
            advice.join("; ")
        } else if candidates.len() == 1 {
            format!("parameter {names} is only used to get {values}{consumer}; let the caller pass that value instead")
        } else {
            format!("parameters {names} are only used to get {values}{consumer}; let the caller pass those values instead")
        };
        self.report_lofting(function, &message, rule("API-002").recommendation);
    }

    fn report_lofting(&mut self, function: Node, message: &str, advice: &str) {
        let name = function
            .child_by_field_name("name")
            .map_or("", |n| self.text(n));
        let test_module = self
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|stem| stem.starts_with("test") || stem.ends_with("_test"));
        let definition = function
            .parent()
            .filter(|node| node.kind() == "decorated_definition")
            .unwrap_or(function);
        if test_module
            && !name.starts_with('_')
            && definition
                .parent()
                .is_some_and(|node| node.kind() == "module")
        {
            let advice = format!("{advice} If other tests import `{name}`, consider moving it to a shared module such as `tests/helpers.py`.");
            self.report_with_advice(function, "API-002", message, &advice);
        } else {
            self.report_with_advice(function, "API-002", message, advice);
        }
    }

    // API-003 -------------------------------------------------------------

    fn check_redundant_annotation(
        &mut self,
        assignment: Node,
        functions: &HashMap<String, String>,
        methods: &HashMap<String, String>,
    ) {
        let (Some(annotation), Some(right)) = (
            assignment.child_by_field_name("type"),
            assignment.child_by_field_name("right"),
        ) else {
            return;
        };
        let mut value = unparen(right);
        if value.kind() == "await" {
            let Some(&awaited) = code_children(value).first() else {
                return;
            };
            value = unparen(awaited);
        }
        if value.kind() != "call" {
            return;
        }
        let Some(callee) = value.child_by_field_name("function") else {
            return;
        };
        let declared = match callee.kind() {
            "identifier" => functions.get(self.text(callee)),
            "attribute" => {
                let object = callee.child_by_field_name("object");
                let attribute = callee.child_by_field_name("attribute");
                match (object, attribute) {
                    (Some(object), Some(attribute))
                        if matches!(self.text(object), "self" | "cls") =>
                    {
                        methods.get(self.text(attribute))
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        if declared.is_some_and(|declared| {
            normalize_annotation(declared) == normalize_annotation(self.text(annotation))
        }) {
            self.report(
                assignment,
                "API-003",
                "local annotation duplicates the direct callee return type",
            );
        }
    }

    // API-004 -------------------------------------------------------------

    fn check_empty_string_returns(&mut self, function: Node) {
        let Some(body) = function.child_by_field_name("body") else {
            return;
        };
        let allows_none = function
            .child_by_field_name("return_type")
            .map_or(true, |annotation| {
                annotation_allows_none(self.text(annotation))
            });
        let message = if allows_none {
            "empty string is returned; use `return None`"
        } else {
            "empty string is returned; use `return None` and add `None` to this function's return annotation"
        };
        let mut returns = Vec::new();
        walk_scope(body, &mut |node| {
            if node.kind() == "return_statement"
                && code_children(node)
                    .first()
                    .is_some_and(|value| is_empty_string(*value, self.src))
            {
                returns.push(node);
            }
        });
        for node in returns {
            self.report(node, "API-004", message);
        }
    }

    // API-005 -------------------------------------------------------------

    fn check_assert(&mut self, assertion: Node) {
        if !self.is_test {
            self.report(assertion, "API-005", "assert is used outside test code");
        }
    }

    // API-006 -------------------------------------------------------------

    /// Inspects only the `if`/`elif` conditions, so a comparison is reported
    /// once at its own location rather than for every enclosing `if`.
    fn check_none_comparison(&mut self, if_statement: Node) {
        let Some(function) = enclosing_function(if_statement) else {
            return;
        };
        let optional = optional_names(function, self.src);
        if optional.is_empty() {
            return;
        }
        let mut conditions = Vec::from_iter(if_statement.child_by_field_name("condition"));
        let mut cursor = if_statement.walk();
        for alternative in if_statement.children_by_field_name("alternative", &mut cursor) {
            if alternative.kind() == "elif_clause" {
                conditions.extend(alternative.child_by_field_name("condition"));
            }
        }
        let mut comparisons = Vec::new();
        for condition in conditions {
            walk(condition, &mut |node| {
                if node.kind() != "comparison_operator" {
                    return;
                }
                let operands = code_children(node);
                let [left, right] = operands.as_slice() else {
                    return;
                };
                let operator = comparison_operator(node, self.src);
                if operator != "is" && operator != "is not" {
                    return;
                }
                let (left, right) = (unparen(*left), unparen(*right));
                let name = match (left.kind(), right.kind()) {
                    ("identifier", "none") => left,
                    ("none", "identifier") => right,
                    _ => return,
                };
                if optional.contains(self.text(name)) {
                    comparisons.push(node);
                }
            });
        }
        for comparison in comparisons {
            let message = format!(
                "consider a polymorphic truthiness check instead of `{}`",
                collapse_whitespace(self.text(comparison))
            );
            self.report(comparison, "API-006", &message);
        }
    }

    // API-007 -------------------------------------------------------------

    /// Reports a handler that only re-raises the caught exception. When a later
    /// clause of the same `try` does anything else, the re-raise may be keeping
    /// the exception away from it, so it is not redundant.
    fn check_bare_reraise(&mut self, clause: Node) {
        if only_reraises(clause, self.src)
            && later_handlers(clause)
                .into_iter()
                .all(|later| only_reraises(later, self.src))
        {
            self.report(
                clause,
                "API-007",
                "except clause only re-raises the exception",
            );
        }
    }

    // API-008 -------------------------------------------------------------

    /// Reports a handler that only contains `pass` or `...`. A NOTE comment
    /// justifies it.
    fn check_silent_pass(&mut self, clause: Node) {
        let statements = handler_statements(clause);
        if statements.is_empty() || !statements.iter().all(|s| is_no_op(*s)) {
            return;
        }
        if !handler_has_note(clause, &statements, self.src) {
            self.report(
                clause,
                "API-008",
                "except clause silently discards the exception without a NOTE comment",
            );
        }
    }

    // API-009 -------------------------------------------------------------

    fn check_broad_suppress(&mut self, call: Node, suppress_names: &HashSet<String>) {
        let (Some(function), Some(arguments)) = (
            call.child_by_field_name("function"),
            call.child_by_field_name("arguments"),
        ) else {
            return;
        };
        let is_suppress = match function.kind() {
            "identifier" => suppress_names.contains(self.text(function)),
            _ => is_attribute_of(function, "contextlib", "suppress", self.src),
        };
        if is_suppress
            && code_children(arguments)
                .into_iter()
                .any(|argument| is_broad_exception(argument, self.src))
        {
            self.report(
                call,
                "API-009",
                "contextlib.suppress silently discards every error",
            );
        }
    }

    // DOC-001 -------------------------------------------------------------

    /// Reports each parameter name in the function's own docstring that is
    /// wrapped in markup other than the configured `[docstring_variable_markup]`,
    /// such as `*bar*`, `"bar"`, or ``` ``bar`` ``` instead of `` `bar` ``.
    fn check_docstring_markup(&mut self, function: Node) {
        let code = "DOC-001";
        if !enabled(code, self.cfg, self.strict) || self.ignored.contains(code) {
            return;
        }
        let Some(parameters) = function.child_by_field_name("parameters") else {
            return;
        };
        let Some(docstring) = docstring(function) else {
            return;
        };
        let Some(body) = string_body_range(docstring, self.src) else {
            return;
        };
        let mut names = Vec::new();
        for parameter in code_children(parameters) {
            if let Some((name, _)) = parameter_name(parameter, self.src) {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
        let markup = &self.cfg.docstring_variable_markup;
        let references = wrapped_parameter_references(&self.src[body.clone()], &names, markup);
        // A comment can only follow the closing quotes, so a suppression there
        // or on the `def` line covers the whole docstring.
        let docstring_suppressed = suppressed(function, self.src, code)
            || suppressed_on_row(function, docstring.end_position().row, self.src, code);
        for reference in references {
            let byte = body.start + reference.offset;
            let p = point_at(self.src, byte);
            if docstring_suppressed || suppressed_on_row(function, p.row, self.src, code) {
                continue;
            }
            let WrappedReference {
                name, open, close, ..
            } = reference;
            let VariableMarkup { start, end } = markup;
            self.push(
                p,
                code,
                &format!(
                    "parameter {name} is written as {open}{name}{close}; use {start}{name}{end}"
                ),
                rule(code).recommendation,
            );
        }
    }

    // DOC-002 -------------------------------------------------------------

    fn check_raises_documentation(
        &mut self,
        function: Node,
        class_bases: &HashMap<String, Vec<String>>,
    ) {
        let Some(docstring) = docstring(function) else {
            return;
        };
        let Some(documented) = documented_raises(self.text(docstring)) else {
            return;
        };
        let Some(body) = function.child_by_field_name("body") else {
            return;
        };
        let raised = direct_raises(body, self.src);
        if !raised.any {
            self.report(
                function,
                "DOC-002",
                "docstring documents Raises but this function has no direct raise",
            );
            return;
        }
        if raised.unknown {
            return;
        }
        let indirect = documented
            .iter()
            .filter(|documented| {
                !raised
                    .names
                    .iter()
                    .any(|raised| is_same_or_subclass(raised, documented, class_bases))
            })
            .map(|name| format!("`{name}`"))
            .collect::<Vec<_>>();
        if !indirect.is_empty() {
            let message = format!(
                "docstring documents {} in Raises but this function does not raise {} directly",
                join_human(&indirect, "and"),
                if indirect.len() == 1 { "it" } else { "them" },
            );
            self.report(function, "DOC-002", &message);
        }
    }

    // STY-001 -------------------------------------------------------------

    /// Only imports inside a function or class are nested. Module-level
    /// conditional imports (`if TYPE_CHECKING:`, `try: ... except ImportError:`)
    /// are still evaluated once at import time and are not reported.
    fn check_nested_import(&mut self, import: Node) {
        if enclosing_definition(import).is_none() || nested_import_has_note(import, self.src) {
            return;
        }
        self.report(
            import,
            "STY-001",
            "nested import requires a preceding NOTE comment",
        );
    }

    // STY-002 -------------------------------------------------------------

    fn check_pytest_assertion(&mut self, assertion: Node) {
        if !self.is_test {
            return;
        }
        let Some(condition) = code_children(assertion).first().map(|n| unparen(*n)) else {
            return;
        };
        if condition.kind() != "comparison_operator" {
            return;
        }
        let operands = code_children(condition);
        let [left, right] = operands.as_slice() else {
            return;
        };
        if comparison_operator(condition, self.src) != "==" {
            return;
        }
        if !is_literal(*left) && is_literal(*right) {
            self.report(
                assertion,
                "STY-002",
                "pytest equality has the actual value on the left",
            );
        }
    }

    // STY-003 -------------------------------------------------------------

    fn check_logging_call(&mut self, call: Node) {
        let Some(message) = logging_message_argument(call, self.src) else {
            return;
        };
        let mut strings = Vec::new();
        match message.kind() {
            "string" => strings.push(message),
            "concatenated_string" => strings.extend(code_children(message)),
            _ => return,
        }
        let unquoted = strings
            .into_iter()
            .filter_map(|string| string_body(string, self.src))
            .any(has_unquoted_placeholder);
        if unquoted {
            self.report(call, "STY-003", "logging placeholder is not quoted");
        }
    }

    // STY-004 -------------------------------------------------------------

    fn check_module_order(&mut self, root: Node) {
        let mut stage = 0;
        for node in code_children(root) {
            let definition = if node.kind() == "decorated_definition" {
                node.child_by_field_name("definition").unwrap_or(node)
            } else {
                node
            };
            let next = match definition.kind() {
                "class_definition" => 1,
                "function_definition" => 2,
                _ if is_main_guard(node, self.src) => continue,
                _ => 0,
            };
            if next < stage {
                let message = if next == 0 {
                    "module declaration appears after a class or function"
                } else {
                    "class appears after a function"
                };
                if is_global_assignment(node) {
                    self.report_with_advice(
                        node,
                        "STY-004",
                        message,
                        "Keep globals above classes and functions. If you can't move this assignment up, \
                         prefer moving constants to an existing or new constants-only module and importing \
                         them at the top. Alternatively, return the value from a function if it can be built on demand.",
                    );
                } else {
                    self.report(node, "STY-004", message);
                }
            }
            stage = stage.max(next);
        }
    }

    // GUI-001 -------------------------------------------------------------

    /// Reports a widget constructed and bound to a name when no
    /// `name.setToolTip(...)` call is reachable from the construction scope.
    /// Inside a class, the scope is every method reachable through `self.`
    /// calls from the constructing method or from any method that reaches it.
    fn check_widget_assignment(&mut self, assignment: Node, widget_classes: &HashSet<String>) {
        let (Some(left), Some(right)) = (
            assignment.child_by_field_name("left"),
            assignment.child_by_field_name("right"),
        ) else {
            return;
        };
        if !matches!(left.kind(), "identifier" | "attribute") {
            return;
        }
        let call = unparen(right);
        if call.kind() != "call" {
            return;
        }
        let Some(constructor) = call
            .child_by_field_name("function")
            .and_then(|function| last_segment(function, self.src))
        else {
            return;
        };
        if !is_widget_class(constructor, widget_classes) {
            return;
        }
        if keyword_argument(call, "toolTip", self.src)
            .is_some_and(|value| !is_empty_string(value, self.src) && value.kind() != "none")
        {
            return;
        }
        let target: String = self
            .text(left)
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let name = target.strip_prefix("self.").unwrap_or(&target);
        let scope = tooltip_scope(assignment, self.src);
        let tooltip = Regex::new(&format!(
            r"(?:^|[^\w.]|\bself\s*\.\s*){}\s*\.\s*setToolTip\s*\(",
            regex::escape(name).replace(r"\.", r"\s*\.\s*")
        ))
        .expect("escaped widget name is a valid regex");
        if !scope.iter().any(|s| tooltip.is_match(s)) && !widget_has_note(assignment, self.src) {
            let message =
                format!("widget `{target}` has no static tooltip on every construction path");
            self.report(assignment, "GUI-001", &message);
        }
    }

    fn check_empty_tooltip(&mut self, call: Node) {
        let Some(function) = call.child_by_field_name("function") else {
            return;
        };
        if function.kind() != "attribute"
            || function
                .child_by_field_name("attribute")
                .map_or(true, |attribute| self.text(attribute) != "setToolTip")
        {
            return;
        }
        let Some(arguments) = call.child_by_field_name("arguments") else {
            return;
        };
        let Some(value) = code_children(arguments).first().map(|n| unparen(*n)) else {
            return;
        };
        let empty = is_empty_string(value, self.src)
            || (value.kind() == "boolean_operator"
                && value
                    .child_by_field_name("right")
                    .is_some_and(|right| is_empty_string(right, self.src)));
        if empty {
            self.report(call, "GUI-001", "tooltip may be empty");
        }
    }

    // GUI-002 -------------------------------------------------------------

    fn check_model_construction(&mut self, call: Node, known: &HashSet<String>) {
        let Some(name) = call
            .child_by_field_name("function")
            .and_then(|function| last_segment(function, self.src))
        else {
            return;
        };
        if !is_qt_model_base(name) && !known.contains(name) {
            return;
        }
        let Some(arguments) = call.child_by_field_name("arguments") else {
            return;
        };
        if arguments.kind() != "argument_list" {
            return;
        }
        let has_parent =
            code_children(arguments)
                .into_iter()
                .any(|argument| match argument.kind() {
                    "keyword_argument" => {
                        argument
                            .child_by_field_name("name")
                            .is_some_and(|key| self.text(key) == "parent")
                            && argument
                                .child_by_field_name("value")
                                .is_some_and(|value| unparen(value).kind() != "none")
                    }
                    "list_splat" | "dictionary_splat" => true,
                    _ => !is_literal(argument),
                });
        if !has_parent {
            self.report(
                call,
                "GUI-002",
                "Qt model or proxy is constructed without a parent",
            );
        }
    }

    fn check_qt_model_subclass(&mut self, class: Node, known: &HashSet<String>) {
        let Some(superclasses) = class.child_by_field_name("superclasses") else {
            return;
        };
        let bases = class_base_names(superclasses, self.src);
        if !bases
            .iter()
            .any(|base| is_qt_model_base(base) || known.contains(base))
        {
            return;
        }
        let forwards = class
            .child_by_field_name("body")
            .and_then(|body| method(body, "__init__", self.src))
            .is_some_and(|init| init_forwards_parent(init, self.src));
        if !forwards {
            self.report(
                class,
                "GUI-002",
                "Qt model subclass initializer must accept parent and forward it to super().__init__()",
            );
        }
    }
}

// Syntax helpers ---------------------------------------------------------

fn walk<'t>(node: Node<'t>, f: &mut impl FnMut(Node<'t>)) {
    f(node);
    let mut c = node.walk();
    for child in node.children(&mut c) {
        walk(child, f);
    }
}

/// Walks one function or class body without entering nested definitions or
/// lambdas, whose statements belong to a different scope.
fn walk_scope<'t>(node: Node<'t>, f: &mut impl FnMut(Node<'t>)) {
    f(node);
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if matches!(
            child.kind(),
            "function_definition" | "class_definition" | "lambda"
        ) {
            continue;
        }
        walk_scope(child, f);
    }
}

fn text<'a>(n: Node, src: &'a str) -> &'a str {
    &src[n.byte_range()]
}

/// Named children, skipping the comment and backslash `line_continuation`
/// extras that Tree-sitter may place between any two tokens.
fn code_children(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| !is_extra(*child))
        .collect()
}

fn is_extra(node: Node) -> bool {
    matches!(node.kind(), "comment" | "line_continuation")
}

fn unparen(mut node: Node) -> Node {
    while node.kind() == "parenthesized_expression" {
        match code_children(node).first() {
            Some(inner) => node = *inner,
            None => break,
        }
    }
    node
}

/// A check at the start of a function that the caller could make instead.
struct Precondition<'t> {
    condition: Node<'t>,
    /// Whether the function needs the condition, or does nothing because of it.
    needed: bool,
}

/// Every check that decides whether a function with these statements does anything.
///
/// Moving one check to the caller may expose another. After `if a: return`, an
/// `elif b: return` becomes the first `if`. This continues until the function
/// starts by doing or deciding something, so a check that depends on earlier work
/// is never included.
fn preconditions(mut statements: Vec<Node>) -> Vec<Precondition> {
    let mut found = Vec::new();
    while !statements.is_empty() {
        let rest = statements.split_off(1);
        let Some((branches, otherwise)) = branches_of(statements[0]) else {
            break;
        };
        let guards = branches
            .iter()
            .take_while(|(_, body)| only_returns_nothing(body))
            .count();
        found.extend(
            branches[..guards]
                .iter()
                .map(|(condition, _)| Precondition {
                    condition: *condition,
                    needed: false,
                }),
        );
        statements = match &branches[guards..] {
            [] => [otherwise.unwrap_or_default(), rest].concat(),
            [(condition, body)] if otherwise.is_none() && rest.is_empty() && !validates(body) => {
                found.push(Precondition {
                    condition: *condition,
                    needed: true,
                });
                body.clone()
            }
            _ => break,
        };
    }
    found
}

/// The condition and statements of each `if` and `elif`, and those of the `else`.
#[allow(clippy::type_complexity)]
fn branches_of<'t>(
    statement: Node<'t>,
) -> Option<(Vec<(Node<'t>, Vec<Node<'t>>)>, Option<Vec<Node<'t>>>)> {
    if statement.kind() != "if_statement" {
        return None;
    }
    let branch = |node: Node<'t>| {
        let body = node.child_by_field_name("consequence")?;
        Some((node.child_by_field_name("condition")?, code_children(body)))
    };
    let mut branches = vec![branch(statement)?];
    let mut otherwise = None;
    let mut cursor = statement.walk();
    for alternative in statement.children_by_field_name("alternative", &mut cursor) {
        match alternative.child_by_field_name("body") {
            Some(body) => otherwise = Some(code_children(body)),
            None => branches.push(branch(alternative)?),
        }
    }
    Some((branches, otherwise))
}

/// Whether the only statement is `return` or `return None`.
fn only_returns_nothing(statements: &[Node]) -> bool {
    let [only] = statements else {
        return false;
    };
    only.kind() == "return_statement"
        && code_children(*only)
            .first()
            .map_or(true, |value| unparen(*value).kind() == "none")
}

/// Whether statements only lead up to a `raise`. Checking is the work of a function
/// that does nothing else.
fn validates(statements: &[Node]) -> bool {
    match statements {
        [only] if only.kind() == "if_statement" => matches!(
            branches_of(*only),
            Some((branches, None)) if branches.len() == 1 && validates(&branches[0].1)
        ),
        _ => statements
            .last()
            .is_some_and(|last| last.kind() == "raise_statement"),
    }
}

/// Explains which checks the caller can make for the function `name`.
fn preconditions_message(name: &str, checks: &[Precondition], src: &str) -> String {
    let checks_text = checks
        .iter()
        .map(|check| {
            let word = if check.needed { "unless" } else { "when" };
            let line = check.condition.start_position().row + 1;
            match one_line(unparen(check.condition), src) {
                Some(condition) if checks.len() == 1 => format!("{word} `{condition}`"),
                Some(condition) => format!("{word} `{condition}` (line {line})"),
                None => format!("{word} the condition on line {line} is met"),
            }
        })
        .collect::<Vec<_>>();
    let advice = if checks.len() == 1 {
        "let the caller check that first"
    } else {
        "let the caller make these checks first, in this order"
    };
    format!(
        "`{name}` does nothing {}; {advice}",
        join_human(&checks_text, "or")
    )
}

/// Writes an expression on one line, without comments or unusual spacing. Gives up
/// on text that would make a message hard to read.
fn one_line(expression: Node, src: &str) -> Option<String> {
    const LONGEST: usize = 60;
    let mut tokens = Vec::new();
    collect_tokens(expression, &mut tokens);
    let mut out = String::new();
    let mut end = expression.start_byte();
    for token in tokens {
        let mut words = text(token, src).to_string();
        if token.kind() != "string" {
            // `is not` is one token, whatever is between its words.
            words = words
                .split_whitespace()
                .filter(|word| *word != "\\")
                .collect::<Vec<_>>()
                .join(" ");
        }
        let spaced = end < token.start_byte()
            && !out.ends_with(['(', '[', '{', '.'])
            && !words.starts_with([')', ']', '}', '.', ',', ':']);
        if spaced {
            out.push(' ');
        }
        out.push_str(&words);
        end = token.end_byte();
    }
    (!out.contains('\n') && out.chars().count() <= LONGEST).then_some(out)
}

fn collect_tokens<'t>(node: Node<'t>, tokens: &mut Vec<Node<'t>>) {
    if is_extra(node) {
        return;
    }
    if node.child_count() == 0 || node.kind() == "string" {
        tokens.push(node);
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_tokens(child, tokens);
    }
}

/// The operator tokens of a two-operand comparison (`==`, `is not`, ...),
/// ignoring comments and line continuations between the operands.
fn comparison_operator(comparison: Node, src: &str) -> String {
    let mut cursor = comparison.walk();
    let tokens = comparison
        .children(&mut cursor)
        .filter(|child| !child.is_named())
        .map(|child| text(child, src))
        .collect::<Vec<_>>();
    collapse_whitespace(&tokens.join(" "))
}

fn collapse_whitespace(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The final name in `name` or `object.attribute`.
fn last_segment<'a>(node: Node, src: &'a str) -> Option<&'a str> {
    match node.kind() {
        "identifier" => Some(text(node, src)),
        "attribute" => node
            .child_by_field_name("attribute")
            .map(|attribute| text(attribute, src)),
        _ => None,
    }
}

fn enclosing_function(node: Node) -> Option<Node> {
    let mut parent = node.parent();
    while let Some(current) = parent {
        if current.kind() == "function_definition" {
            return Some(current);
        }
        parent = current.parent();
    }
    None
}

fn enclosing_definition(node: Node) -> Option<Node> {
    let mut parent = node.parent();
    while let Some(current) = parent {
        if matches!(current.kind(), "function_definition" | "class_definition") {
            return Some(current);
        }
        parent = current.parent();
    }
    None
}

/// The class whose body directly defines `function`, if it is a method.
fn enclosing_class(function: Node) -> Option<Node> {
    let mut parent = function.parent()?;
    if parent.kind() == "decorated_definition" {
        parent = parent.parent()?;
    }
    if parent.kind() != "block" {
        return None;
    }
    parent
        .parent()
        .filter(|class| class.kind() == "class_definition")
}

/// Pytest supplies fixture arguments by name, including in conftest.py and plugins.
fn pytest_fixture_names(root: Node, src: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    let mut cursor = root.walk();
    for statement in root.named_children(&mut cursor) {
        let from_pytest = match statement.kind() {
            "import_statement" => false,
            "import_from_statement"
                if statement
                    .child_by_field_name("module_name")
                    .is_some_and(|module| text(module, src) == "pytest") =>
            {
                true
            }
            _ => continue,
        };
        let mut imports = statement.walk();
        for name in statement.children_by_field_name("name", &mut imports) {
            let original = text(name.child_by_field_name("name").unwrap_or(name), src);
            let alias = text(name.child_by_field_name("alias").unwrap_or(name), src);
            match (from_pytest, original) {
                (false, "pytest") => {
                    names.insert(format!("{alias}.fixture"));
                }
                (true, "fixture") => {
                    names.insert(alias.to_owned());
                }
                _ => {}
            }
        }
    }
    names
}

fn has_fixed_signature(function: Node, src: &str, pytest_fixtures: &HashSet<String>) -> bool {
    let Some(decorated) = function
        .parent()
        .filter(|parent| parent.kind() == "decorated_definition")
    else {
        return false;
    };
    let mut cursor = decorated.walk();
    let found = decorated.named_children(&mut cursor).any(|decorator| {
        if decorator.kind() != "decorator" {
            return false;
        }
        let Some(&expression) = code_children(decorator).first() else {
            return false;
        };
        let target = expression
            .child_by_field_name("function")
            .unwrap_or(expression);
        last_segment(expression, src) == Some("override")
            || pytest_fixtures.contains(text(target, src))
    });
    found
}

/// The parameter's bound name, and whether it is a `*args`/`**kwargs` splat.
fn parameter_name<'a>(parameter: Node, src: &'a str) -> Option<(&'a str, bool)> {
    match parameter.kind() {
        "identifier" => Some((text(parameter, src), false)),
        "typed_parameter" => code_children(parameter)
            .first()
            .and_then(|inner| parameter_name(*inner, src)),
        "default_parameter" | "typed_default_parameter" => parameter
            .child_by_field_name("name")
            .and_then(|name| parameter_name(name, src)),
        "list_splat_pattern" | "dictionary_splat_pattern" => code_children(parameter)
            .first()
            .map(|name| (text(*name, src), true)),
        _ => None,
    }
}

fn parameter_annotation(parameter: Node) -> Option<Node> {
    matches!(
        parameter.kind(),
        "typed_parameter" | "typed_default_parameter"
    )
    .then(|| parameter.child_by_field_name("type"))
    .flatten()
}

/// The string literal that is the first statement of a function or class.
fn docstring(definition: Node) -> Option<Node> {
    let body = definition.child_by_field_name("body")?;
    let first = *code_children(body).first()?;
    if first.kind() != "expression_statement" {
        return None;
    }
    let string = *code_children(first).first()?;
    matches!(string.kind(), "string" | "concatenated_string").then_some(string)
}

/// The raw source between a string's quotes, unless it is a bytes or
/// f-string literal.
fn string_body<'a>(string: Node, src: &'a str) -> Option<&'a str> {
    string_body_range(string, src).map(|range| &src[range])
}

/// The byte range of [`string_body`] within `src`.
fn string_body_range(string: Node, src: &str) -> Option<std::ops::Range<usize>> {
    if string.kind() != "string" {
        return None;
    }
    let mut cursor = string.walk();
    let children = string.children(&mut cursor).collect::<Vec<_>>();
    let start = children.iter().find(|c| c.kind() == "string_start")?;
    let end = children.iter().rev().find(|c| c.kind() == "string_end")?;
    let prefix = text(*start, src).to_ascii_lowercase();
    if prefix.contains('b') || prefix.contains('f') {
        return None;
    }
    Some(start.end_byte()..end.start_byte())
}

fn is_empty_string(node: Node, src: &str) -> bool {
    let node = unparen(node);
    match node.kind() {
        "string" => string_body(node, src).is_some_and(str::is_empty),
        "concatenated_string" => code_children(node)
            .into_iter()
            .all(|part| is_empty_string(part, src)),
        _ => false,
    }
}

fn is_literal(node: Node) -> bool {
    let node = unparen(node);
    match node.kind() {
        "string"
        | "concatenated_string"
        | "integer"
        | "float"
        | "true"
        | "false"
        | "none"
        | "list"
        | "dictionary"
        | "tuple"
        | "set" => true,
        "unary_operator" => node
            .child_by_field_name("argument")
            .is_some_and(|argument| matches!(argument.kind(), "integer" | "float")),
        _ => false,
    }
}

fn keyword_argument<'t>(call: Node<'t>, name: &str, src: &str) -> Option<Node<'t>> {
    let arguments = call.child_by_field_name("arguments")?;
    code_children(arguments).into_iter().find_map(|argument| {
        (argument.kind() == "keyword_argument"
            && argument
                .child_by_field_name("name")
                .is_some_and(|key| text(key, src) == name))
        .then(|| argument.child_by_field_name("value"))
        .flatten()
    })
}

fn method<'t>(class_body: Node<'t>, name: &str, src: &str) -> Option<Node<'t>> {
    class_methods(class_body, src).remove(name)
}

fn class_methods<'t>(class_body: Node<'t>, src: &str) -> HashMap<String, Node<'t>> {
    let mut methods = HashMap::new();
    for child in code_children(class_body) {
        let function = if child.kind() == "decorated_definition" {
            child.child_by_field_name("definition")
        } else {
            Some(child)
        };
        if let Some(function) = function.filter(|f| f.kind() == "function_definition") {
            if let Some(name) = function.child_by_field_name("name") {
                methods.insert(text(name, src).to_string(), function);
            }
        }
    }
    methods
}

// Suppressions ------------------------------------------------------------

/// Suppressions are read from real comments on the finding's first line, so
/// `# noqa` inside a string literal does not hide anything.
fn suppressed(node: Node, src: &str, code: &str) -> bool {
    suppressed_on_row(node, node.start_position().row, src, code)
}

/// Whether a real comment on `row` of the tree containing `node` suppresses
/// `code`.
fn suppressed_on_row(node: Node, row: usize, src: &str, code: &str) -> bool {
    let mut comments = Vec::new();
    collect_comments_on_row(tree_root(node), row, src, &mut comments);
    comments
        .iter()
        .any(|comment| comment_suppresses(comment, code))
}

fn tree_root(mut node: Node) -> Node {
    while let Some(parent) = node.parent() {
        node = parent;
    }
    node
}

fn collect_comments_on_row<'a>(node: Node, row: usize, src: &'a str, out: &mut Vec<&'a str>) {
    if node.start_position().row > row || node.end_position().row < row {
        return;
    }
    if node.kind() == "comment" {
        out.push(text(node, src));
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_comments_on_row(child, row, src, out);
    }
}

/// `# noqa` suppresses everything; `# noqa: A,B` and
/// `# colint: ignore[A,B]` suppress only the listed rule codes or names.
fn comment_suppresses(comment: &str, code: &str) -> bool {
    let noqa = static_regex!(r"(?i)#\s*noqa\b(?:\s*:\s*([\w\-]+(?:\s*,\s*[\w\-]+)*))?");
    let ignore = static_regex!(r"(?i)#\s*colint\s*:\s*ignore\s*\[([^\]]*)\]");
    let name = rule(code).name;
    let lists = |list: &str| {
        list.split(',').any(|entry| {
            let entry = entry.trim();
            entry.eq_ignore_ascii_case(code) || entry.eq_ignore_ascii_case(name)
        })
    };
    noqa.captures_iter(comment)
        .any(|captures| captures.get(1).map_or(true, |list| lists(list.as_str())))
        || ignore
            .captures_iter(comment)
            .any(|captures| lists(&captures[1]))
}

// Configuration -------------------------------------------------------------

fn enabled(code: &str, cfg: &Config, strict: bool) -> bool {
    strict || cfg.rules.get(code).copied().unwrap_or(true)
}

/// A path is test code when its file is `test_*.py`, `*_test.py`,
/// `conftest.py`, or it lives below a `test`, `tests`, or `testing` directory.
/// Substrings such as `latest.py` or `contest/` are not test code.
fn is_test_path(path: &Path) -> bool {
    let file = path
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let stem = file.strip_suffix(".py").unwrap_or(&file);
    if stem.starts_with("test_")
        || stem.ends_with("_test")
        || matches!(stem, "test" | "tests" | "conftest")
    {
        return true;
    }
    path.parent().is_some_and(|parent| {
        parent.components().any(|component| {
            matches!(
                component
                    .as_os_str()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .as_str(),
                "test" | "tests" | "testing"
            )
        })
    })
}

// API-002 helpers -----------------------------------------------------------

/// Whether an annotation only allows built-in immutable values, or `None`, such as
/// `str`, `int | None`, and `Optional[bytes]`. Containers hold other values, so
/// `tuple` and `frozenset` do not count.
fn is_simple_value(annotation: &str) -> bool {
    allows_only(annotation, |name| {
        matches!(name, "bool" | "bytes" | "complex" | "float" | "int" | "str")
    })
}

/// Whether every type that an annotation allows, other than `None`, is `expected`.
fn allows_only(annotation: &str, expected: impl Fn(&str) -> bool) -> bool {
    let mut types = Vec::new();
    push_annotation_types(annotation, &mut types);
    !types.is_empty() && types.into_iter().all(expected)
}

/// The types that an annotation allows, other than `None`. Unions and `Optional`
/// are unwrapped in any combination, and so are quotes.
fn push_annotation_types<'a>(annotation: &'a str, types: &mut Vec<&'a str>) {
    let annotation = annotation.trim().trim_matches(['"', '\'']).trim();
    let members = split_outside_brackets(annotation, '|');
    if members.len() > 1 {
        for member in members {
            push_annotation_types(member, types);
        }
        return;
    }
    let wrapped = annotation
        .strip_suffix(']')
        .and_then(|rest| rest.split_once('['))
        .filter(|(base, _)| {
            matches!(
                base.trim().trim_start_matches("typing."),
                "Optional" | "Union"
            )
        });
    if let Some((_, members)) = wrapped {
        for member in split_outside_brackets(members, ',') {
            push_annotation_types(member, types);
        }
    } else if !matches!(annotation, "" | "None") {
        types.push(annotation);
    }
}

/// Splits at each `separator` that is not inside of square brackets.
fn split_outside_brackets(text: &str, separator: char) -> Vec<&str> {
    let mut depth = 0usize;
    text.split(|character| {
        match character {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0 && character == separator
    })
    .collect()
}

/// Whether an annotation is a path, such as `Path` or `Optional[pathlib.Path]`.
fn is_path(annotation: &str) -> bool {
    allows_only(annotation, |name| {
        matches!(
            name.rsplit('.').next(),
            Some("Path" | "PurePath" | "PurePosixPath" | "PureWindowsPath")
        )
    })
}

/// Whether an attribute gets a part of a path without using the file system.
fn is_path_part(attribute: Node, src: &str) -> bool {
    matches!(
        last_segment(attribute, src),
        Some("name" | "parent" | "stem" | "suffix")
    )
}

/// Identifier nodes that read `name`, excluding attribute names
/// (`other.name`) and keyword names (`call(name=...)`).
fn references<'t>(scope: Node<'t>, name: &str, src: &str) -> Vec<Node<'t>> {
    let mut found = Vec::new();
    walk(scope, &mut |node| {
        if node.kind() != "identifier" || text(node, src) != name {
            return;
        }
        let Some(parent) = node.parent() else {
            found.push(node);
            return;
        };
        let field = |field| parent.child_by_field_name(field) == Some(node);
        let is_attribute_name = parent.kind() == "attribute" && field("attribute");
        let is_keyword_name = parent.kind() == "keyword_argument" && field("name");
        if !is_attribute_name && !is_keyword_name {
            found.push(node);
        }
    });
    found
}

/// A parameter that a function only needs in order to look up one value.
struct Loftable<'a> {
    name: &'a str,
    /// The value that the caller can pass instead, such as `config["paths"]`.
    value: String,
    /// The function that consumes the value, when every use agrees on it.
    target: Option<String>,
    /// How the parameter's type changes, when its type hint tells.
    advice: Option<TypeChange>,
}

impl Loftable<'_> {
    /// Says what to pass to `function` instead, when the type hint tells enough.
    fn advise(&self, function: &str) -> Option<String> {
        let TypeChange { old, new } = self.advice.as_ref()?;
        let (name, value) = (self.name, &self.value);
        let mut advice = format!("pass `{value}` to `{function}` instead of `{name}`");
        if let Some(new) = new.as_ref().filter(|new| *new != old) {
            advice.push_str(&format!(", so that it takes `{new}` instead of `{old}`"));
        }
        Some(advice)
    }
}

/// The type of a parameter, and the type of the value that can replace it.
struct TypeChange {
    old: String,
    /// `None` when the new type is the old one or is unknown, as for slices.
    new: Option<String>,
}

/// The types that a built-in type is made of, such as `str` and `int` for
/// `dict[str, int]`.
fn type_parts(annotation: &str) -> (&str, Vec<&str>) {
    let Some((base, rest)) = annotation.split_once('[') else {
        return (
            annotation.rsplit('.').next().unwrap_or_default(),
            Vec::new(),
        );
    };
    let parts = split_outside_brackets(rest.strip_suffix(']').unwrap_or(rest), ',')
        .into_iter()
        .map(str::trim)
        .collect();
    (base.trim().rsplit('.').next().unwrap_or_default(), parts)
}

fn is_sequence(base: &str) -> bool {
    matches!(
        base,
        "List" | "MutableSequence" | "Sequence" | "Tuple" | "deque" | "list" | "tuple"
    )
}

/// How the type of a parameter changes when the caller does the lookup. This is
/// only known for keys and indices of built-in containers, for views of
/// dictionaries, and for parts of paths.
fn type_change(annotation: &str, accesses: &[Node], src: &str) -> Option<TypeChange> {
    let mut types = Vec::new();
    push_annotation_types(annotation, &mut types);
    let [old] = types.as_slice() else {
        return None;
    };
    let (base, parts) = type_parts(old);
    let new = if accesses.iter().all(|access| access.kind() == "subscript") {
        if !is_sequence(base) && !is_mapping(old) {
            return None;
        }
        accesses
            .iter()
            .try_fold(*old, |container, access| item_type(container, *access, src))
            .map(str::to_string)
    } else if is_mapping(old) && is_view(accesses, src) {
        view_type(&parts, accesses, src)
    } else if is_path(old) && matches!(accesses, [part] if is_path_part(*part, src)) {
        match last_segment(accesses[0], src) {
            Some("parent") => Some((*old).to_string()),
            _ => Some("str".to_string()),
        }
    } else {
        return None;
    };
    Some(TypeChange {
        old: (*old).to_string(),
        new,
    })
}

/// The type that one key or index of `container` gets.
fn item_type<'a>(container: &'a str, access: Node, src: &str) -> Option<&'a str> {
    let mut cursor = access.walk();
    let keys = access
        .children_by_field_name("subscript", &mut cursor)
        .collect::<Vec<_>>();
    let [key] = keys.as_slice() else {
        return None;
    };
    if key.kind() == "slice" {
        return None;
    }
    let (base, parts) = type_parts(container);
    match (base, parts.as_slice()) {
        ("tuple" | "Tuple", [item, "..."]) => Some(item),
        ("tuple" | "Tuple", _) => {
            let index = text(*key, src).parse::<isize>().ok()?;
            let position = if index < 0 {
                parts.len().checked_sub(index.unsigned_abs())?
            } else {
                index.unsigned_abs()
            };
            parts.get(position).copied()
        }
        (_, [item]) if is_sequence(base) => Some(item),
        (_, [_, value]) if is_mapping(container) => Some(value),
        _ => None,
    }
}

/// Whether an annotation is a dictionary, such as `dict[str, int]` or `Mapping`.
fn is_mapping(annotation: &str) -> bool {
    matches!(
        type_parts(annotation).0,
        "Dict" | "Mapping" | "MutableMapping" | "OrderedDict" | "defaultdict" | "dict"
    )
}

/// Whether a lookup is a view of a whole dictionary, such as `.items()`.
fn is_view(accesses: &[Node], src: &str) -> bool {
    matches!(accesses, [attribute, call]
        if call.kind() == "call"
            && matches!(last_segment(*attribute, src), Some("items" | "keys" | "values")))
}

/// What a function can take instead of a dictionary that it only views.
fn view_type(parts: &[&str], accesses: &[Node], src: &str) -> Option<String> {
    let ([key, value], [attribute, call]) = (parts, accesses) else {
        return None;
    };
    let item = match last_segment(*attribute, src)? {
        "keys" => (*key).to_string(),
        "values" => (*value).to_string(),
        _ => format!("tuple[{key}, {value}]"),
    };
    // An `Iterable` has no length and may only be read once.
    let is_sized = call.parent().is_some_and(|parent| match parent.kind() {
        "argument_list" => parent
            .parent()
            .and_then(|outer| outer.child_by_field_name("function"))
            .is_some_and(|function| text(function, src) == "len"),
        "comparison_operator" => true,
        _ => false,
    });
    let kind = if is_sized { "Collection" } else { "Iterable" };
    Some(format!("collections.abc.{kind}[{item}]"))
}

/// The lookup that each of `uses` makes, when they all get the same value.
///
/// Several uses must repeat one hard-coded lookup, such as `thing["foo"][-1]`.
/// Calls do not count there because each one may return something else, but what
/// they are called on does: `thing["foo"].upper()` only needs `thing["foo"]`.
fn lookups_of_one_value<'t>(
    uses: &[Node<'t>],
    function: Node<'t>,
    is_path: bool,
    src: &str,
) -> Option<Vec<Vec<Node<'t>>>> {
    let mut lookups = uses
        .iter()
        .map(|reference| {
            let mut accesses = fixed_accesses(*reference);
            truncate_at_computed_call(&mut accesses, function, src);
            accesses
        })
        .collect::<Vec<_>>();
    if lookups.len() > 1 {
        for lookup in &mut lookups {
            truncate_at_call(lookup, |calls| calls.first().copied());
        }
    }
    let expected = lookup_tokens(lookups.first()?, src);
    let gets_the_value = |lookup: &Vec<Node>| match lookup.as_slice() {
        [] => false,
        // A plain `thing.value` is not a query, but a part of a path is.
        [only] if only.kind() == "attribute" && !(is_path && is_path_part(*only, src)) => false,
        lookup => lookup_tokens(lookup, src) == expected,
    };
    lookups.iter().all(gets_the_value).then_some(lookups)
}

/// Drops a call whose arguments only exist inside of the function, such as
/// `thing.get(key)` in a loop over `key`, and everything after it.
fn truncate_at_computed_call(accesses: &mut Vec<Node>, function: Node, src: &str) {
    let computed = accesses.iter().position(|access| {
        let mut found = false;
        if let Some(arguments) = access.child_by_field_name("arguments") {
            walk(arguments, &mut |node| {
                found |= node.kind() == "identifier" && is_bound_inside(node, function, src);
            });
        }
        found
    });
    let Some(call) = computed else {
        return;
    };
    accesses.truncate(call);
    if accesses
        .last()
        .is_some_and(|access| access.kind() == "attribute")
    {
        accesses.pop();
    }
}

/// Whether `identifier` reads a name that only has its value inside of `function`:
/// one that it assigns, or one of a comprehension, lambda, or nested function.
fn is_bound_inside(identifier: Node, function: Node, src: &str) -> bool {
    let is_name_of_something_else = identifier.parent().is_some_and(|parent| {
        let field = |field| parent.child_by_field_name(field) == Some(identifier);
        (parent.kind() == "attribute" && field("attribute"))
            || (parent.kind() == "keyword_argument" && field("name"))
    });
    if is_name_of_something_else {
        return false;
    }
    let name = text(identifier, src);
    let is_name = |node: Node| node.kind() == "identifier" && text(node, src) == name;
    let mut scope = identifier;
    while let Some(parent) = scope.parent() {
        scope = parent;
        let is_bound = match scope.kind() {
            "dictionary_comprehension"
            | "generator_expression"
            | "list_comprehension"
            | "set_comprehension" => code_children(scope)
                .into_iter()
                .filter(|clause| clause.kind() == "for_in_clause")
                .filter_map(|clause| clause.child_by_field_name("left"))
                .any(|target| {
                    let mut found = false;
                    walk(target, &mut |node| found |= is_name(node));
                    found
                }),
            "function_definition" | "lambda" => {
                assigns(scope, name, src)
                    || (scope != function
                        && scope
                            .child_by_field_name("parameters")
                            .is_some_and(|parameters| {
                                code_children(parameters)
                                    .into_iter()
                                    .filter_map(|parameter| parameter_name(parameter, src))
                                    .any(|(parameter, _)| parameter == name)
                            }))
            }
            _ => false,
        };
        if is_bound {
            return true;
        }
        if scope == function {
            break;
        }
    }
    false
}

/// Whether the own scope of a function assigns `name`. Names of comprehensions
/// and of nested definitions belong to other scopes.
fn assigns(function: Node, name: &str, src: &str) -> bool {
    let Some(body) = function.child_by_field_name("body") else {
        return false;
    };
    let mut found = false;
    walk_scope(body, &mut |node| {
        found |= node.kind() == "identifier"
            && text(node, src) == name
            && is_write_target(node)
            && !is_comprehension_target(node);
    });
    found
}

fn is_comprehension_target(node: Node) -> bool {
    let mut parent = node.parent();
    while let Some(current) = parent {
        if current.kind() == "for_in_clause" {
            return true;
        }
        parent = current.parent();
    }
    false
}

/// Whether a looked-up value, directly or through a local, is what a returned
/// comprehension loops over, and something is read from inside of its items. Such
/// a function is a view of its parameter, such as the status of each step.
fn returns_view_of_items(value: Node, body: Node, src: &str) -> bool {
    let value = outer_parentheses(value);
    let Some(parent) = value.parent() else {
        return false;
    };
    let is_right = parent.child_by_field_name("right") == Some(value);
    match parent.kind() {
        "for_in_clause" if is_right => is_returned_view(parent, src),
        "assignment" if is_right => {
            let Some(local) = parent
                .child_by_field_name("left")
                .filter(|left| left.kind() == "identifier")
            else {
                return false;
            };
            references(body, text(local, src), src)
                .into_iter()
                .filter_map(|reference| reference.parent())
                .any(|user| user.kind() == "for_in_clause" && is_returned_view(user, src))
        }
        _ => false,
    }
}

/// Whether the comprehension of a `for` clause is returned and looks inside of
/// what it loops over, such as `step["status"]` or `user.name`.
fn is_returned_view(clause: Node, src: &str) -> bool {
    let (Some(target), Some(comprehension)) = (clause.child_by_field_name("left"), clause.parent())
    else {
        return false;
    };
    if !is_returned(comprehension, src) {
        return false;
    }
    let mut reads = false;
    walk(target, &mut |name| {
        if name.kind() == "identifier" {
            reads |= references(comprehension, text(name, src), src)
                .into_iter()
                .any(|reference| next_access(reference).is_some());
        }
    });
    reads
}

/// Whether `node` is returned, as it is or as a collection such as `tuple(node)`.
fn is_returned(node: Node, src: &str) -> bool {
    let node = outer_parentheses(node);
    let Some(parent) = node.parent() else {
        return false;
    };
    let is_collected = |call: Node| {
        call.kind() == "call"
            && call
                .child_by_field_name("function")
                .is_some_and(|function| {
                    matches!(
                        text(function, src),
                        "dict" | "frozenset" | "list" | "set" | "sorted" | "tuple"
                    )
                })
    };
    match parent.kind() {
        "return_statement" => true,
        // A generator is its own argument list, as in `tuple(x for x in y)`.
        "call" => is_collected(parent) && is_returned(parent, src),
        "argument_list" => parent
            .parent()
            .is_some_and(|call| is_collected(call) && is_returned(call, src)),
        _ => false,
    }
}

/// Writes a lookup on one line, without unusual spacing or needless parentheses.
fn lookup_text(name: &str, accesses: &[Node], src: &str) -> String {
    let mut out = name.to_string();
    for access in accesses {
        let object = access.child_by_field_name("value");
        let mut cursor = access.walk();
        match access.kind() {
            "attribute" => {
                out.push('.');
                out.push_str(last_segment(*access, src).unwrap_or_default());
            }
            "call" => out.push_str(&arguments_text(*access, src)),
            _ => access
                .children(&mut cursor)
                .filter(|child| Some(*child) != object)
                .for_each(|child| push_key(child, src, &mut out)),
        }
    }
    out
}

/// The arguments of a call, or `(...)` when repeating them would not help.
fn arguments_text(call: Node, src: &str) -> String {
    const LONGEST: usize = 40;
    let arguments = call
        .child_by_field_name("arguments")
        .map_or("()", |arguments| text(arguments, src));
    let inner = arguments
        .strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(arguments)
        .trim();
    if inner.is_empty() {
        "()".to_string()
    } else if arguments.contains('\n') || inner.chars().count() > LONGEST {
        "(...)".to_string()
    } else {
        format!("({inner})")
    }
}

/// Appends part of a fixed key, such as `[`, `"foo"`, or `-1`.
fn push_key(node: Node, src: &str, out: &mut String) {
    match node.kind() {
        "comment" | "line_continuation" => {}
        "string" => {
            if out.ends_with([',', '"', '\'']) {
                out.push(' ');
            }
            let string = text(node, src);
            out.push_str(if string.contains('\n') { "..." } else { string });
        }
        _ if node.child_count() == 0 => {
            let token = text(node, src);
            if out.ends_with(',') && !matches!(token, "]" | ")") {
                out.push(' ');
            }
            out.push_str(token);
        }
        _ => {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                push_key(child, src, out);
            }
        }
    }
}

/// The attributes, method calls, and fixed keys applied to `reference`, from the
/// inside out: `thing.value()`, `thing["foo"][-1]`, `thing.foo.bar`, `thing[1:]`.
/// Stops at the first computed key.
///
/// A write or an action needs the object that it changes, so only the accesses
/// that lead to that object count: `thing["foo"]` for `thing["foo"]["bar"] = 1`
/// and for `thing["foo"].append(1)`, but nothing for `thing["foo"] = 1`.
fn fixed_accesses(reference: Node) -> Vec<Node> {
    let mut accesses = Vec::new();
    let mut value = reference;
    while let Some(access) = next_access(value) {
        accesses.push(access);
        value = access;
    }
    if is_write_target(value) {
        accesses.pop();
    } else if is_discarded_call(value) {
        truncate_at_call(&mut accesses, |calls| calls.last().copied());
    }
    let computed = accesses
        .iter()
        .position(|access| access.kind() == "subscript" && !has_fixed_key(*access));
    accesses.truncate(computed.unwrap_or(accesses.len()));
    accesses
}

/// Whether `node` is a call that is a statement by itself, as in `thing.run()`
/// and `await thing.run()`. It is made for its effect, not to get a value.
fn is_discarded_call(node: Node) -> bool {
    if node.kind() != "call" {
        return false;
    }
    let mut statement = outer_parentheses(node).parent();
    if let Some(awaited) = statement.filter(|parent| parent.kind() == "await") {
        statement = outer_parentheses(awaited).parent();
    }
    statement.is_some_and(|parent| parent.kind() == "expression_statement")
}

/// Drops the chosen call, the method name it calls, and everything after it.
fn truncate_at_call(accesses: &mut Vec<Node>, choose: fn(&[usize]) -> Option<usize>) {
    let calls = accesses
        .iter()
        .enumerate()
        .filter(|(_, access)| access.kind() == "call")
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let Some(call) = choose(&calls) else {
        return;
    };
    accesses.truncate(call);
    if accesses
        .last()
        .is_some_and(|access| access.kind() == "attribute")
    {
        accesses.pop();
    }
}

/// The tokens of a lookup without the object it starts from. They are the same
/// for `thing["foo"]` and `thing[ 'foo' ]`.
fn lookup_tokens(accesses: &[Node], src: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for access in accesses {
        let object = access
            .child_by_field_name("object")
            .or_else(|| access.child_by_field_name("value"));
        let mut cursor = access.walk();
        for child in access.children(&mut cursor) {
            if Some(child) != object {
                push_tokens(child, src, &mut tokens);
            }
        }
    }
    tokens
}

fn push_tokens(node: Node, src: &str, tokens: &mut Vec<String>) {
    match node.kind() {
        "comment" | "line_continuation" | "string_end" => {}
        // Keep the prefix, such as `b`, but not the style of the quotes.
        "string_start" => {
            let prefix = text(node, src).trim_end_matches(['"', '\'']);
            tokens.push(format!("{}\"", prefix.to_ascii_lowercase()));
        }
        // Escape sequences are children, but the text around them is not.
        "string_content" => tokens.push(text(node, src).to_string()),
        _ if node.child_count() == 0 => tokens.push(text(node, src).to_string()),
        _ => {
            let mut cursor = node.walk();
            for child in node.children(&mut cursor) {
                push_tokens(child, src, tokens);
            }
        }
    }
}

/// The attribute, call, or subscript applied directly to `value`.
fn next_access(value: Node) -> Option<Node> {
    let value = outer_parentheses(value);
    let parent = value.parent()?;
    let is_applied_to = |field| parent.child_by_field_name(field) == Some(value);
    let is_access = match parent.kind() {
        "attribute" => is_applied_to("object"),
        // `thing()` uses the whole object, but `thing.value()` queries it.
        "call" => is_applied_to("function") && value.kind() != "identifier",
        "subscript" => is_applied_to("value"),
        _ => false,
    };
    is_access.then_some(parent)
}

fn outer_parentheses(mut node: Node) -> Node {
    while let Some(parent) = node
        .parent()
        .filter(|parent| parent.kind() == "parenthesized_expression")
    {
        node = parent;
    }
    node
}

/// Whether a subscript only uses literal keys, so that the caller can use them too.
/// Computed keys may depend on the function's own variables. A full slice, such
/// as `thing[:]`, has no key because it still reads everything.
fn has_fixed_key(subscript: Node) -> bool {
    let mut cursor = subscript.walk();
    let keys = subscript
        .children_by_field_name("subscript", &mut cursor)
        .filter(|key| key.is_named() && !is_extra(*key))
        .collect::<Vec<_>>();
    let is_full_slice = |key: &Node| key.kind() == "slice" && code_children(*key).is_empty();
    !keys.iter().all(is_full_slice) && keys.into_iter().all(is_fixed_key)
}

fn is_fixed_key(node: Node) -> bool {
    match node.kind() {
        "integer" | "float" | "true" | "false" | "none" => true,
        "string" => code_children(node)
            .iter()
            .all(|part| part.kind() != "interpolation"),
        "concatenated_string"
        | "parenthesized_expression"
        | "slice"
        | "tuple"
        | "unary_operator" => code_children(node).into_iter().all(is_fixed_key),
        _ => false,
    }
}

/// Whether `node` is assigned to or deleted, alone or while unpacking.
fn is_write_target(node: Node) -> bool {
    let mut target = node;
    while let Some(parent) = target.parent() {
        match parent.kind() {
            "as_pattern_target" | "delete_statement" => return true,
            "named_expression" => return parent.child_by_field_name("name") == Some(target),
            "assignment" | "augmented_assignment" | "for_statement" | "for_in_clause" => {
                return parent.child_by_field_name("left") == Some(target);
            }
            "expression_list"
            | "list"
            | "list_pattern"
            | "list_splat_pattern"
            | "parenthesized_expression"
            | "pattern_list"
            | "tuple"
            | "tuple_pattern" => target = parent,
            _ => return false,
        }
    }
    false
}

/// The function that directly consumes a queried value, either as an
/// argument (`consume(thing.value())`) or through a local
/// (`value = thing.value(); consume(value)`).
fn lofting_target(query: Node, body: Node, src: &str) -> Option<String> {
    let mut node = query;
    loop {
        let parent = node.parent()?;
        match parent.kind() {
            "parenthesized_expression" | "keyword_argument" => node = parent,
            "argument_list" => {
                return parent
                    .parent()
                    .and_then(|call| call.child_by_field_name("function"))
                    .and_then(|function| last_segment(function, src))
                    .map(str::to_string);
            }
            "assignment" if parent.child_by_field_name("right") == Some(node) => {
                let local = parent
                    .child_by_field_name("left")
                    .filter(|left| left.kind() == "identifier")?;
                return consumer_of(body, text(local, src), src);
            }
            _ => return None,
        }
    }
}

fn consumer_of(body: Node, local: &str, src: &str) -> Option<String> {
    let mut consumer = None;
    walk(body, &mut |node| {
        if consumer.is_some() || node.kind() != "call" {
            return;
        }
        let Some(arguments) = node.child_by_field_name("arguments") else {
            return;
        };
        let passes_local = code_children(arguments).into_iter().any(|argument| {
            let value = if argument.kind() == "keyword_argument" {
                argument.child_by_field_name("value")
            } else {
                Some(argument)
            };
            value.is_some_and(|value| {
                let value = unparen(value);
                value.kind() == "identifier" && text(value, src) == local
            })
        });
        if passes_local {
            consumer = node
                .child_by_field_name("function")
                .and_then(|function| last_segment(function, src))
                .map(str::to_string);
        }
    });
    consumer
}

fn join_human(items: &[String], conjunction: &str) -> String {
    match items {
        [] => String::new(),
        [item] => item.clone(),
        [first, second] => format!("{first} {conjunction} {second}"),
        _ => format!(
            "{}, {conjunction} {}",
            items[..items.len() - 1].join(", "),
            items.last().unwrap()
        ),
    }
}

/// A definition is private when its own name starts with `_`, or when it is a
/// method of a class whose name starts with `_`. This includes dunder members.
fn is_private_definition(function: Node, src: &str) -> bool {
    if function
        .child_by_field_name("name")
        .is_some_and(|name| text(name, src).starts_with('_'))
    {
        return true;
    }
    let mut parent = function.parent();
    while let Some(node) = parent {
        if node.kind() == "class_definition"
            && node
                .child_by_field_name("name")
                .is_some_and(|name| text(name, src).starts_with('_'))
        {
            return true;
        }
        parent = node.parent();
    }
    false
}

// API-003 helpers -----------------------------------------------------------

/// Return annotations of functions that are not methods, keyed by name.
fn local_return_types(root: Node, src: &str) -> HashMap<String, String> {
    return_types(root, src, false)
}

/// Return annotations of methods, keyed by method name.
fn local_method_return_types(root: Node, src: &str) -> HashMap<String, String> {
    return_types(root, src, true)
}

fn return_types(root: Node, src: &str, methods: bool) -> HashMap<String, String> {
    let mut x = HashMap::new();
    walk(root, &mut |n| {
        if n.kind() == "function_definition" && enclosing_class(n).is_some() == methods {
            if let (Some(name), Some(ret)) = (
                n.child_by_field_name("name"),
                n.child_by_field_name("return_type"),
            ) {
                x.insert(text(name, src).to_string(), text(ret, src).to_string());
            }
        }
    });
    x
}

/// Removes whitespace, trailing commas, and one level of string quoting, so
/// `list[ str ]`, `list[str,]`, and `"list[str]"` compare equal.
fn normalize_annotation(annotation: &str) -> String {
    let compact = static_regex!(r"#[^\n]*")
        .replace_all(annotation, "")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .replace(",]", "]");
    for quote in ['"', '\''] {
        if let Some(inner) = compact
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner.to_string();
        }
    }
    compact
}

// API-004 / API-006 helpers -------------------------------------------------

fn annotation_allows_none(annotation: &str) -> bool {
    static_regex!(r"\bNone\b|\bOptional\s*\[").is_match(annotation)
}

/// Parameters and annotated locals of `function` whose annotation includes
/// `None` (`X | None`, `None | X`, `Optional[X]`, `Union[X, None]`).
fn optional_names(function: Node, src: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    if let Some(parameters) = function.child_by_field_name("parameters") {
        for parameter in code_children(parameters) {
            if let (Some((name, false)), Some(annotation)) = (
                parameter_name(parameter, src),
                parameter_annotation(parameter),
            ) {
                if annotation_allows_none(text(annotation, src)) {
                    names.insert(name.to_string());
                }
            }
        }
    }
    if let Some(body) = function.child_by_field_name("body") {
        walk_scope(body, &mut |node| {
            if node.kind() != "assignment" {
                return;
            }
            if let (Some(left), Some(annotation)) = (
                node.child_by_field_name("left"),
                node.child_by_field_name("type"),
            ) {
                if left.kind() == "identifier" && annotation_allows_none(text(annotation, src)) {
                    names.insert(text(left, src).to_string());
                }
            }
        });
    }
    names
}

// DOC-001 helpers -----------------------------------------------------------

/// A parameter name in a docstring wrapped by a matching pair of markup
/// characters, e.g. `*bar*`; `offset` is the byte offset of the opening markup.
#[derive(Debug, PartialEq, Eq)]
struct WrappedReference<'a> {
    offset: usize,
    name: &'a str,
    open: &'a str,
    close: &'a str,
}

/// Characters that may wrap a parameter name to mark it up in a docstring.
fn is_variable_wrapper(c: char) -> bool {
    matches!(
        c,
        '*' | '"' | '\'' | '`' | '\u{201C}' | '\u{201D}' | '\u{2018}' | '\u{2019}'
    )
}

fn is_identifier_char(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// The closing markup expected for an opening run, e.g. `**` for `**` and a
/// right curly quote for a left curly quote.
fn mirrored_wrapper(open: &str) -> String {
    open.chars()
        .rev()
        .map(|c| match c {
            '\u{201C}' => '\u{201D}',
            '\u{2018}' => '\u{2019}',
            other => other,
        })
        .collect()
}

/// Every reference to one of `names` in `docstring` that is wrapped in markup
/// other than `markup`. Bare names are ignored because they may not refer to
/// the parameter, as are Google-style `name:` entries, doctest examples, fenced
/// code blocks, and words embedded in an expression such as `2*x*3`. A
/// one-character name is only reported for `*x*`/`**x**` emphasis because a
/// quoted single character is usually a value, such as mode `'r'`.
fn wrapped_parameter_references<'a>(
    docstring: &'a str,
    names: &[&str],
    markup: &VariableMarkup,
) -> Vec<WrappedReference<'a>> {
    let start_run: String = {
        let run: Vec<char> = markup
            .start
            .chars()
            .rev()
            .take_while(|c| is_variable_wrapper(*c))
            .collect();
        run.into_iter().rev().collect()
    };
    let end_run: String = markup
        .end
        .chars()
        .take_while(|c| is_variable_wrapper(*c))
        .collect();
    let mut references = Vec::new();
    let mut in_fence = false;
    let mut in_doctest = false;
    let mut line_start = 0;
    for raw_line in docstring.split_inclusive('\n') {
        let offset = line_start;
        line_start += raw_line.len();
        let line = raw_line.trim_end_matches(['\n', '\r']);
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if trimmed.is_empty() {
            in_doctest = false;
            continue;
        }
        if trimmed.starts_with(">>>") {
            in_doctest = true;
        }
        if in_fence || in_doctest {
            continue;
        }
        let mut matches: Vec<_> = names
            .iter()
            .flat_map(|name| line.match_indices(*name))
            .collect();
        matches.sort_unstable();
        for (i, name) in matches {
            let before = &line[..i];
            let after = &line[i + name.len()..];
            if before.chars().next_back().is_some_and(is_identifier_char)
                || after.chars().next().is_some_and(is_identifier_char)
            {
                continue;
            }
            let open_len: usize = before
                .chars()
                .rev()
                .take_while(|c| is_variable_wrapper(*c))
                .map(char::len_utf8)
                .sum();
            let open = &before[before.len() - open_len..];
            if open.is_empty() {
                continue;
            }
            // A possessive apostrophe after the closing marker belongs to
            // the sentence, as in *task*'s branch.
            let expected = mirrored_wrapper(open);
            let Some(rest) = after.strip_prefix(&expected) else {
                continue;
            };
            let close = &after[..expected.len()];
            let outside_before = before[..before.len() - open_len].chars().next_back();
            let outside_after = rest.chars().next();
            if outside_after.is_some_and(is_variable_wrapper)
                && !rest.starts_with("'s")
                && !rest.starts_with("’s")
            {
                continue;
            }
            if outside_before.is_some_and(is_identifier_char)
                || outside_after.is_some_and(is_identifier_char)
            {
                continue;
            }
            if name.chars().count() == 1 && open.chars().any(|c| c != '*') {
                continue;
            }
            let configured = before.ends_with(markup.start.as_str())
                && after.starts_with(markup.end.as_str())
                && open == start_run
                && close == end_run;
            if configured {
                continue;
            }
            references.push(WrappedReference {
                offset: offset + i - open_len,
                name,
                open,
                close,
            });
        }
    }
    references
}

/// The row and byte column of `byte` in `src`, as Tree-sitter reports them.
fn point_at(src: &str, byte: usize) -> Point {
    let line_start = src[..byte].rfind('\n').map_or(0, |i| i + 1);
    Point {
        row: src[..byte].matches('\n').count(),
        column: byte - line_start,
    }
}

// DOC-002 helpers -----------------------------------------------------------

/// The exception names listed in a Google-style `Raises:` section, or `None`
/// when the docstring has no such section.
fn documented_raises(docstring: &str) -> Option<Vec<String>> {
    let lines = docstring.lines().collect::<Vec<_>>();
    let header = lines
        .iter()
        .position(|line| line.trim_start().starts_with("Raises:"))?;
    let indentation = |line: &str| line.len() - line.trim_start().len();
    let header_indentation = indentation(lines[header]);
    let entry = static_regex!(r"^([A-Za-z_][\w.]*)\s*(?::|$)");
    let mut entry_indentation = None;
    let mut names = Vec::new();
    // The inline form, `Raises: ValueError if ...`.
    let inline = lines[header].trim_start()["Raises:".len()..].trim();
    if let Some(name) = static_regex!(r"^([A-Z][\w.]*)").captures(inline) {
        let name = &name[1];
        names.push(name.rsplit('.').next().unwrap_or(name).to_string());
    }
    for line in &lines[header + 1..] {
        if line.trim().is_empty() {
            continue;
        }
        let current = indentation(line);
        if current <= header_indentation {
            break;
        }
        if current != *entry_indentation.get_or_insert(current) {
            continue;
        }
        if let Some(captures) = entry.captures(line.trim()) {
            let name = &captures[1];
            names.push(name.rsplit('.').next().unwrap_or(name).to_string());
        }
    }
    Some(names)
}

#[derive(Default)]
struct DirectRaises {
    /// The function has at least one direct `raise`.
    any: bool,
    /// A raise whose exception type cannot be determined statically.
    unknown: bool,
    names: HashSet<String>,
}

fn direct_raises(body: Node, src: &str) -> DirectRaises {
    let mut raises = DirectRaises::default();
    walk_scope(body, &mut |node| {
        if node.kind() != "raise_statement" {
            return;
        }
        raises.any = true;
        let exception = code_children(node).first().map(|n| unparen(*n));
        let resolved = match exception {
            None => handled_exceptions(node, None, src),
            Some(exception) => {
                let class = if exception.kind() == "call" {
                    exception.child_by_field_name("function")
                } else {
                    Some(exception)
                };
                match class.and_then(|class| last_segment(class, src)) {
                    Some(name) if name.starts_with(|c: char| c.is_ascii_uppercase()) => {
                        Some(vec![name.to_string()])
                    }
                    Some(name) => handled_exceptions(node, Some(name), src),
                    None => None,
                }
            }
        };
        match resolved {
            Some(names) => raises.names.extend(names),
            None => raises.unknown = true,
        }
    });
    raises
}

/// The exception types of the nearest enclosing `except` clause, for a bare
/// `raise` (`alias` is `None`) or `raise alias` of that clause's `as` name.
fn handled_exceptions(node: Node, alias: Option<&str>, src: &str) -> Option<Vec<String>> {
    let mut parent = node.parent();
    while let Some(current) = parent {
        if matches!(current.kind(), "function_definition" | "class_definition") {
            return None;
        }
        if current.kind() == "except_clause" {
            let body = code_children(current)
                .into_iter()
                .find(|child| child.kind() == "block")?;
            let header = src[current.start_byte()..body.start_byte()]
                .trim()
                .trim_start_matches("except")
                .trim_start_matches('*')
                .trim()
                .trim_end_matches(':');
            let (types, bound) = match header.rsplit_once(" as ") {
                Some((types, bound)) => (types, Some(bound.trim())),
                None => (header, None),
            };
            if alias.is_some() && alias != bound {
                return None;
            }
            let names = types
                .trim()
                .trim_start_matches('(')
                .trim_end_matches(')')
                .split(',')
                .map(|name| name.trim().rsplit('.').next().unwrap_or("").to_string())
                .filter(|name| !name.is_empty())
                .collect::<Vec<_>>();
            return (!names.is_empty()).then_some(names);
        }
        parent = current.parent();
    }
    None
}

fn local_class_bases(root: Node, src: &str) -> HashMap<String, Vec<String>> {
    let mut bases = HashMap::new();
    walk(root, &mut |node| {
        if node.kind() != "class_definition" {
            return;
        }
        if let (Some(name), Some(superclasses)) = (
            node.child_by_field_name("name"),
            node.child_by_field_name("superclasses"),
        ) {
            bases.insert(
                text(name, src).to_string(),
                class_base_names(superclasses, src),
            );
        }
    });
    bases
}

fn is_same_or_subclass(
    raised: &str,
    documented: &str,
    bases: &HashMap<String, Vec<String>>,
) -> bool {
    let mut pending = vec![raised.to_string()];
    let mut seen = HashSet::new();
    while let Some(name) = pending.pop() {
        if name == documented {
            return true;
        }
        if seen.insert(name.clone()) {
            pending.extend(bases.get(&name).into_iter().flatten().cloned());
        }
    }
    false
}

// Exception handling helpers (API-007, API-008, API-009) ---------------------

fn handler_statements(clause: Node) -> Vec<Node> {
    code_children(clause)
        .into_iter()
        .find(|child| child.kind() == "block")
        .map(code_children)
        .unwrap_or_default()
}

/// The `except` clauses that follow `clause` in the same `try` statement.
fn later_handlers(clause: Node) -> Vec<Node> {
    let mut handlers = Vec::new();
    let mut sibling = clause.next_named_sibling();
    while let Some(node) = sibling {
        if matches!(node.kind(), "except_clause" | "except_group_clause") {
            handlers.push(node);
        }
        sibling = node.next_named_sibling();
    }
    handlers
}

/// Whether a handler's only statement is `raise`, or `raise error` for
/// `except ... as error`. Raising a different exception, or adding a `from`
/// cause, changes the error.
fn only_reraises(clause: Node, src: &str) -> bool {
    let statements = handler_statements(clause);
    let [statement] = statements.as_slice() else {
        return false;
    };
    if statement.kind() != "raise_statement" {
        return false;
    }
    match code_children(*statement).as_slice() {
        [] => true,
        [value] => except_alias(clause, src) == Some(text(unparen(*value), src)),
        _ => false,
    }
}

/// The `error` in `except ValueError as error:`.
fn except_alias<'a>(clause: Node, src: &'a str) -> Option<&'a str> {
    code_children(clause)
        .into_iter()
        .find(|child| child.kind() == "as_pattern")?
        .child_by_field_name("alias")
        .map(|alias| text(alias, src))
}

/// Whether a statement is `pass` or `...`.
fn is_no_op(statement: Node) -> bool {
    match statement.kind() {
        "pass_statement" => true,
        "expression_statement" => {
            matches!(code_children(statement).as_slice(), [value] if value.kind() == "ellipsis")
        }
        _ => false,
    }
}

fn is_broad_exception(node: Node, src: &str) -> bool {
    let node = unparen(node);
    ["Exception", "BaseException"].iter().any(|name| {
        (node.kind() == "identifier" && text(node, src) == *name)
            || is_attribute_of(node, "builtins", name, src)
    })
}

/// Whether `node` is exactly `object.attribute`, ignoring whitespace.
fn is_attribute_of(node: Node, object: &str, attribute: &str, src: &str) -> bool {
    let field_is = |field: &str, expected: &str| {
        node.child_by_field_name(field)
            .is_some_and(|child| text(child, src) == expected)
    };
    node.kind() == "attribute" && field_is("object", object) && field_is("attribute", attribute)
}

/// Whether a `# NOTE: reason` comment lies between the `except` line and the
/// line of the last statement. Tree-sitter may attach a trailing comment
/// outside the clause, so comments are looked up by row from the root.
fn handler_has_note(clause: Node, statements: &[Node], src: &str) -> bool {
    statements
        .last()
        .is_some_and(|last| has_note_between(clause, *last, src))
}

/// Whether a comment is `# NOTE: reason`, with a reason.
fn is_reasoned_note(comment: &str) -> bool {
    static_regex!(r"(?i)^#+\s*note\s*:\s*\S").is_match(comment)
}

/// Whether a `# NOTE: reason` comment lies on any line from the start of
/// `first` to the end of `last`.
fn has_note_between(first: Node, last: Node, src: &str) -> bool {
    let root = tree_root(first);
    let mut comments = Vec::new();
    for row in first.start_position().row..=last.end_position().row {
        collect_comments_on_row(root, row, src, &mut comments);
    }
    comments.into_iter().any(is_reasoned_note)
}

/// Names bound to `suppress` by `from contextlib import ...`.
fn suppress_names(root: Node, src: &str) -> HashSet<String> {
    let mut names = HashSet::new();
    walk(root, &mut |node| {
        if node.kind() == "import_from_statement"
            && node
                .child_by_field_name("module_name")
                .is_some_and(|module| text(module, src) == "contextlib")
        {
            names.extend(
                imported_aliases(node, src)
                    .into_iter()
                    .filter(|(original, _)| original == "suppress")
                    .map(|(_, alias)| alias),
            );
        }
    });
    names
}

// STY-001 helpers -----------------------------------------------------------

/// An import is justified by a `# NOTE: reason` comment directly above it, or
/// above an earlier import in the same contiguous group. Blank lines and
/// other comments do not split a group; any other statement does.
fn nested_import_has_note(import: Node, src: &str) -> bool {
    let mut current = import;
    loop {
        if preceding_comments(current, src).any(is_reasoned_note) {
            return true;
        }
        let mut previous = current.prev_named_sibling();
        while let Some(node) = previous.filter(|node| is_extra(*node)) {
            previous = node.prev_named_sibling();
        }
        match previous {
            Some(node) if matches!(node.kind(), "import_statement" | "import_from_statement") => {
                current = node;
            }
            _ => return false,
        }
    }
}

/// The comment lines directly above a statement, nearest first. Blank lines
/// are skipped.
fn preceding_comments<'a>(node: Node, src: &'a str) -> impl Iterator<Item = &'a str> {
    src[..node.start_byte()]
        .lines()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take_while(|line| line.starts_with('#'))
}

// STY-003 helpers -----------------------------------------------------------

const LOGGING_METHODS: &[&str] = &[
    "debug",
    "info",
    "warning",
    "warn",
    "error",
    "exception",
    "critical",
    "fatal",
    "log",
];

/// The message argument of a call such as `logger.info(message, ...)`,
/// `logging.log(level, message, ...)`, or `self._log.warning(message)`.
fn logging_message_argument<'t>(call: Node<'t>, src: &str) -> Option<Node<'t>> {
    let function = call.child_by_field_name("function")?;
    if function.kind() != "attribute" {
        return None;
    }
    let method = text(function.child_by_field_name("attribute")?, src);
    if !LOGGING_METHODS.contains(&method) {
        return None;
    }
    let object = unparen(function.child_by_field_name("object")?);
    let is_logger = match object.kind() {
        "call" => object
            .child_by_field_name("function")
            .and_then(|f| last_segment(f, src))
            .is_some_and(|name| name == "getLogger"),
        _ => last_segment(object, src).is_some_and(|name| {
            static_regex!(r"(?i)(?:^|_)(?:log|logger|logging)$").is_match(name)
        }),
    };
    if !is_logger {
        return None;
    }
    let arguments = call.child_by_field_name("arguments")?;
    let positional = code_children(arguments)
        .into_iter()
        .filter(|argument| argument.kind() != "keyword_argument")
        .collect::<Vec<_>>();
    positional
        .get(usize::from(method == "log"))
        .map(|argument| unparen(*argument))
}

/// Whether a `%s` placeholder (including `%(name)s` and `%-10s`) is not
/// wrapped in matching quotes. `%r` already shows quotes and `%%` is a literal.
fn has_unquoted_placeholder(body: &str) -> bool {
    let placeholder =
        static_regex!(r"^%(?:\([^)]*\))?[#0 +\-]*(?:\*|\d+)?(?:\.(?:\*|\d+))?([a-zA-Z])");
    let mut index = 0;
    while let Some(offset) = body[index..].find('%') {
        let start = index + offset;
        if body[start + 1..].starts_with('%') {
            index = start + 2;
            continue;
        }
        let Some(captures) = placeholder.captures(&body[start..]) else {
            index = start + 1;
            continue;
        };
        let end = start + captures[0].len();
        if &captures[1] == "s" {
            let before = body[..start].chars().next_back();
            let after = body[end..].trim_start_matches('\\').chars().next();
            let quoted = matches!(before, Some('"' | '\'')) && before == after;
            if !quoted {
                return true;
            }
        }
        index = end;
    }
    false
}

// STY-004 helpers -----------------------------------------------------------

fn is_global_assignment(statement: Node) -> bool {
    if statement.kind() != "expression_statement" {
        return false;
    }
    let children = code_children(statement);
    matches!(children.as_slice(), [assignment] if assignment.kind() == "assignment"
        && assignment.child_by_field_name("left").is_some_and(|target| target.kind() == "identifier"))
}

fn is_main_guard(node: Node, src: &str) -> bool {
    if node.kind() != "if_statement" {
        return false;
    }
    let Some(condition) = node.child_by_field_name("condition") else {
        return false;
    };
    let condition = text(condition, src)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .replace('\'', "\"");
    matches!(
        condition.as_str(),
        "__name__==\"__main__\"" | "\"__main__\"==__name__"
    )
}

// GUI-001 helpers -----------------------------------------------------------

const WIDGET_SUFFIXES: &[&str] = &["Widget", "Button", "Label", "ComboBox"];

/// Whether `# NOTE: reason` directly above a widget assignment, or on one of
/// its lines, explains why the widget has no tooltip.
fn widget_has_note(assignment: Node, src: &str) -> bool {
    has_note_between(assignment, assignment, src)
        || preceding_comments(assignment, src).any(is_reasoned_note)
}

fn is_widget_class(name: &str, custom: &HashSet<String>) -> bool {
    custom.contains(name)
        || (name.starts_with(|c: char| c.is_ascii_uppercase())
            && WIDGET_SUFFIXES.iter().any(|suffix| name.ends_with(suffix)))
}

/// Classes defined in this module that derive, directly or through another
/// local class, from a `*Widget` base.
fn custom_widget_classes(root: Node, src: &str) -> HashSet<String> {
    let bases = local_class_bases(root, src);
    let mut classes = HashSet::new();
    loop {
        let before = classes.len();
        for (name, parents) in &bases {
            if parents
                .iter()
                .any(|parent| parent.ends_with("Widget") || classes.contains(parent))
            {
                classes.insert(name.clone());
            }
        }
        if classes.len() == before {
            return classes;
        }
    }
}

/// The source texts that may configure a widget constructed by `node`.
fn tooltip_scope<'a>(node: Node, src: &'a str) -> Vec<&'a str> {
    let Some(mut function) = enclosing_function(node) else {
        return vec![src];
    };
    while enclosing_class(function).is_none() {
        match enclosing_function(function) {
            Some(outer) => function = outer,
            None => return vec![text(function, src)],
        }
    }
    let Some(body) = enclosing_class(function).and_then(|c| c.child_by_field_name("body")) else {
        return vec![text(function, src)];
    };
    let methods = class_methods(body, src);
    let Some(name) = function
        .child_by_field_name("name")
        .map(|name| text(name, src))
    else {
        return vec![text(function, src)];
    };
    let mut scope = HashSet::new();
    for root in methods.keys() {
        let reachable = reachable_methods(root, &methods, src);
        if reachable.contains(name) {
            scope.extend(reachable);
        }
    }
    let mut names = scope.into_iter().collect::<Vec<_>>();
    names.sort();
    names
        .iter()
        .filter_map(|name| methods.get(name))
        .map(|method| text(*method, src))
        .collect()
}

/// Methods reachable from `start` through `self.method()` calls. The visited
/// set deliberately makes recursive helper graphs finite.
fn reachable_methods(start: &str, methods: &HashMap<String, Node>, src: &str) -> HashSet<String> {
    let mut reachable = HashSet::new();
    let mut pending = vec![start.to_string()];
    while let Some(name) = pending.pop() {
        if !reachable.insert(name.clone()) {
            continue;
        }
        let Some(method) = methods.get(&name).copied() else {
            continue;
        };
        for called in called_instance_methods(method, src) {
            if methods.contains_key(&called) && !reachable.contains(&called) {
                pending.push(called);
            }
        }
    }
    reachable
}

fn called_instance_methods(method: Node, src: &str) -> HashSet<String> {
    let mut calls = HashSet::new();
    let Some(body) = method.child_by_field_name("body") else {
        return calls;
    };
    walk_scope(body, &mut |node| {
        if node.kind() != "call" {
            return;
        }
        let Some(function) = node.child_by_field_name("function") else {
            return;
        };
        let Some(attribute) = function.child_by_field_name("attribute") else {
            return;
        };
        let Some(object) = function.child_by_field_name("object") else {
            return;
        };
        if text(object, src) == "self" {
            calls.insert(text(attribute, src).to_string());
        }
    });
    calls
}

// GUI-002 helpers -----------------------------------------------------------

/// Whether `__init__` accepts a parent (by name or through `*args`/`**kwargs`)
/// and passes it to `super().__init__(...)` or `Base.__init__(self, ...)`.
fn init_forwards_parent(init: Node, src: &str) -> bool {
    let Some(parameters) = init.child_by_field_name("parameters") else {
        return false;
    };
    let forwarded = code_children(parameters)
        .into_iter()
        .filter_map(|parameter| parameter_name(parameter, src))
        .filter(|(name, splat)| *splat || *name == "parent")
        .map(|(name, _)| name)
        .collect::<HashSet<_>>();
    if forwarded.is_empty() {
        return false;
    }
    let Some(body) = init.child_by_field_name("body") else {
        return false;
    };
    let mut forwards = false;
    walk_scope(body, &mut |node| {
        if forwards || node.kind() != "call" {
            return;
        }
        let Some(function) = node.child_by_field_name("function") else {
            return;
        };
        if last_segment(function, src) != Some("__init__") {
            return;
        }
        let Some(arguments) = node.child_by_field_name("arguments") else {
            return;
        };
        forwards = code_children(arguments).into_iter().any(|argument| {
            let value = match argument.kind() {
                "keyword_argument" => argument.child_by_field_name("value"),
                "list_splat" | "dictionary_splat" => code_children(argument).first().copied(),
                _ => Some(argument),
            };
            value.is_some_and(|value| {
                let value = unparen(value);
                value.kind() == "identifier" && forwarded.contains(text(value, src))
            })
        });
    });
    forwards
}

/// Finds Qt model/proxy subclasses across all input files.  This deliberately
/// uses imported symbol names rather than module paths: it lets a class inherit
/// from a project-local model imported with an alias, while keeping the rule a
/// lightweight static check.
fn qt_model_classes(sources: &[(PathBuf, String)]) -> HashSet<String> {
    let mut classes = Vec::new();
    let mut aliases = Vec::new();
    for (_, src) in sources {
        let mut parser = TsParser::new();
        parser
            .set_language(&tree_sitter_python::LANGUAGE.into())
            .expect("Python grammar");
        let Some(tree) = parser.parse(src, None) else {
            continue;
        };
        walk(tree.root_node(), &mut |node| match node.kind() {
            "class_definition" => {
                if let (Some(name), Some(superclasses)) = (
                    node.child_by_field_name("name"),
                    node.child_by_field_name("superclasses"),
                ) {
                    classes.push((
                        text(name, src).to_string(),
                        class_base_names(superclasses, src),
                    ));
                }
            }
            "import_from_statement" => aliases.extend(imported_aliases(node, src)),
            _ => {}
        });
    }

    let mut known = HashSet::new();
    loop {
        let before = known.len();
        for (name, bases) in &classes {
            if bases
                .iter()
                .any(|base| is_qt_model_base(base) || known.contains(base))
            {
                known.insert(name.clone());
            }
        }
        for (original, alias) in &aliases {
            if known.contains(original) {
                known.insert(alias.clone());
            }
        }
        if known.len() == before {
            return known;
        }
    }
}

fn is_qt_model_base(name: &str) -> bool {
    matches!(
        name,
        "QAbstractItemModel"
            | "QAbstractListModel"
            | "QAbstractTableModel"
            | "QAbstractProxyModel"
            | "QConcatenateTablesProxyModel"
            | "QFileSystemModel"
            | "QIdentityProxyModel"
            | "QSortFilterProxyModel"
            | "QStandardItemModel"
            | "QStringListModel"
            | "QTransposeProxyModel"
    )
}

/// The final name of each positional base class (`pkg.Base[T]` -> `Base`).
fn class_base_names(superclasses: Node, src: &str) -> Vec<String> {
    code_children(superclasses)
        .into_iter()
        .filter_map(|base| {
            let base = if base.kind() == "subscript" {
                base.child_by_field_name("value")?
            } else {
                base
            };
            last_segment(base, src).map(str::to_string)
        })
        .collect()
}

/// `(original, alias)` pairs bound by a `from module import ...` statement.
fn imported_aliases(statement: Node, src: &str) -> Vec<(String, String)> {
    let mut cursor = statement.walk();
    statement
        .children_by_field_name("name", &mut cursor)
        .filter_map(|name| {
            let (original, alias) = if name.kind() == "aliased_import" {
                (
                    name.child_by_field_name("name")?,
                    name.child_by_field_name("alias")?,
                )
            } else {
                (name, name)
            };
            let original = text(original, src);
            let original = original.rsplit('.').next().unwrap_or(original);
            let alias = text(alias, src);
            Some((original.to_string(), alias.to_string()))
        })
        .collect()
}

#[cfg(test)]
mod documentation_tests;
#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod permutation_tests;

#[cfg(test)]
mod tests {
    use super::fixtures::fixture;
    use super::*;

    fn findings(source: &str, path: &str) -> Vec<Finding> {
        analyze(Path::new(path), source, &Config::default(), false)
    }

    fn codes(source: &str, path: &str) -> Vec<String> {
        findings(source, path)
            .into_iter()
            .map(|finding| finding.code)
            .collect()
    }

    #[test]
    fn local_return_annotation_is_found() {
        let src = &fixture("API-003/good/annotated_function");
        let mut parser = TsParser::new();
        parser
            .set_language(&tree_sitter_python::LANGUAGE.into())
            .unwrap();
        assert_eq!(
            local_return_types(parser.parse(src, None).unwrap().root_node(), src).get("value"),
            Some(&"list[str]".to_string())
        );
    }

    #[test]
    fn human_findings_use_real_newlines() {
        let finding = Finding {
            path: "app.py".into(),
            line: 2,
            column: 5,
            code: "API-005".into(),
            name: "assert-in-production".into(),
            severity: Severity::Error,
            message: "assert is used outside test code".into(),
            recommendation: "Instead of assert, raise a meaningful exception that fits the failure, such as ValueError, TypeError or RuntimeError, never AssertionError. Give it a message saying what was wrong."
                .into(),
        };
        let rendered = format_human_finding(&finding);
        assert!(rendered.contains('\n'));
        assert!(!rendered.contains(r"\n"));
        assert_eq!(rendered.lines().count(), 2);
    }

    #[test]
    fn human_output_header_is_opt_in() {
        let finding = Finding {
            path: "app.py".into(),
            line: 1,
            column: 1,
            code: "API-005".into(),
            name: "assert-in-production".into(),
            severity: Severity::Error,
            message: "assert is used outside test code".into(),
            recommendation: "Instead of assert, raise a meaningful exception that fits the failure, such as ValueError, TypeError or RuntimeError, never AssertionError. Give it a message saying what was wrong."
                .into(),
        };
        let without_header = format_human_output(&[finding], false);
        assert!(!without_header.contains("colint diagnostics"));

        let with_header = format_human_output(&[], true);
        assert!(with_header.starts_with("colint diagnostics\n"));
        assert!(with_header.contains("# noqa"));
        assert!(with_header.contains("# colint: ignore[STY-001,API-005]"));
        assert!(with_header.contains("# NOTE: reason"));
        assert!(!with_header.contains(r"\n"));
    }

    #[test]
    fn reports_core_rules_and_honors_line_suppressions() {
        let source = &fixture("several_rules/bad/one_import_is_suppressed");
        let codes = codes(source, "production.py");
        assert!(codes.contains(&"STY-001".to_string()));
        assert!(codes.contains(&"API-003".to_string()));
        assert!(codes.contains(&"API-004".to_string()));
        assert!(codes.contains(&"API-005".to_string()));
        assert_eq!(codes.iter().filter(|code| *code == "STY-001").count(), 1);
    }

    #[test]
    fn pytest_literals_belong_on_the_left() {
        let codes = codes(&fixture("STY-002/bad/list"), "test_value.py");
        assert!(codes.contains(&"STY-002".to_string()));
    }

    #[test]
    fn configuration_can_disable_a_rule_unless_strict() {
        let config = Config {
            warnings_as_errors: false,
            rules: HashMap::from([("API-005".to_string(), false)]),
            ..Config::default()
        };
        let normal = analyze(
            Path::new("production.py"),
            &fixture("API-005/bad/bare_assert"),
            &config,
            false,
        );
        let strict = analyze(
            Path::new("production.py"),
            &fixture("API-005/bad/bare_assert"),
            &config,
            true,
        );
        assert!(normal.is_empty());
        assert!(strict.iter().any(|finding| finding.code == "API-005"));
    }

    #[test]
    fn predicate_guard_is_reported() {
        assert!(
            codes(&fixture("API-001/bad/guard_clause"), "app.py").contains(&"API-001".to_string())
        );
    }

    #[test]
    fn predicate_guard_allows_validators_that_raise() {
        let config = Config {
            api001_skip_private_definitions: false,
            ..Config::default()
        };
        for name in ["validator", "private_validator"] {
            let source = fixture(&format!("API-001/good/{name}"));
            for config in [&Config::default(), &config] {
                assert!(
                    analyze(Path::new("app.py"), &source, config, false)
                        .iter()
                        .all(|finding| finding.code != "API-001"),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn lofting_single_query_is_reported() {
        assert!(
            codes(&fixture("API-002/bad/through_local"), "app.py").contains(&"API-002".to_string())
        );
    }

    #[test]
    fn lofting_suggests_a_method_for_a_view_of_one_object() {
        for name in [
            "comprehension_reads_each_item",
            "returned_tuple_of_each_item",
        ] {
            let source = fixture(&format!("API-002/bad/{name}"));
            let results = findings(&source, "app.py");
            let finding = results
                .iter()
                .find(|finding| finding.code == "API-002")
                .unwrap();
            assert!(finding.recommendation.contains("a method on `Player`"));
            assert!(finding
                .recommendation
                .contains(r#"`player.state()["steps"]`"#));
        }
    }

    #[test]
    fn lofting_suggests_a_shared_module_only_in_test_modules() {
        let source = fixture("API-002/bad/returned_matches");
        for path in [
            "tests/test_search.py",
            "search_test.py",
            "tests/helpers.py",
            "app.py",
            "conftest.py",
        ] {
            let results = findings(&source, path);
            let finding = results
                .iter()
                .find(|finding| finding.code == "API-002")
                .unwrap();
            assert!(finding.message.contains("`index.match(request)`"));
            assert_eq!(
                finding
                    .recommendation
                    .contains("If other tests import `found`"),
                matches!(path, "tests/test_search.py" | "search_test.py"),
                "{path}"
            );
        }
    }

    #[test]
    fn lofting_keeps_the_query_advice_for_matches() {
        let source = fixture("API-002/bad/returned_matches");
        let results = findings(&source, "app.py");
        let finding = results
            .iter()
            .find(|finding| finding.code == "API-002")
            .unwrap();
        assert!(finding.message.contains("`index.match(request)`"));
        assert!(!finding.recommendation.contains("method"));
    }

    #[test]
    fn lofting_messages_name_parameters_and_inferred_targets() {
        let one = findings(&fixture("API-002/bad/through_local"), "app.py");
        assert_eq!(
            one.iter()
                .find(|finding| finding.code == "API-002")
                .unwrap()
                .message,
            "parameter `thing` is only used to get `thing.get_value()` for `use`; let the caller pass that value instead"
        );

        let many = findings(&fixture("API-002/bad/two_parameters"), "app.py");
        assert_eq!(
            many.iter().find(|finding| finding.code == "API-002").unwrap().message,
            "parameters `left` and `right` are only used to get `left.value()` and `right.value()` for `consume`; let the caller pass those values instead"
        );

        let unknown = findings(&fixture("API-002/bad/returned"), "app.py");
        assert_eq!(
            unknown
                .iter()
                .find(|finding| finding.code == "API-002")
                .unwrap()
                .message,
            "parameter `thing` is only used to get `thing.get_value()`; let the caller pass that value instead"
        );
    }

    #[test]
    fn nested_import_requires_note_but_accepts_multiline_note() {
        let bad = codes(&fixture("STY-001/bad/import_statement"), "app.py");
        let good = codes(&fixture("STY-001/good/multiline_note"), "app.py");
        assert!(bad.contains(&"STY-001".to_string()));
        assert!(!good.contains(&"STY-001".to_string()));
    }

    #[test]
    fn nested_import_notes_cover_groups_and_multiline_import_styles() {
        let example = include_str!("../imports_example.py");
        assert!(!codes(example, "imports_example.py").contains(&"STY-001".to_string()));

        let source = &fixture("STY-001/good/note_covers_multiline_imports");
        assert!(!codes(source, "app.py").contains(&"STY-001".to_string()));
    }

    #[test]
    fn docstrings_reject_asterisk_parameter_markup() {
        assert!(codes(&fixture("DOC-001/bad/single_asterisks"), "app.py")
            .contains(&"DOC-001".to_string()));
    }

    fn doc001_messages(source: &str, config: &Config) -> Vec<String> {
        analyze(Path::new("app.py"), source, config, false)
            .into_iter()
            .filter(|finding| finding.code == "DOC-001")
            .map(|finding| format!("{}:{} {}", finding.line, finding.column, finding.message))
            .collect()
    }

    #[test]
    fn docstring_variable_markup_flags_wrapped_parameters_only() {
        let source = &fixture("DOC-001/templates/multiple_references");
        assert_eq!(
            vec![
                "2:12 parameter bar is written as *bar*; use `bar`",
                "5:34 parameter bar is written as \"bar\"; use `bar`",
                "5:44 parameter bar is written as *bar*; use `bar`",
            ],
            doc001_messages(source, &Config::default())
        );
    }

    #[test]
    fn docstring_variable_markup_flags_other_wrappers_and_splat_names() {
        let source = &fixture("DOC-001/templates/splat_names");
        assert_eq!(
            vec![
                "2:12 parameter bar is written as ``bar``; use `bar`",
                "2:21 parameter mode is written as 'mode'; use `mode`",
                "2:29 parameter args is written as *args*; use `args`",
                "2:41 parameter kwargs is written as **kwargs**; use `kwargs`",
            ],
            doc001_messages(source, &Config::default())
        );
    }

    #[test]
    fn docstring_variable_markup_is_configurable() {
        let config = Config {
            docstring_variable_markup: VariableMarkup {
                start: "``".into(),
                end: "``".into(),
            },
            ..Config::default()
        };
        let source = &fixture("DOC-001/bad/mixed_backticks");
        assert_eq!(
            vec!["2:24 parameter baz is written as `baz`; use ``baz``"],
            doc001_messages(source, &config)
        );
    }

    #[test]
    fn docstring_variable_markup_suppressions_cover_the_whole_docstring() {
        let multiline = &fixture("DOC-001/good/suppressed_multiline");
        assert!(doc001_messages(multiline, &Config::default()).is_empty());
        let on_def = &fixture("DOC-001/good/suppressed_on_def");
        assert!(doc001_messages(on_def, &Config::default()).is_empty());
    }

    #[test]
    fn quoted_logging_placeholder_is_allowed() {
        let bad = codes(&fixture("STY-003/bad/single_quotes"), "app.py");
        let good = codes(&fixture("STY-003/good/double_quoted_placeholder"), "app.py");
        assert!(bad.contains(&"STY-003".to_string()));
        assert!(!good.contains(&"STY-003".to_string()));
    }

    #[test]
    fn module_assignment_advice_prefers_importing_constants() {
        let source = fixture("STY-004/bad/assignment_after_function");
        let results = findings(&source, "app.py");
        let advice = &results
            .iter()
            .find(|f| f.code == "STY-004")
            .unwrap()
            .recommendation;
        assert!(advice.contains("existing or new constants-only module"));
        assert!(advice.contains("importing them at the top"));
        assert!(advice.contains("return the value from a function"));
    }

    #[test]
    fn other_module_order_findings_keep_general_advice() {
        let source = "def run(): pass\nclass Check: pass\nrun()\nCheck.name = 'test'\n";
        let results = findings(source, "app.py");
        let mut order = results.iter().filter(|f| f.code == "STY-004");
        assert_eq!(order.clone().count(), 3);
        assert!(order.all(|f| f.recommendation == rule("STY-004").recommendation));
    }

    #[test]
    fn empty_return_requires_none() {
        assert!(codes(&fixture("API-004/bad/union_without_none"), "app.py")
            .contains(&"API-004".to_string()));
    }

    #[test]
    fn asserts_are_allowed_in_test_files_only() {
        assert!(
            codes(&fixture("API-005/bad/bare_assert"), "app.py").contains(&"API-005".to_string())
        );
        assert!(!codes(&fixture("API-005/bad/bare_assert"), "test_app.py")
            .contains(&"API-005".to_string()));
    }

    #[test]
    fn optional_none_comparisons_need_optional_annotation() {
        assert!(
            codes(&fixture("API-006/bad/is_not_none"), "app.py").contains(&"API-006".to_string())
        );
        assert!(
            !codes(&fixture("API-006/good/annotation_without_none"), "app.py")
                .contains(&"API-006".to_string())
        );
    }

    #[test]
    fn indirect_raises_documentation_is_reported() {
        assert!(
            codes(&fixture("DOC-002/bad/raised_by_dependency"), "app.py")
                .contains(&"DOC-002".to_string())
        );
        assert!(!codes(&fixture("DOC-002/good/raises_instance"), "app.py")
            .contains(&"DOC-002".to_string()));
    }

    #[test]
    fn missing_or_empty_widget_tooltips_are_reported() {
        let missing = codes(&fixture("GUI-001/bad/attribute_widget"), "app.py");
        let empty = codes(&fixture("GUI-001/bad/empty_attribute_tooltip"), "app.py");
        assert!(missing.contains(&"GUI-001".to_string()));
        assert!(empty.contains(&"GUI-001".to_string()));
    }

    #[test]
    fn custom_widget_definitions_are_not_instances_but_instances_need_tooltips() {
        let source = fixture("GUI-001/good/custom_widget_with_helpers");
        let fixture_findings = findings(&source, "app.py");
        let fixture_codes = fixture_findings
            .iter()
            .map(|finding| format!("{}:{}: {}", finding.code, finding.line, finding.message))
            .collect::<Vec<_>>();
        assert!(
            !fixture_findings
                .iter()
                .any(|finding| finding.code == "GUI-001"),
            "unexpected findings: {fixture_codes:?}"
        );

        let missing = &fixture("GUI-001/bad/custom_widget_instance");
        assert!(codes(missing, "app.py").contains(&"GUI-001".to_string()));
    }

    #[test]
    fn tooltip_helpers_reachable_from_init_are_accepted() {
        let source = &fixture("GUI-001/good/tooltip_in_helpers");
        assert!(!codes(source, "app.py").contains(&"GUI-001".to_string()));
    }

    #[test]
    fn recursive_tooltip_helper_graphs_are_accepted() {
        let source = &fixture("GUI-001/good/tooltip_in_recursive_helpers");
        assert!(!codes(source, "app.py").contains(&"GUI-001".to_string()));
    }

    #[test]
    fn unreachable_tooltip_helpers_do_not_satisfy_init_widgets() {
        let source = &fixture("GUI-001/bad/tooltip_in_unused_method");
        assert!(codes(source, "app.py").contains(&"GUI-001".to_string()));
    }

    #[test]
    fn qt_model_parent_is_required_for_construction() {
        let bad = codes(&fixture("GUI-002/bad/no_arguments"), "app.py");
        let good = codes(&fixture("GUI-002/good/parent_keyword"), "app.py");
        assert!(bad.contains(&"GUI-002".to_string()));
        assert!(!good.contains(&"GUI-002".to_string()));
    }

    #[test]
    fn qt_model_parent_is_required_for_subclasses_of_imported_project_models() {
        let sources = vec![
            (
                PathBuf::from("models.py"),
                fixture("GUI-002/bad/imported_model/models"),
            ),
            (
                PathBuf::from("views.py"),
                fixture("GUI-002/bad/imported_model/views"),
            ),
        ];
        let known = qt_model_classes(&sources);
        let findings = analyze_with_qt_model_classes(
            Path::new("views.py"),
            &sources[1].1,
            &Config::default(),
            false,
            &known,
        );
        assert!(findings.iter().any(|finding| finding.code == "GUI-002"));
    }

    #[test]
    fn abstract_qt_proxy_models_are_tracked_through_imports() {
        let sources = vec![
            (
                PathBuf::from("shared/models.py"),
                fixture("GUI-002/bad/imported_proxy/shared/models"),
            ),
            (
                PathBuf::from("app/view.py"),
                fixture("GUI-002/bad/imported_proxy/app/view"),
            ),
        ];
        let known = qt_model_classes(&sources);
        let findings = analyze_with_qt_model_classes(
            Path::new("app/view.py"),
            &sources[1].1,
            &Config::default(),
            false,
            &known,
        );
        assert!(findings.iter().any(|finding| finding.code == "GUI-002"));
    }

    #[test]
    fn noqa_and_selected_suppressions_do_not_overreach() {
        assert!(codes(&fixture("suppressions/bad/other_rule"), "app.py")
            .contains(&"STY-001".to_string()));
        assert!(
            !codes(&fixture("suppressions/good/noqa"), "app.py").contains(&"API-005".to_string())
        );
    }

    #[test]
    fn ignore_accepts_rule_names_alongside_codes() {
        assert!(!codes(&fixture("suppressions/good/rule_name"), "app.py")
            .contains(&"STY-001".to_string()));
        assert!(
            !codes(&fixture("suppressions/good/rule_name_and_code"), "app.py")
                .contains(&"STY-001".to_string())
        );
    }

    #[test]
    fn nested_function_raises_do_not_justify_outer_raises_docstring() {
        let source = &fixture("DOC-002/bad/raised_by_nested_function");
        assert!(codes(source, "app.py").contains(&"DOC-002".to_string()));
    }

    #[test]
    fn strict_reenables_disabled_warning_rules() {
        let config = Config {
            warnings_as_errors: false,
            rules: HashMap::from([("API-001".to_string(), false)]),
            ..Config::default()
        };
        let source = &fixture("API-001/bad/guard_clause");
        assert!(!analyze(Path::new("app.py"), source, &config, false)
            .iter()
            .any(|finding| finding.code == "API-001"));
        assert!(analyze(Path::new("app.py"), source, &config, true)
            .iter()
            .any(|finding| finding.code == "API-001"));
    }

    #[test]
    fn exit_status_distinguishes_warnings_escalation_and_errors() {
        let warning = findings(&fixture("API-001/bad/guard_clause"), "app.py");
        let error = findings(&fixture("API-005/bad/bare_assert"), "app.py");
        assert_eq!(exit_status(&[], false), 0);
        assert_eq!(exit_status(&warning, false), 0);
        assert_eq!(exit_status(&warning, true), 1);
        assert_eq!(exit_status(&error, false), 2);
    }

    #[test]
    fn multiline_calls_and_import_groups_preserve_diagnostics() {
        let source = &fixture("several_rules/bad/imports_and_multiline_call");
        let codes = codes(source, "app.py");
        assert_eq!(codes.iter().filter(|code| *code == "STY-001").count(), 2);
        assert!(codes.contains(&"STY-003".to_string()));
    }
}
