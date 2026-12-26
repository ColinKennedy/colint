//! Checks that every rule has a documentation page and that its snippets are
//! true: colint must report the rule for each "Before" snippet and nothing at
//! all for each "After" snippet.

use super::*;

const PAGE_URL: &str = "https://github.com/ColinKennedy/colint/blob/master/docs/rules";

fn read(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
        .replace("\r\n", "\n")
}

fn page(rule: &Rule) -> String {
    read(&format!("docs/rules/{}.md", rule.code))
}

fn severity(rule: &Rule) -> &'static str {
    match rule.severity {
        Severity::Warning => "warning",
        Severity::Error => "error",
    }
}

/// The text between two markers that must both appear, in order.
fn between<'a>(page: &'a str, start: &str, end: &str) -> &'a str {
    page.split_once(start)
        .and_then(|(_, rest)| rest.split_once(end))
        .map(|(section, _)| section)
        .unwrap_or_else(|| panic!("expected {start:?} followed by {end:?} in:\n{page}"))
}

fn python_snippets(section: &str) -> Vec<&str> {
    section
        .split("```python\n")
        .skip(1)
        .map(|rest| rest.split_once("```").expect("closed code block").0)
        .collect()
}

fn reported_codes(rule: &Rule, snippet: &str) -> HashSet<String> {
    // STY-002 is the only rule that needs test code to report anything.
    let path = if rule.code == "STY-002" {
        "test_app.py"
    } else {
        "app.py"
    };
    analyze(Path::new(path), snippet, &Config::default(), true)
        .into_iter()
        .map(|finding| finding.code)
        .collect()
}

#[test]
fn every_rule_has_a_complete_page() {
    for rule in RULES {
        let page = page(rule);
        let heading = format!(
            "# {}: {}\n\n**Before**\n\n```python\n",
            rule.code, rule.name
        );
        assert!(
            page.starts_with(&heading),
            "{} must start with its heading and snippet",
            rule.code
        );
        let footer = format!(
            "Severity: {}. Suppress with `# colint: ignore[{}]`.",
            severity(rule),
            rule.code
        );
        assert!(page.contains(&footer), "{} needs {footer:?}", rule.code);
    }
}

#[test]
fn every_page_belongs_to_a_rule() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/rules");
    for entry in fs::read_dir(directory).expect("docs/rules exists") {
        let path = entry.expect("readable entry").path();
        let code = path.file_stem().expect("file name").to_string_lossy();
        assert!(
            RULES.iter().any(|rule| rule.code == code),
            "{} does not match a rule",
            path.display()
        );
    }
}

#[test]
fn readme_links_every_rule_to_its_page() {
    let readme = read("README.md");
    for rule in RULES {
        let row = format!(
            "| [{code}]({PAGE_URL}/{code}.md) | {} | {} |",
            rule.name,
            severity(rule),
            code = rule.code
        );
        assert!(readme.contains(&row), "README.md needs a row {row:?}");
    }
}

#[test]
fn before_snippets_report_only_their_own_rule() {
    for rule in RULES {
        let page = page(rule);
        let snippets = python_snippets(between(&page, "**Before**", "**After**"));
        assert!(!snippets.is_empty(), "{} needs a snippet", rule.code);
        for snippet in snippets {
            assert_eq!(
                HashSet::from([rule.code.to_string()]),
                reported_codes(rule, snippet),
                "{} before:\n{snippet}",
                rule.code
            );
        }
    }
}

#[test]
fn after_snippets_are_clean() {
    for rule in RULES {
        let page = page(rule);
        let snippets = python_snippets(between(&page, "**After**", "## Justification"));
        assert!(!snippets.is_empty(), "{} needs a snippet", rule.code);
        for snippet in snippets {
            assert_eq!(
                HashSet::new(),
                reported_codes(rule, snippet),
                "{} after:\n{snippet}",
                rule.code
            );
        }
    }
}
