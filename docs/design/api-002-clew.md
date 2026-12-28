# API-002 decisions from clew

These are expected outcomes for [clew PR #84](https://github.com/ColinKennedy/clew/pull/84)
at [fdbb712](https://github.com/ColinKennedy/clew/tree/fdbb71256b0e3536c1b009f1bd0a38909dfa4e5c),
evaluated without its inline ignores. They describe how we want to review
the rule. The [rule reference](../rules/API-002.md) describes the implementation.

| Helper | Expected diagnostic | Reason |
| --- | --- | --- |
| [`statuses(player)`][statuses] | Report while public | If this helper needs to know how `Player` stores its steps, consider a method on `Player`. Otherwise pass the steps directly. The same advice applies to a list comprehension and a tuple built from a generator. |
| [`summary(run)`][summary] | Skip by default | The function is nested inside one test. Treat it as private. A public function using only `run[2]` still warrants a finding. |
| [`found(index, request)`][found] | Report | Accept the matches from `index.match(request)`. The helper can still handle `None` and transform the matches. A returned comprehension alone cannot decide this case. |
| [`initial(case)`][initial] | Report | Ask for `case["screen"]`. A suggestion to take `object` adds no useful type information. |
| [`check_steps(steps, expected)`][steps] | Report | Both reads select `expected["steps"]`. Accept the expected steps directly. |
| [`lookup(..., bindings)`][lookup] | Report | Accept an iterable of key-value pairs from `bindings.items()`. Filtering out output slots stays in the helper. |
| [`load(path)`][load] | Skip | This loader owns reading the file and decoding its contents. This decision applies to the loader. Keep checking functions that need only a path component. |
| [`level_of(case)`][level] | Report | Accept `case.id`. Parsing the identifier remains the helper's job. |
| [`restore(state)`][restore] | Report while public | The caller can pass `state.to_dict()`. Privata should first identify that only this module calls the function. A private `_restore` falls under the default private exemption. |

## Open decision

[`bind_text(text, values)`][bind] uses `values.items()`, like `lookup`.
Preserving its mapping interface may justify a local ignore or a narrower
rule exemption. Leave that choice open. The caller can pass pairs without
converting the values to text, so string conversion alone does not settle it.

[statuses]: https://github.com/ColinKennedy/clew/blob/fdbb71256b0e3536c1b009f1bd0a38909dfa4e5c/tests/test_c8_player.py#L18
[summary]: https://github.com/ColinKennedy/clew/blob/fdbb71256b0e3536c1b009f1bd0a38909dfa4e5c/tests/test_c3.py#L587
[found]: https://github.com/ColinKennedy/clew/blob/fdbb71256b0e3536c1b009f1bd0a38909dfa4e5c/tests/test_korean.py#L90
[initial]: https://github.com/ColinKennedy/clew/blob/fdbb71256b0e3536c1b009f1bd0a38909dfa4e5c/tests/request_suite.py#L159
[steps]: https://github.com/ColinKennedy/clew/blob/fdbb71256b0e3536c1b009f1bd0a38909dfa4e5c/tests/request_suite.py#L203
[lookup]: https://github.com/ColinKennedy/clew/blob/fdbb71256b0e3536c1b009f1bd0a38909dfa4e5c/src/clew/_receipts.py#L13
[load]: https://github.com/ColinKennedy/clew/blob/fdbb71256b0e3536c1b009f1bd0a38909dfa4e5c/benchmarks/a2ui_stats.py#L121
[level]: https://github.com/ColinKennedy/clew/blob/fdbb71256b0e3536c1b009f1bd0a38909dfa4e5c/benchmarks/splitter/typos.py#L781
[restore]: https://github.com/ColinKennedy/clew/blob/fdbb71256b0e3536c1b009f1bd0a38909dfa4e5c/tests/test_repeat_guard.py#L92
[bind]: https://github.com/ColinKennedy/clew/blob/fdbb71256b0e3536c1b009f1bd0a38909dfa4e5c/src/clew/binding.py#L102
