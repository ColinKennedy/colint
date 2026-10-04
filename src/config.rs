//! Finds, inherits, and resolves colint's configuration.
//!
//! Settings live in `.colint.toml`, or in `[tool.colint]` of `pyproject.toml`.
//! Each analyzed file uses the closest configuration above it. A configuration
//! only builds on another one when it names it with `extend`.

use super::RULES;
use globset::{GlobBuilder, GlobMatcher};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Component, Path, PathBuf},
    rc::Rc,
};

const DEDICATED_FILE: &str = ".colint.toml";
const PYPROJECT_FILE: &str = "pyproject.toml";

/// Delimiters for parameter references in DOC-001 recommendations.
#[derive(Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct VariableMarkup {
    #[serde(default = "default_variable_markup_delimiter")]
    pub(crate) start: String,
    #[serde(default = "default_variable_markup_delimiter")]
    pub(crate) end: String,
}

fn default_variable_markup_delimiter() -> String {
    "`".into()
}

impl Default for VariableMarkup {
    fn default() -> Self {
        Self {
            start: default_variable_markup_delimiter(),
            end: default_variable_markup_delimiter(),
        }
    }
}

/// Settings after inheritance has been applied.
pub(crate) struct Config {
    pub(crate) warnings_as_errors: bool,
    /// Rule codes mapped to whether they are enabled. Missing rules are enabled.
    pub(crate) rules: HashMap<String, bool>,
    /// The markup used when referring to parameters in docstrings.
    pub(crate) docstring_variable_markup: VariableMarkup,
    /// Whether API-001 skips underscore-prefixed functions, methods, and classes.
    pub(crate) api001_skip_private_definitions: bool,
    /// Whether API-002 skips underscore-prefixed functions, methods, and classes.
    pub(crate) api002_skip_private_definitions: bool,
    /// Extra package roots used when resolving imported base classes.
    pub(crate) import_paths: Vec<PathBuf>,
    pub(crate) per_file_ignores: Vec<FileIgnore>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            warnings_as_errors: false,
            rules: HashMap::new(),
            docstring_variable_markup: VariableMarkup::default(),
            api001_skip_private_definitions: true,
            api002_skip_private_definitions: true,
            import_paths: Vec::new(),
            per_file_ignores: Vec::new(),
        }
    }
}

impl Config {
    /// The rules that `per-file-ignores` turns off for one file.
    pub(crate) fn ignored_rules(&self, path: &Path) -> HashSet<&'static str> {
        if self.per_file_ignores.is_empty() {
            return HashSet::new();
        }
        let path = normalize(path);
        self.per_file_ignores
            .iter()
            .filter(|ignore| ignore.applies_to(&path))
            .flat_map(|ignore| ignore.codes.iter().copied())
            .collect()
    }
}

/// One `per-file-ignores` entry.
pub(crate) struct FileIgnore {
    /// The folder of the configuration file that declared the pattern.
    base: PathBuf,
    pattern: GlobMatcher,
    match_basename: bool,
    negated: bool,
    codes: Vec<&'static str>,
}

impl FileIgnore {
    /// Keep filename matching for names like `settings.py`. Star patterns
    /// match the relative path so `*.py` cannot bypass directory boundaries.
    fn applies_to(&self, path: &Path) -> bool {
        let matches_name = self.match_basename
            && path
                .file_name()
                .is_some_and(|name| self.pattern.is_match(name));
        let matches_path = path
            .strip_prefix(&self.base)
            .is_ok_and(|relative| self.pattern.is_match(relative));
        (matches_name || matches_path) != self.negated
    }
}

/// The settings written in one file, before inheritance. Names follow ruff's
/// `kebab-case` and also accept `snake_case`.
///
/// Both `.colint.toml` and `[tool.colint]` are read into this one type, so they
/// always support the same settings. The parity tests below enforce that.
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
struct FileConfig {
    extend: Option<PathBuf>,
    strict: Option<bool>,
    #[serde(alias = "warnings_as_errors")]
    warnings_as_errors: Option<bool>,
    #[serde(alias = "docstring_convention")]
    docstring_convention: Option<String>, // Accepted for older configurations.
    #[serde(alias = "docstring_variable_markup")]
    docstring_variable_markup: Option<VariableMarkup>,
    #[serde(alias = "api001_skip_private_definitions")]
    api001_skip_private_definitions: Option<bool>,
    #[serde(alias = "api002_skip_private_definitions")]
    api002_skip_private_definitions: Option<bool>,
    #[serde(alias = "import_paths")]
    import_paths: Option<Vec<PathBuf>>,
    /// The older way to choose rules: `true` acts like `extend-select` and
    /// `false` like `ignore`.
    rules: BTreeMap<String, bool>,
    lint: LintConfig,
}

#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
struct LintConfig {
    select: Option<Vec<String>>,
    #[serde(alias = "extend_select")]
    extend_select: Vec<String>,
    ignore: Vec<String>,
    #[serde(alias = "per_file_ignores")]
    per_file_ignores: Option<BTreeMap<String, Vec<String>>>,
    #[serde(alias = "extend_per_file_ignores")]
    extend_per_file_ignores: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
struct Pyproject {
    tool: Option<PyprojectTools>,
}

#[derive(Deserialize)]
struct PyprojectTools {
    colint: Option<FileConfig>,
}

/// Gives each analyzed file its configuration, reading each one only once.
pub(crate) struct ConfigResolver {
    /// The `--config` file, which applies to every analyzed file.
    explicit: Option<Rc<Config>>,
    /// Used for files that have no configuration above them.
    fallback: Rc<Config>,
    folders: HashMap<PathBuf, Option<Rc<Config>>>,
}

impl ConfigResolver {
    pub(crate) fn new(explicit: Option<&Path>) -> Result<Self, String> {
        let mut resolver = Self {
            explicit: explicit.map(load).transpose()?.map(Rc::new),
            fallback: Rc::default(),
            folders: HashMap::new(),
        };
        if resolver.explicit.is_none() {
            if let Some(config) = resolver.closest(&normalize(Path::new(".")))? {
                resolver.fallback = config;
            }
        }
        Ok(resolver)
    }

    pub(crate) fn for_file(&mut self, path: &Path) -> Result<Rc<Config>, String> {
        if let Some(config) = &self.explicit {
            return Ok(config.clone());
        }
        let path = normalize(path);
        let config = match path.parent() {
            Some(folder) => self.closest(folder)?,
            None => None,
        };
        Ok(config.unwrap_or_else(|| self.fallback.clone()))
    }

    fn closest(&mut self, folder: &Path) -> Result<Option<Rc<Config>>, String> {
        if let Some(config) = self.folders.get(folder) {
            return Ok(config.clone());
        }
        let config = match (config_in(folder)?, folder.parent()) {
            (Some(config), _) => Some(Rc::new(config)),
            (None, Some(parent)) => self.closest(parent)?,
            (None, None) => None,
        };
        self.folders.insert(folder.to_path_buf(), config.clone());
        Ok(config)
    }
}

/// The configuration directly inside a folder. A `pyproject.toml` without a
/// `[tool.colint]` section does not count.
fn config_in(folder: &Path) -> Result<Option<Config>, String> {
    for name in [DEDICATED_FILE, PYPROJECT_FILE] {
        let path = folder.join(name);
        if path.is_file() {
            if let Some(file) = read(&path)? {
                return inherit(path, file).map(Some);
            }
        }
    }
    Ok(None)
}

fn load(path: &Path) -> Result<Config, String> {
    let path = normalize(path);
    let file = read_required(&path)?;
    inherit(path, file)
}

fn read_required(path: &Path) -> Result<FileConfig, String> {
    read(path)?.ok_or_else(|| format!("{} has no [tool.colint] section", path.display()))
}

/// Reads one file, or `None` for a `pyproject.toml` without `[tool.colint]`.
fn read(path: &Path) -> Result<Option<FileConfig>, String> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("cannot read configuration {}: {error}", path.display()))?;
    let parsed = if path.file_name().is_some_and(|name| name == PYPROJECT_FILE) {
        toml::from_str::<Pyproject>(&source).map(|file| file.tool.and_then(|tool| tool.colint))
    } else {
        toml::from_str(&source).map(Some)
    };
    parsed.map_err(|error| format!("invalid configuration {}:\n{error}", path.display()))
}

/// Follows `extend` upward, then applies the files from the most distant one
/// down to `file`, so that each builds on the one it extends.
fn inherit(path: PathBuf, file: FileConfig) -> Result<Config, String> {
    let mut seen = HashSet::from([path.clone()]);
    let mut layers = vec![(path, file)];
    while let Some((path, extend)) = layers
        .last()
        .and_then(|(path, file)| file.extend.as_ref().map(|extend| (path, extend)))
    {
        let parent = normalize(&folder_of(path).join(extend));
        if !seen.insert(parent.clone()) {
            return Err(format!(
                "{}: `extend` leads back to {}",
                path.display(),
                parent.display()
            ));
        }
        let file = read_required(&parent)
            .map_err(|error| format!("{}: cannot extend: {error}", path.display()))?;
        layers.push((parent, file));
    }

    // Resolve strictness before applying selectors so a child can turn it
    // off and recover the parent's original selection.
    let strict = layers
        .iter()
        .find_map(|(_, file)| file.strict)
        .unwrap_or(false);
    let mut config = Config::default();
    let mut enabled = RULES.iter().map(|rule| rule.code).collect();
    for (path, file) in layers.iter().rev() {
        apply(&mut config, &mut enabled, folder_of(path), file, strict)
            .map_err(|error| format!("invalid configuration {}: {error}", path.display()))?;
    }
    config.warnings_as_errors |= strict;
    config.rules = RULES
        .iter()
        .map(|rule| (rule.code.to_string(), enabled.contains(rule.code)))
        .collect();
    Ok(config)
}

fn apply(
    config: &mut Config,
    enabled: &mut HashSet<&'static str>,
    folder: &Path,
    file: &FileConfig,
    strict: bool,
) -> Result<(), String> {
    if let Some(value) = file.warnings_as_errors {
        config.warnings_as_errors = value;
    }
    if let Some(value) = &file.docstring_variable_markup {
        config.docstring_variable_markup.clone_from(value);
    }
    if let Some(value) = file.api001_skip_private_definitions {
        config.api001_skip_private_definitions = value;
    }
    if let Some(value) = file.api002_skip_private_definitions {
        config.api002_skip_private_definitions = value;
    }
    if let Some(paths) = &file.import_paths {
        config.import_paths = paths
            .iter()
            .map(|path| normalize(&folder.join(path)))
            .collect();
    }
    select_rules(enabled, file, strict)?;
    if let Some(patterns) = &file.lint.per_file_ignores {
        config.per_file_ignores = file_ignores(folder, patterns)?;
    }
    config
        .per_file_ignores
        .extend(file_ignores(folder, &file.lint.extend_per_file_ignores)?);
    Ok(())
}

/// Applies one file's rule choices. `select` starts over and everything else
/// adjusts what was inherited. A rule beats its group and a group beats `ALL`;
/// when both are equally specific, `ignore` wins.
fn select_rules(
    enabled: &mut HashSet<&'static str>,
    file: &FileConfig,
    strict: bool,
) -> Result<(), String> {
    let legacy = |wanted: bool| {
        file.rules
            .iter()
            .filter(move |(_, value)| **value == wanted)
            .map(|(name, _)| name)
    };
    let lint = &file.lint;
    let added = lint
        .select
        .iter()
        .flatten()
        .chain(&lint.extend_select)
        .chain(legacy(true))
        .map(|selector| parse_selector(selector))
        .collect::<Result<Vec<_>, _>>()?;
    let removed = lint
        .ignore
        .iter()
        .chain(legacy(false))
        .map(|selector| parse_selector(selector))
        .collect::<Result<Vec<_>, _>>()?;

    if lint.select.is_some() {
        // Strict mode starts each new selection with ALL, while explicit
        // ignores and more specific exceptions still apply.
        if strict {
            enabled.extend(RULES.iter().map(|rule| rule.code));
        } else {
            enabled.clear();
        }
    }
    for specificity in [Specificity::All, Specificity::Group, Specificity::Rule] {
        for (_, codes) in added.iter().filter(|(found, _)| *found == specificity) {
            enabled.extend(codes);
        }
        for (_, codes) in removed.iter().filter(|(found, _)| *found == specificity) {
            enabled.retain(|code| !codes.contains(code));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Specificity {
    All,
    Group,
    Rule,
}

/// Understands `ALL`, a group such as `GUI`, a code such as `GUI-001`, and a
/// rule name such as `widget-tooltip`.
fn parse_selector(selector: &str) -> Result<(Specificity, Vec<&'static str>), String> {
    let codes = RULES.iter().map(|rule| rule.code);
    if selector.eq_ignore_ascii_case("ALL") {
        return Ok((Specificity::All, codes.collect()));
    }
    let group = codes
        .filter(|code| {
            code.split_once('-')
                .is_some_and(|(group, _)| group.eq_ignore_ascii_case(selector))
        })
        .collect::<Vec<_>>();
    if !group.is_empty() {
        return Ok((Specificity::Group, group));
    }
    RULES
        .iter()
        .find(|rule| {
            rule.code.eq_ignore_ascii_case(selector) || rule.name.eq_ignore_ascii_case(selector)
        })
        .map(|rule| (Specificity::Rule, vec![rule.code]))
        .ok_or_else(|| format!("unknown rule `{selector}`"))
}

fn file_ignores(
    folder: &Path,
    patterns: &BTreeMap<String, Vec<String>>,
) -> Result<Vec<FileIgnore>, String> {
    patterns
        .iter()
        .map(|(pattern, selectors)| {
            let (glob, negated) = match pattern.strip_prefix('!') {
                Some(glob) => (glob, true),
                None => (pattern.as_str(), false),
            };
            let match_basename = !glob.contains(['*', '/', '\\']);
            let glob = GlobBuilder::new(glob)
                .literal_separator(true)
                .build()
                .map_err(|error| error.to_string())?;
            let mut codes = Vec::new();
            for selector in selectors {
                codes.extend(parse_selector(selector)?.1);
            }
            Ok(FileIgnore {
                base: folder.to_path_buf(),
                pattern: glob.compile_matcher(),
                match_basename,
                negated,
                codes,
            })
        })
        .collect()
}

fn folder_of(path: &Path) -> &Path {
    path.parent().unwrap_or(path)
}

/// An absolute path without `.` or `..`. This avoids `fs::canonicalize`, whose
/// Windows results cannot be joined with paths such as `../shared`.
fn normalize(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::ParentDir => {
                normalized.pop();
            }
            Component::CurDir => {}
            other => normalized.push(other),
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A temporary folder of files, deleted when the test ends.
    struct Project(PathBuf);

    impl Project {
        fn new(files: &[(&str, &str)]) -> Self {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "colint-config-{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Ordering::Relaxed)
            ));
            for (path, source) in files {
                let path = root.join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, source).unwrap();
            }
            Self(normalize(&root))
        }

        fn config(&self, file: &str) -> Result<Rc<Config>, String> {
            ConfigResolver::new(None)?.for_file(&self.0.join(file))
        }

        fn error(&self, file: &str) -> String {
            self.config(file).err().expect("configuration must fail")
        }

        fn disabled(&self, file: &str) -> Vec<String> {
            let config = self.config(file).unwrap();
            let mut codes = config
                .rules
                .iter()
                .filter(|(_, enabled)| !**enabled)
                .map(|(code, _)| code.clone())
                .collect::<Vec<_>>();
            codes.sort();
            codes
        }

        fn ignored(&self, file: &str) -> Vec<&'static str> {
            let config = self.config(file).unwrap();
            let mut codes = config
                .ignored_rules(&self.0.join(file))
                .into_iter()
                .collect::<Vec<_>>();
            codes.sort_unstable();
            codes
        }
    }

    impl Drop for Project {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const MONOREPO_ROOT: &str = r#"
        [tool.colint]
        warnings-as-errors = true
        import-paths = ["shared"]

        [tool.colint.lint]
        ignore = ["GUI", "STY-004"]

        [tool.colint.lint.per-file-ignores]
        "tests/**" = ["API-002"]
        "**/generated/**" = ["DOC"]
    "#;

    #[test]
    fn pyproject_settings_are_read() {
        let project = Project::new(&[("pyproject.toml", MONOREPO_ROOT)]);
        let config = project.config("app.py").unwrap();
        assert!(config.warnings_as_errors);
        assert_eq!(vec![project.0.join("shared")], config.import_paths);
        assert_eq!(
            vec!["GUI-001", "GUI-002", "STY-004"],
            project.disabled("app.py")
        );
    }

    #[test]
    fn older_colint_toml_settings_keep_working() {
        let project = Project::new(&[(
            ".colint.toml",
            r#"
                warnings_as_errors = true
                docstring_convention = "google"
                api002_skip_private_definitions = false
                import_paths = ["../shared"]

                [rules]
                STY-001 = true
                GUI-001 = false
            "#,
        )]);
        let config = project.config("app.py").unwrap();
        assert!(config.warnings_as_errors);
        assert_eq!(VariableMarkup::default(), config.docstring_variable_markup);
        assert!(!config.api002_skip_private_definitions);
        assert_eq!(
            vec![normalize(&project.0.join("../shared"))],
            config.import_paths
        );
        assert_eq!(vec!["GUI-001"], project.disabled("app.py"));
    }

    #[test]
    fn docstring_markup_survives_inheritance_and_respects_file_ignores() {
        let project = Project::new(&[
            (
                ".colint.toml",
                "[docstring_variable_markup]\nstart = '“'\nend = '”'\n",
            ),
            (
                "pkg/pyproject.toml",
                r#"
                [tool.colint]
                extend = "../.colint.toml"
                [tool.colint.lint.per-file-ignores]
                "ignored.py" = ["DOC-001"]
            "#,
            ),
        ]);
        let config = project.config("pkg/app.py").unwrap();
        let source = crate::fixtures::fixture("DOC-001/bad/single_asterisks");
        let findings =
            |name: &str| crate::analyze(&project.0.join("pkg").join(name), &source, &config, false);
        assert!(findings("app.py")
            .iter()
            .any(|f| f.message.ends_with("use “task”")));
        assert!(findings("ignored.py").iter().all(|f| f.code != "DOC-001"));
    }

    #[test]
    fn the_closest_configuration_wins_without_merging() {
        let project = Project::new(&[
            ("pyproject.toml", MONOREPO_ROOT),
            (
                "inner/pyproject.toml",
                "[tool.colint.lint]\nignore = [\"API-001\"]\n",
            ),
            ("other/pyproject.toml", "[project]\nname = \"other\"\n"),
        ]);
        assert_eq!(vec!["API-001"], project.disabled("inner/src/app.py"));
        assert!(
            !project
                .config("inner/src/app.py")
                .unwrap()
                .warnings_as_errors
        );
        assert_eq!(
            vec!["GUI-001", "GUI-002", "STY-004"],
            project.disabled("other/app.py")
        );
    }

    #[test]
    fn colint_toml_beats_pyproject_in_the_same_folder() {
        let project = Project::new(&[
            ("pyproject.toml", MONOREPO_ROOT),
            (".colint.toml", "[lint]\nignore = [\"API-001\"]\n"),
        ]);
        assert_eq!(vec!["API-001"], project.disabled("app.py"));
    }

    #[test]
    fn extend_adds_and_removes_rules() {
        let project = Project::new(&[
            ("pyproject.toml", MONOREPO_ROOT),
            (
                "inner/pyproject.toml",
                r#"
                    [tool.colint]
                    extend = "../pyproject.toml"

                    [tool.colint.lint]
                    extend-select = ["GUI-001"]
                    ignore = ["API-001"]
                "#,
            ),
        ]);
        let config = project.config("inner/app.py").unwrap();
        assert!(config.warnings_as_errors);
        assert_eq!(vec![project.0.join("shared")], config.import_paths);
        assert_eq!(
            vec!["API-001", "GUI-002", "STY-004"],
            project.disabled("inner/app.py")
        );
    }

    #[test]
    fn strict_inherits_exceptions_and_can_be_disabled() {
        let project = Project::new(&[
            (
                "pyproject.toml",
                r#"
                [tool.colint]
                strict = true
                [tool.colint.lint]
                select = ["API"]
                ignore = ["API-001", "GUI"]
            "#,
            ),
            (
                "inner/.colint.toml",
                r#"
                extend = "../pyproject.toml"
                [lint]
                extend-select = ["GUI-001"]
                ignore = ["STY-004"]
            "#,
            ),
            (
                "other/.colint.toml",
                "extend = \"../pyproject.toml\"\nstrict = false",
            ),
        ]);
        assert!(project.config("inner/app.py").unwrap().warnings_as_errors);
        assert_eq!(
            project.disabled("inner/app.py"),
            ["API-001", "GUI-002", "STY-004"]
        );
        let other = project.config("other/app.py").unwrap();
        assert!(!other.warnings_as_errors);
        assert!(!other.rules["STY-004"]);
        assert!(other.rules["API-002"]);
    }

    #[test]
    fn strict_escalates_warnings_except_for_disabled_rules() {
        use crate::{fixtures::fixture, run, Cli};
        use clap::Parser;

        let source = &fixture("API-001/bad/guard_clause");
        let project = Project::new(&[
            (
                ".colint.toml",
                "strict = true\n[lint.per-file-ignores]\n'local.py' = ['API-001']",
            ),
            ("app.py", source),
            ("local.py", source),
            (
                "inner/.colint.toml",
                "strict = true\n[lint]\nignore = ['API-001']",
            ),
            ("inner/app.py", source),
        ]);
        let check = |file: &str, strict: bool| {
            let mut cli = Cli::parse_from(["colint"]);
            cli.paths = vec![project.0.join(file)];
            cli.strict = strict;
            run(&cli).unwrap()
        };
        assert_eq!(check("app.py", false), 1);
        assert_eq!(check("local.py", false), 0);
        assert_eq!(check("inner/app.py", false), 0);
        assert_eq!(check("inner/app.py", true), 1);
    }

    #[test]
    fn extend_replaces_single_settings() {
        let project = Project::new(&[
            ("pyproject.toml", MONOREPO_ROOT),
            (
                "inner/pyproject.toml",
                r#"
                    [tool.colint]
                    extend = "../pyproject.toml"
                    warnings-as-errors = false
                    import-paths = ["vendor"]
                "#,
            ),
        ]);
        let config = project.config("inner/app.py").unwrap();
        assert!(!config.warnings_as_errors);
        assert_eq!(vec![project.0.join("inner/vendor")], config.import_paths);
    }

    #[test]
    fn select_in_a_child_starts_over() {
        let project = Project::new(&[
            ("pyproject.toml", MONOREPO_ROOT),
            (
                "inner/.colint.toml",
                "extend = \"../pyproject.toml\"\n[lint]\nselect = [\"GUI\", \"DOC-001\"]\n",
            ),
        ]);
        let config = project.config("inner/app.py").unwrap();
        let mut enabled = config
            .rules
            .iter()
            .filter(|(_, enabled)| **enabled)
            .map(|(code, _)| code.as_str())
            .collect::<Vec<_>>();
        enabled.sort_unstable();
        assert_eq!(vec!["DOC-001", "GUI-001", "GUI-002"], enabled);
    }

    #[test]
    fn extend_can_span_several_files() {
        let project = Project::new(&[
            ("base.toml", "[lint]\nignore = [\"API-001\"]\n"),
            (
                "team/.colint.toml",
                "extend = \"../base.toml\"\n[lint]\nignore = [\"API-002\"]\n",
            ),
            (
                "team/app/.colint.toml",
                "extend = \"../.colint.toml\"\n[lint]\nignore = [\"API-003\"]\n",
            ),
        ]);
        assert_eq!(
            vec!["API-001", "API-002", "API-003"],
            project.disabled("team/app/app.py")
        );
    }

    #[test]
    fn specific_selectors_beat_broad_ones() {
        for (lint, enabled, disabled) in [
            (
                "select = [\"GUI-001\"]\nignore = [\"GUI\"]",
                "GUI-001",
                "GUI-002",
            ),
            (
                "select = [\"ALL\"]\nignore = [\"gui-001\"]",
                "GUI-002",
                "GUI-001",
            ),
            (
                "select = [\"GUI\"]\nignore = [\"ALL\"]",
                "GUI-001",
                "API-001",
            ),
            (
                "select = [\"ALL\"]\nignore = [\"widget-tooltip\"]",
                "GUI-002",
                "GUI-001",
            ),
        ] {
            let project = Project::new(&[(".colint.toml", &format!("[lint]\n{lint}\n"))]);
            let config = project.config("app.py").unwrap();
            assert!(config.rules[enabled], "{lint}");
            assert!(!config.rules[disabled], "{lint}");
        }
    }

    #[test]
    fn single_stars_are_shallow_and_double_stars_include_zero_or_more_folders() {
        let project = Project::new(&[(
            "pyproject.toml",
            r#"
            [tool.colint.lint.per_file_ignores]
            "*.py" = ["API-001"]
            "foo/*.py" = ["API-002"]
            "foo/**/*.py" = ["API-005"]
        "#,
        )]);
        assert_eq!(project.ignored("app.py"), ["API-001"]);
        assert_eq!(project.ignored("foo/app.py"), ["API-002", "API-005"]);
        assert_eq!(project.ignored("foo/deep/app.py"), ["API-005"]);
        assert_eq!(project.ignored("foo/a/b/app.py"), ["API-005"]);
        assert!(project.ignored("other/foo/app.py").is_empty());
        assert!(project.ignored("foo/deep/app.txt").is_empty());
    }

    #[test]
    fn per_file_ignores_are_relative_to_their_own_file() {
        let project = Project::new(&[
            ("pyproject.toml", MONOREPO_ROOT),
            (
                "inner/pyproject.toml",
                r#"
                    [tool.colint]
                    extend = "../pyproject.toml"

                    [tool.colint.lint.extend-per-file-ignores]
                    "tests/**" = ["API-005"]
                    "settings.py" = ["STY-001"]
                "#,
            ),
            (
                "replaced/pyproject.toml",
                r#"
                    [tool.colint]
                    extend = "../pyproject.toml"

                    [tool.colint.lint.per-file-ignores]
                    "!src/**" = ["API-005"]
                "#,
            ),
        ]);
        assert_eq!(vec!["API-002"], project.ignored("tests/unit/app.py"));
        assert!(project.ignored("src/app.py").is_empty());
        assert_eq!(vec!["API-005"], project.ignored("inner/tests/app.py"));
        assert_eq!(vec!["STY-001"], project.ignored("inner/src/settings.py"));
        assert_eq!(
            vec!["DOC-001", "DOC-002"],
            project.ignored("inner/src/generated/app.py")
        );
        assert_eq!(vec!["API-005"], project.ignored("replaced/generated/a.py"));
        assert!(project.ignored("replaced/src/app.py").is_empty());
    }

    #[test]
    fn mistakes_are_reported() {
        for (source, expected) in [
            ("warnings-as-errors = ", "invalid configuration"),
            ("warnings-as-erors = true", "unknown field"),
            ("[lint]\nignore = [\"GUI-999\"]", "unknown rule `GUI-999`"),
            ("[rules]\nCOL-001 = false", "unknown rule `COL-001`"),
            (
                "[lint.per-file-ignores]\n\"a[\" = [\"GUI\"]",
                "invalid configuration",
            ),
            ("extend = \"missing.toml\"", "cannot extend"),
            ("extend = \"pyproject.toml\"", "no [tool.colint] section"),
            ("extend = \".colint.toml\"", "leads back to"),
        ] {
            let project = Project::new(&[
                (".colint.toml", source),
                ("pyproject.toml", "[project]\nname = \"app\"\n"),
            ]);
            let error = project.error("app.py");
            assert!(error.contains(expected), "{source}\n{error}");
        }
    }

    /// Reads the same settings from `.colint.toml` and from `[tool.colint]` in
    /// `pyproject.toml`, and requires both to succeed or fail alike.
    fn read_both(settings: &str) -> Result<FileConfig, String> {
        let nested = settings
            .lines()
            .map(|line| match line.trim_start().strip_prefix('[') {
                Some(header) => format!("[tool.colint.{header}"),
                None => line.to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n");
        let project = Project::new(&[
            (DEDICATED_FILE, settings),
            (PYPROJECT_FILE, &format!("[tool.colint]\n{nested}\n")),
        ]);
        let dedicated = read_required(&project.0.join(DEDICATED_FILE));
        let pyproject = read_required(&project.0.join(PYPROJECT_FILE));
        match (dedicated, pyproject) {
            (Ok(dedicated), Ok(pyproject)) => {
                assert_eq!(dedicated, pyproject, "{settings}");
                Ok(dedicated)
            }
            (Err(error), Err(_)) => Err(error),
            (dedicated, pyproject) => panic!(
                "only one file accepts these settings:\n{settings}\n\
                 {DEDICATED_FILE}: {dedicated:?}\n{PYPROJECT_FILE}: {pyproject:?}"
            ),
        }
    }

    /// Every setting, with a value that differs from its default.
    const EVERY_SETTING: &str = r#"
        extend = "../base.toml"
        strict = true
        warnings-as-errors = true
        docstring-convention = "google"
        api001-skip-private-definitions = false
        api002-skip-private-definitions = false
        import-paths = ["shared"]

        [docstring-variable-markup]
        start = "**"
        end = "**"

        [rules]
        GUI-001 = false

        [lint]
        select = ["API"]
        extend-select = ["DOC"]
        ignore = ["API-001"]

        [lint.per-file-ignores]
        "tests/**" = ["API-002"]

        [lint.extend-per-file-ignores]
        "docs/**" = ["DOC"]
    "#;

    #[test]
    fn both_files_support_every_setting() {
        // These patterns have no `..` on purpose: adding a setting stops this
        // from compiling until the setting is checked in both files.
        let FileConfig {
            extend,
            strict,
            warnings_as_errors,
            docstring_convention,
            docstring_variable_markup,
            api001_skip_private_definitions,
            api002_skip_private_definitions,
            import_paths,
            rules,
            lint,
        } = read_both(EVERY_SETTING).unwrap();
        let LintConfig {
            select,
            extend_select,
            ignore,
            per_file_ignores,
            extend_per_file_ignores,
        } = lint;
        for (setting, is_set) in [
            ("extend", extend.is_some()),
            ("strict", strict.is_some()),
            ("warnings-as-errors", warnings_as_errors.is_some()),
            ("docstring-convention", docstring_convention.is_some()),
            (
                "docstring-variable-markup",
                docstring_variable_markup.is_some(),
            ),
            (
                "api001-skip-private-definitions",
                api001_skip_private_definitions.is_some(),
            ),
            (
                "api002-skip-private-definitions",
                api002_skip_private_definitions.is_some(),
            ),
            ("import-paths", import_paths.is_some()),
            ("rules", !rules.is_empty()),
            ("lint.select", select.is_some()),
            ("lint.extend-select", !extend_select.is_empty()),
            ("lint.ignore", !ignore.is_empty()),
            ("lint.per-file-ignores", per_file_ignores.is_some()),
            (
                "lint.extend-per-file-ignores",
                !extend_per_file_ignores.is_empty(),
            ),
        ] {
            assert!(is_set, "EVERY_SETTING must include `{setting}`");
        }
    }

    #[test]
    fn both_files_support_the_older_names() {
        let older = "warnings_as_errors = true\ndocstring_convention = \"google\"\n\
                     api001_skip_private_definitions = false\n\
                     api002_skip_private_definitions = false\nimport_paths = [\"shared\"]\n";
        let newer = "warnings-as-errors = true\ndocstring-convention = \"google\"\n\
                     api001-skip-private-definitions = false\n\
                     api002-skip-private-definitions = false\nimport-paths = [\"shared\"]\n";
        assert_eq!(read_both(newer).unwrap(), read_both(older).unwrap());
    }

    #[test]
    fn both_files_accept_snake_case_lint_settings() {
        let snake = r#"
            [lint]
            extend_select = ["API-001"]
            [lint.per_file_ignores]
            "tests/**" = ["GUI"]
            [lint.extend_per_file_ignores]
            "docs/**" = ["DOC"]
        "#;
        let kebab = snake.replace('_', "-");
        assert_eq!(read_both(snake).unwrap(), read_both(&kebab).unwrap());
    }

    #[test]
    fn both_files_reject_the_same_mistakes() {
        for settings in [
            "unknown = true",
            "extend = true",
            "strict = \"yes\"",
            "warnings-as-errors = \"yes\"",
            "warnings-as-errors = ",
            "[unknown]\nkey = true",
            "[lint]\nunknown = []",
            "[lint]\nselect = \"ALL\"",
            "[lint]\nextend_select = []\nextend-select = []",
        ] {
            assert!(read_both(settings).is_err(), "{settings}");
        }
    }

    #[test]
    fn documented_settings_work_in_both_files() {
        read_both(include_str!("../.colint.toml.example")).unwrap();

        let readme = include_str!("../README.md").replace("\r\n", "\n");
        let snippets = readme
            .split("```toml\n")
            .skip(1)
            .filter_map(|rest| rest.split("```").next())
            .collect::<Vec<_>>();
        assert!(!snippets.is_empty());
        for snippet in snippets {
            let settings = snippet
                .replace("[tool.colint]\n", "")
                .replace("[tool.colint.", "[");
            read_both(&settings).unwrap_or_else(|error| panic!("{error}\n{snippet}"));
        }
    }

    #[test]
    fn an_explicit_configuration_applies_to_every_file() {
        let project = Project::new(&[
            ("pyproject.toml", MONOREPO_ROOT),
            ("strict.toml", "[lint]\nignore = [\"API-001\"]\n"),
        ]);
        let mut resolver = ConfigResolver::new(Some(&project.0.join("strict.toml"))).unwrap();
        let config = resolver.for_file(&project.0.join("app.py")).unwrap();
        assert!(!config.rules["API-001"]);
        assert!(config.rules["GUI-001"]);
        assert!(ConfigResolver::new(Some(&project.0.join("missing.toml"))).is_err());
    }
}
