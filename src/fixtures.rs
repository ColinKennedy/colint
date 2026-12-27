//! Python sources for the tests, kept as files in `tests/fixtures`.
//!
//! `<rule>/clean`, `<rule>/one_finding`, and `<rule>/two_findings` hold sources
//! that must report the rule that many times. `src/permutation_tests.rs` checks
//! every file in them, so adding a file there is enough to add a test.

use super::*;

pub(crate) struct Fixture {
    /// The path below `tests/fixtures`, without `.py`.
    pub(crate) name: String,
    pub(crate) source: String,
}

impl Fixture {
    /// Fills in a template, which marks the place with an uppercase name. Every line
    /// of `value` is indented like the line that it is put on.
    pub(crate) fn with(&self, placeholder: &str, value: &str) -> Self {
        let line = self
            .source
            .lines()
            .find(|line| line.contains(placeholder))
            .unwrap_or_else(|| panic!("{} needs {placeholder}", self.name));
        let indentation = &line[..line.len() - line.trim_start().len()];
        let value = value.replace('\n', &format!("\n{indentation}"));
        Self {
            name: format!("{}, {placeholder}: {value}", self.name),
            source: self.source.replace(placeholder, &value),
        }
    }
}

/// Reads a file of this repository, with `\n` line endings on every system.
pub(crate) fn read(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
        .replace("\r\n", "\n")
}

/// Reads `tests/fixtures/<name>.py`.
pub(crate) fn fixture(name: &str) -> String {
    read(&format!("tests/fixtures/{name}.py"))
}

/// Reads every Python file directly inside of `tests/fixtures/<folder>`.
pub(crate) fn fixtures_in(folder: &str) -> Vec<Fixture> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(folder);
    let mut names = fs::read_dir(&directory)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", directory.display()))
        .map(|entry| entry.expect("readable entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "py"))
        .map(|path| {
            let stem = path.file_stem().expect("file name").to_string_lossy();
            format!("{folder}/{stem}")
        })
        .collect::<Vec<_>>();
    assert!(!names.is_empty(), "{} has no fixtures", directory.display());
    names.sort();
    names
        .into_iter()
        .map(|name| Fixture {
            source: fixture(&name),
            name,
        })
        .collect()
}

/// The source of each top-level statement of a fixture.
pub(crate) fn statements_of(name: &str) -> Vec<String> {
    map_statements(name, |statement, source| text(statement, source).into())
}

/// The two sides of each top-level `(first, second)` of a fixture.
pub(crate) fn pairs_of(name: &str) -> Vec<(String, String)> {
    map_statements(name, |statement, source| {
        let sides = code_children(statement)
            .first()
            .filter(|value| value.kind() == "tuple")
            .map(|pair| code_children(*pair));
        match sides.as_deref() {
            Some([first, second]) => (text(*first, source).into(), text(*second, source).into()),
            _ => panic!("{name} needs pairs, not {}", text(statement, source)),
        }
    })
}

fn map_statements<T>(name: &str, convert: impl Fn(Node, &str) -> T) -> Vec<T> {
    let source = fixture(name);
    let mut parser = TsParser::new();
    parser
        .set_language(&tree_sitter_python::LANGUAGE.into())
        .unwrap();
    let tree = parser.parse(&source, None).unwrap();
    assert!(!tree.root_node().has_error(), "{name} is not valid Python");
    code_children(tree.root_node())
        .into_iter()
        .map(|statement| convert(statement, &source))
        .collect()
}
