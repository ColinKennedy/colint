# colint

`colint` is an MIT-licensed Rust command-line linter for opinionated Python
code reviews. It parses Python with Tree-sitter, so diagnostics include stable
source locations even for multiline expressions.

## Install

Once published, install the `ColinKennedy` PyPI distribution with:

```powershell
python -m pip install colint
```

```powershell
cargo run -- path\to\project
cargo run -- --strict --json src
cargo run -- --include-header src
```

Contributors can run the same quality gates as CI with `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings`, and `cargo test --all-targets`.
CI also checks this repository's Python with the colint in the checkout:
`cargo run --locked -- .`.
Every merge is released, so each pull request needs a new version; see
[PUBLISHING.md](PUBLISHING.md).

Rules have stable codes in the `GRP-NNN` form, grouped by check category
(`API`, `DOC`, `STY`, `GUI` — see [Checks](#checks) below). A line may
suppress all findings
with `# noqa`, or selected findings with `# noqa: STY-001,API-005` or
`# colint: ignore[STY-001,API-005]`. Rule names work too, e.g.
`# colint: ignore[nested-import]`, and both forms may be mixed in the same
list. Codes are matched case-insensitively and spacing is flexible
(`#colint:ignore[ sty-001 ]`). `# noqa: E501`, which names only another
linter's codes, does not suppress colint findings. Suppressions must be real
comments on the finding's first line; text inside a string literal is ignored.
For a nested import (STY-001), use `# NOTE: reason` immediately above the
import or contiguous import group; blank lines do not split that group. Use
this NOTE form for any intentional nested import, especially generated code.
For a silent `pass` (API-008), put `# NOTE: reason` inside the except clause.
For a widget without a tooltip (GUI-001), put it directly above the widget.

Pass `--include-header` to prepend this suppression guidance to ordinary
human-readable output. The header is not included by default and is never
included in `--json` output.

The complete agreed rule and behavior contract is in [DESIGN.md](DESIGN.md).

## Checks

Rule codes are grouped by check category. Each group's number restarts at 1.
Each code links to a page with a before and after example, the reasoning behind
the rule, and exactly what it reports.

### API — Function Design & Correctness

| Code | Rule | Severity | Justification |
| --- | --- | --- | --- |
| [API-001](https://github.com/ColinKennedy/colint/blob/master/docs/rules/API-001.md) | predicate-in-function | warning | A conditional no-op hides control flow the caller should own. |
| [API-002](https://github.com/ColinKennedy/colint/blob/master/docs/rules/API-002.md) | loft-from-caller | warning | Passing a whole object hides the one value the callee needs. |
| [API-003](https://github.com/ColinKennedy/colint/blob/master/docs/rules/API-003.md) | redundant-type-hint | error | A duplicated annotation can silently drift from the real type. |
| [API-004](https://github.com/ColinKennedy/colint/blob/master/docs/rules/API-004.md) | empty-string-return | error | An empty string return is easily confused with a real value. |
| [API-005](https://github.com/ColinKennedy/colint/blob/master/docs/rules/API-005.md) | assert-in-production | error | `python -O` strips asserts, silently disabling the check. |
| [API-006](https://github.com/ColinKennedy/colint/blob/master/docs/rules/API-006.md) | none-polymorphism | warning | Treating `None` as falsy avoids a second, redundant check. |
| [API-007](https://github.com/ColinKennedy/colint/blob/master/docs/rules/API-007.md) | bare-reraise | warning | A handler that only re-raises adds nothing; log or remove it. |
| [API-008](https://github.com/ColinKennedy/colint/blob/master/docs/rules/API-008.md) | silent-pass | warning | An unexplained `pass` hides errors; say why it is safe to ignore. |
| [API-009](https://github.com/ColinKennedy/colint/blob/master/docs/rules/API-009.md) | broad-suppress | warning | Suppressing `Exception` also hides typos and real bugs. |

### DOC — Documentation

| Code | Rule | Severity | Justification |
| --- | --- | --- | --- |
| [DOC-001](https://github.com/ColinKennedy/colint/blob/master/docs/rules/DOC-001.md) | docstring-convention | warning | Inconsistent parameter markup breaks generated documentation. |
| [DOC-002](https://github.com/ColinKennedy/colint/blob/master/docs/rules/DOC-002.md) | direct-raises-only | error | Documenting inherited raises hides which errors this call owns. |

### STY — Style & Organization

| Code | Rule | Severity | Justification |
| --- | --- | --- | --- |
| [STY-001](https://github.com/ColinKennedy/colint/blob/master/docs/rules/STY-001.md) | nested-import | error | Nested imports hide dependencies and delay import errors. |
| [STY-002](https://github.com/ColinKennedy/colint/blob/master/docs/rules/STY-002.md) | pytest-expected-left | warning | Expected-first assertions give clearer, consistent failures. |
| [STY-003](https://github.com/ColinKennedy/colint/blob/master/docs/rules/STY-003.md) | logging-dynamic-quote | warning | Unquoted placeholders hide whitespace or empty values in logs. |
| [STY-004](https://github.com/ColinKennedy/colint/blob/master/docs/rules/STY-004.md) | module-order | warning | A fixed layout makes every module easier to scan and navigate. |

### GUI — Qt/PySide Widgets

| Code | Rule | Severity | Justification |
| --- | --- | --- | --- |
| [GUI-001](https://github.com/ColinKennedy/colint/blob/master/docs/rules/GUI-001.md) | widget-tooltip | warning | A missing tooltip leaves users without in-app guidance. |
| [GUI-002](https://github.com/ColinKennedy/colint/blob/master/docs/rules/GUI-002.md) | qt-model-parent | error | Without a parent, Qt cannot manage the model's lifetime. |

## Configuration

Put settings in `pyproject.toml`, or in a separate `.colint.toml`. The layout
follows ruff's.

```toml
# pyproject.toml
[tool.colint]
warnings-as-errors = false
# API-001 and API-002 skip private definitions by default. Private means an
# underscore-prefixed function or method, or any member of an underscore-
# prefixed class.
api001-skip-private-definitions = true
api002-skip-private-definitions = true
# Additional Python package roots used to resolve imported Qt model/proxy bases.
# Relative paths are resolved from this configuration file.
import-paths = ["../shared-python", "C:/work/company-python"]
docstring-variable-markup = { start = "`", end = "`" }

[tool.colint.lint]
select = ["ALL"]
ignore = ["GUI", "STY-004"]

[tool.colint.lint.per-file-ignores]
"tests/**" = ["API-002"]
```

In `.colint.toml`, leave out the `tool.colint` part: `[tool.colint.lint]` becomes
`[lint]`. If a folder has both files, colint uses only `.colint.toml`.
To keep the project settings and override individual values, put
`extend = "pyproject.toml"` at the top of `.colint.toml`.

### Choosing rules

Every rule is enabled by default. Rules can be named by code (`GUI-001`), by name
(`widget-tooltip`), by group (`GUI`), or with `ALL`. A specific choice beats a
broad one, so `select = ["GUI-001"]` with `ignore = ["GUI"]` keeps `GUI-001`.

| Setting | Effect |
| --- | --- |
| `select` | Enable only these rules. |
| `extend-select` | Also enable these rules. |
| `ignore` | Disable these rules. |
| `per-file-ignores` | Disable rules for files that match a pattern. |
| `extend-per-file-ignores` | Add patterns to the inherited ones. |

Patterns are relative to the folder containing the configuration that declares
them. A single `*` stays within one folder. Use `**/` for zero or more folders.
Start a pattern with `!` to match every other file.

| Pattern | Matches |
| --- | --- |
| `*.py` | Python files directly in the configuration folder |
| `foo/*.py` | Python files directly in `foo` |
| `foo/**/*.py` | Python files in `foo` and all its subfolders |
| `settings.py` | A file named `settings.py` at any depth |

### Sharing settings in a monorepo

Each Python file uses the closest configuration above it, and nothing is merged
unless you ask for it. To build on another configuration, name it with `extend`:

```toml
# pyproject.toml at the root
[tool.colint]
warnings-as-errors = true

[tool.colint.lint]
ignore = ["GUI", "STY-004"]
```

```toml
# packages/viewer/pyproject.toml
[tool.colint]
extend = "../../pyproject.toml"

[tool.colint.lint]
extend-select = ["GUI"]  # Enable what the root disabled.
ignore = ["API-001"]     # Disable one more rule.
```

Files in `packages/viewer` get every rule except `STY-004` and `API-001`, and
warnings still count as errors.

- `extend-select`, `ignore`, and `extend-per-file-ignores` adjust the inherited
  settings.
- `select` starts over and drops the inherited rule choices. Any other setting
  replaces the inherited value.
- `extend` is relative to the file it is written in. The other file may be a
  `pyproject.toml` or any file in the `.colint.toml` layout, and may itself use
  `extend`.
- Inherited patterns and import paths stay relative to the file that declared
  them.

### Strict mode, errors, and older settings

Set `strict = true` to start with all rules and treat warnings as errors.
Use `ignore` for exceptions. For example, this checks every rule except three:

```toml
[tool.colint]
strict = true

[tool.colint.lint]
ignore = ["API-001", "GUI-002", "STY-004"]
```

In strict mode, `select` starts from all rules even when it lists a subset.
Set `strict = false` to turn off inherited strict mode. To escalate warnings
while keeping a narrower selection, use `warnings-as-errors = true`.

The command-line flag `--strict` forces every rule on, including ignored rules,
and treats warnings as errors. Both modes respect `per-file-ignores`.
`--config` uses one file for every path.

Exit status is `0` for clean runs and ordinary warnings, `1` for warnings
escalated to errors, and `2` whenever an error-level finding exists or the
configuration is invalid. Unknown settings and rules are errors.

Both files accept `snake_case` and `kebab-case` setting names, including
`extend_select`, `per_file_ignores`, and `extend_per_file_ignores`. Use only
one spelling of each setting per file. The older `[rules]` table
(`GUI-001 = false`) still works.

[DOC-001](docs/rules/DOC-001.md) recommends the delimiters in
`docstring-variable-markup` for parameter references. Each defaults to one backtick.
`api001-skip-private-definitions = false` makes API-001 lint private functions,
methods, and class members too. `api002-skip-private-definitions` does the same
for API-002.
`import-paths` supplements `PYTHONPATH` when `GUI-002` resolves imported
project classes. These roots are used for inheritance discovery only; colint
does not emit findings for files that were loaded solely from an import path.
