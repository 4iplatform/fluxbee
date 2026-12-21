#!/usr/bin/env python3
"""Guard for docs/ich-and-identifiers-v1.md §3.4 and §11's stage 4: the ED's software reads no
person's identifier in identity. Only an IO node uses an identifier to communicate: the ED's
software names a person by ILK, or hands an address on as text, and the IO node finds the
identifier (§7.1, §7.2).

In the AI SDK (crates/fluxbee_ai_sdk/src) and the AI nodes (nodes/ai), no source calls one of the
SDK's readers of identifiers:

- `who_writes`, `holder`: from an identifier to its ILK;
- `identifier_of`, `identifiers_of`, `identifier_to_write_to`: from an ILK to its identifiers;
- their `_from_shm_name` and `_from_hive_id` forms, and `identifier_holder_*`.

Two things are not read:

- the org chart (crates/fluxbee_ai_sdk/src/org_chart.rs): a colleague's declared email and phones
  are person data, shown when the structure allows it (§3.4);
- a file's tests, from its `#[cfg(test)]` line on: a test's fake of an IO node looks an address up
  as the node does.

`--self-test` runs the guard on a small tree, sound and then broken one way at a time, and fails
unless the sound tree passes and every broken one fails.
"""
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCANNED = ("crates/fluxbee_ai_sdk/src", "nodes/ai")
DECLARED_DATA = ("crates/fluxbee_ai_sdk/src/org_chart.rs",)
READERS = (
    "who_writes",
    "who_writes_from_shm_name",
    "who_writes_from_hive_id",
    "holder",
    "identifier_holder_from_shm_name",
    "identifier_holder_from_hive_id",
    "identifier_of",
    "identifiers_of",
    "identifiers_of_from_shm_name",
    "identifiers_of_from_hive_id",
    "identifier_to_write_to",
)
# A call or an import of a reader: `.who_writes(`, `identity::identifier_of(`, `use …::{who_writes}`.
CALL = re.compile(r"(?<![A-Za-z0-9_])(" + "|".join(READERS) + r")\s*\(")
IMPORT = re.compile(
    r"^\s*(?:pub\s+)?use\s[^;]*?(?<![A-Za-z0-9_])(" + "|".join(READERS) + r")(?![A-Za-z0-9_])",
    re.MULTILINE | re.DOTALL,
)
TESTS = re.compile(r"^\s*#\[cfg\(test\)\]", re.MULTILINE)
RULE = "docs/ich-and-identifiers-v1.md §3.4"


def problems(root: Path) -> list[str]:
    found = []
    scanned = 0
    for folder in SCANNED:
        for source in sorted((root / folder).rglob("*.rs")):
            relative = source.relative_to(root).as_posix()
            if "/target/" in relative or relative in DECLARED_DATA:
                continue
            scanned += 1
            text = source.read_text(encoding="utf-8")
            tests = TESTS.search(text)
            code = text[: tests.start()] if tests else text
            # Comments name the readers freely: only code counts.
            code = re.sub(r"//[^\n]*", "", code)
            for match in list(CALL.finditer(code)) + list(IMPORT.finditer(code)):
                line = code.count("\n", 0, match.start(1)) + 1
                found.append(
                    f"{relative}:{line}: reads a person's identifier ({match.group(1)}): the ED's "
                    f"software names a person by ILK and the IO node finds the identifier ({RULE})"
                )
    if scanned == 0:
        found.append(f"no source was read under {', '.join(SCANNED)}: the guard checks nothing")
    return found


def self_test() -> int:
    sound = {
        "crates/fluxbee_ai_sdk/src/write_first.rs": (
            "// `who_writes(` in a comment is no call.\n"
            "fn mailbox(directory: &IdentityDirectory) { directory.channels_of(ED); }\n"
            "fn stakeholder(x: u8) {}\n"
            "#[cfg(test)]\nmod tests { fn opened() { directory.who_writes(\"email\", a, T); } }\n"
        ),
        "crates/fluxbee_ai_sdk/src/org_chart.rs": (
            "fn emails() { directory.identifiers_of(ilk); directory.identifier_of(i, E, t); }\n"
        ),
        "nodes/ai/ai-generic/src/bin/ai_node_runner.rs": "fn main() {}\n",
    }
    broken = {
        "a call in the AI SDK": (
            "crates/fluxbee_ai_sdk/src/write_first.rs",
            "fn by_address() { directory.who_writes(MAIL, address, tenant); }\n",
        ),
        "a call in an AI node": (
            "nodes/ai/ai-generic/src/bin/ai_node_runner.rs",
            "fn main() { identifiers_of_from_hive_id(&hive, ilk); }\n",
        ),
        "an import": (
            "crates/fluxbee_ai_sdk/src/cases_tools.rs",
            "use fluxbee_sdk::identity::{\n    identifier_to_write_to, IdentityDirectory,\n};\n",
        ),
        "a holder lookup": (
            "crates/fluxbee_ai_sdk/src/cases_tools.rs",
            "fn who() { directory.holder(\"email\", address, scope); }\n",
        ),
    }

    def run(files: dict) -> list[str]:
        with tempfile.TemporaryDirectory() as tree:
            for name, text in files.items():
                path = Path(tree) / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            return problems(Path(tree))

    failed = False
    if found := run(sound):
        failed = True
        print("self-test: the sound tree fails:", *found, sep="\n  ")
    for what, (name, text) in broken.items():
        if not run({**sound, name: text}):
            failed = True
            print(f"self-test: {what} passes")
    if run({}) == []:
        failed = True
        print("self-test: an empty tree passes")
    print("self-test:", "FAILED" if failed else f"ok (1 sound tree, {len(broken) + 1} broken)")
    return 1 if failed else 0


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        return self_test()
    found = problems(ROOT)
    for problem in found:
        print(problem)
    print("ED reads no identifier:", f"{len(found)} problem(s)" if found else "ok")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
