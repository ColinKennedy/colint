# colint design decisions

See the [API-002 review of clew helpers](docs/design/api-002-clew.md) for
expected diagnostics, exceptions and the open question about `bind_text`.

This file records the initial product decisions agreed on 2026-09-23.

## Rule identity and default severity

Every diagnostic has a stable `GRP-NNN` code and a descriptive rule name. The
code is the configuration and suppression identifier. The prefix groups rules
by check category, and each group's number restarts at 1: `API` (function
design and correctness), `DOC` (documentation), `STY` (style and
organization), and `GUI` (Qt/PySide widgets).

| Code | Rule | Default severity |
| --- | --- | --- |
| API-001 | predicate-in-function | warning |
| API-002 | loft-from-caller | warning |
| API-003 | redundant-type-hint | error |
| API-004 | empty-string-return | error |
| API-005 | assert-in-production | error |
| API-006 | none-polymorphism | warning |
| API-007 | bare-reraise | warning |
| API-008 | silent-pass | warning |
| API-009 | broad-suppress | warning |
| DOC-001 | docstring-convention | warning |
| DOC-002 | direct-raises-only | error |
| STY-001 | nested-import | error |
| STY-002 | pytest-expected-left | warning |
| STY-003 | logging-dynamic-quote | warning |
| STY-004 | module-order | warning |
| GUI-001 | widget-tooltip | warning |
| GUI-002 | qt-model-parent | error |

`API-001` removes the checks at the start of a function one by one, until the function starts by doing or deciding something, and reports all of them in one finding. `API-004` recommends `None` for a not-found result and requires a return annotation that includes `None`, including unions with other result types. `API-003` only compares direct calls to functions defined in the same parsed module; imported symbols are deliberately out of scope. `STY-002` applies only to ordinary pytest equality assertions. `DOC-002` follows Google-style `Raises:` documentation and permits it only where the function itself directly raises. `API-002` names the queried parameter(s), the exact value(s) that the caller can pass instead, and the direct consumer when it can identify one. A query is a method call, a hard-coded key, index, or slice, or any nested lookup; a single plain attribute, a computed key, a write, and a call whose result is discarded are not, although a query that leads up to one of the last three still counts. Several uses are reported only when they all repeat one hard-coded lookup, without calls. `GUI-001` applies to widget instances, not custom widget-class definitions or their constructors. A `# NOTE: reason` comment directly above one widget, or on its line, permits a missing tooltip. `API-007` accepts any statement beside the re-raise, but not a comment. It also accepts a lone re-raise when a later except clause of the same `try` does anything else, because the re-raise keeps the exception from reaching that clause. `API-008` requires a `# NOTE: reason` comment, whatever exception type is caught. `API-009` reports only `Exception` and `BaseException`.

[DOC-001](docs/rules/DOC-001.md) compares wrapped names with the parameters
of the enclosing function. It reports each mismatch at the opening delimiter.
Bare names are ambiguous, so the check leaves them alone. The configured
`docstring-variable-markup` supplies the suggested opening and closing strings.

## Rule documentation

Every rule has a page at `docs/rules/<code>.md`, linked from the README. It opens
with a before and after snippet, followed by the justification and the details.
`src/documentation_tests.rs` enforces this and runs colint on the snippets: each
"before" must report only its own rule, and each "after" must report nothing.

## Tests

Python that the tests analyze lives in `tests/fixtures`, not in Rust strings.
Its [README](tests/fixtures/README.md) explains the folders, which are named after
the outcome to expect.

## Configuration and strict mode

Settings are read from `.colint.toml` or from `[tool.colint]` in `pyproject.toml`, following ruff's layout. Both formats accept `kebab-case` and `snake_case` names at the top level and under `lint`. Specifying both spellings of the same setting in one file is an error. The older `[rules]` table remains supported.

- Both files are read into one Rust type, so they support the same settings. Tests in `src/config.rs` list every setting without a catch-all, so a new one does not compile until it is checked in both files.
- Each analyzed file uses the closest configuration above it. In one folder, `.colint.toml` beats `pyproject.toml`, and a `pyproject.toml` without `[tool.colint]` is skipped. A file with no configuration above it uses the one found from the current directory.
- Configurations are merged only through `extend`, which names one other file. `select` replaces the inherited rules; `extend-select`, `ignore`, and `extend-per-file-ignores` adjust them; any other setting replaces the inherited value.
- `per-file-ignores` patterns are relative to the folder of the file that declares them. A single `*` cannot cross a directory separator. `**/` matches zero or more directories. A bare filename such as `settings.py` matches at any depth.
- Invalid TOML, unknown settings, unknown rules, a missing `extend` target, and an `extend` loop are errors. They are never silently replaced by the defaults.
- `warnings-as-errors` escalates only warnings in files whose configuration sets it.

`api001-skip-private-definitions` and `api002-skip-private-definitions` default
to `true`. They skip API-001 and API-002 for underscore-prefixed functions and
methods, plus every member of an underscore-prefixed class. Set either to
`false` to lint those definitions with that rule.

The closest explicit `strict` value in the inheritance chain applies to the whole chain and defaults to `false`. With `strict = true`, each `select` starts from all rules. Explicit ignores and legacy rule disables still apply. Resolving strictness before rule selection lets a child set `strict = false` to recover its parent's narrower selection.

The command-line flag `--strict` forces every registered rule on, including ignored ones. Both forms of strict mode escalate warnings and respect `per-file-ignores`.

## Exit statuses

| Status | Meaning |
| --- | --- |
| 0 | No errors; warnings are permitted unless escalated. |
| 1 | Warnings only, escalated through `warnings-as-errors`, `strict = true`, or `--strict`. |
| 2 | At least one native error-level finding, or an invalid configuration. |

## Suppressions

`# noqa` suppresses all diagnostics on its source line. `# noqa: STY-001,API-005` and `# colint: ignore[STY-001,API-005]` suppress only the listed rule codes on that line; entries may also use rule names (e.g. `nested-import`) interchangeably with codes in the same bracket. For nested imports, use a `# NOTE: reason` justification comment immediately before one import or a contiguous import group; it may be multiline and blank lines do not split the group. This explicit NOTE syntax is the required guidance for generated code.

## Input and output

The CLI accepts Python files and directories, recursively scans `*.py`, and ignores common generated and virtual-environment directories. Diagnostics use `path:line:column: GRP-NNN - message [severity]`, include a fix recommendation, and `--json` emits structured diagnostics. `--include-header` prepends suppression guidance to human-readable output only. Python 3.10+ syntax is targeted. Automatic rewriting is intentionally not part of this first release.

## Robustness

Every check works on the Tree-sitter syntax tree rather than on source text, so
results do not depend on whitespace, CRLF line endings, tab indentation,
comments, or backslash line continuations, and nested definitions are never
reported twice. `src/permutation_tests.rs` enforces this: each rule's cases are
re-run under layout transformations and every suppression form.

## Rust quality gates

The repository uses `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`. GitHub Actions runs all three checks on every push and pull request.
