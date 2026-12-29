# Test fixtures

Python that colint's tests analyze. Each rule has its own folder, and the folder
inside of it says what to expect from that rule:

| Folder | Expected result |
| --- | --- |
| `good/` | Not reported |
| `bad/` | Reported once |
| `bad/two_findings/` | Reported twice |
| `good/private/` | Not reported, unless private definitions are checked too |
| `good/test_files/` | Not reported in test files, reported elsewhere |
| `good/snippets/`, `bad/snippets/` | The same, after each line is put into a template |
| `templates/` | Neither, until an uppercase name such as `VALUE` is filled in |

Some snippets are pairs, such as `(thing["foo"].append(1), thing["foo"])`. The
comment above them says what the second half is for.

To add a test, add a file to `good/`, `bad/`, `bad/two_findings/`, or
`good/private/`. "Good" and "bad" are only about the rule that the folder is named
after. Another rule may still report the file.

Running colint on this folder reports most of `bad/`, with two exceptions:

- API-005 allows asserts in tests, so the tests pretend that its files are elsewhere.
- `GUI-002/bad/imported_*` are small projects. Only the file that imports the model
  is reported.
