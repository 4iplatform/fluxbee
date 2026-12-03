#!/usr/bin/env python3
"""Guard for FINDINGS A-149: every channel IO node is built on the IO skeleton
(docs/io/io-skeleton-v1.md §1, R1 and R2; §8).

In nodes/io, a directory named io-* is a channel IO node and any other is a library (the skeleton):

- a channel IO node depends on io-skeleton, and on neither fluxbee-sdk nor sy-common (the SY
  services' library, nodes/sy/common), and its src/main.rs calls io_skeleton::run;
- io-skeleton and every library depend on no sy-common;
- the workspace's members are the directories that hold a Cargo.toml.

The system services that were IO nodes (IO.cloud, IO.web, IO.blob) are SY services in nodes/sy
since the SY move (docs/io-to-sy-v1.md): nothing here is an exception.

`--self-test` runs the guard on a small tree, sound and then broken one rule at a time, and fails
unless the sound tree passes and every broken one fails.
"""
import shutil
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
IO_DIR = ROOT / "nodes" / "io"
SKELETON_CRATE = "io-skeleton"
SY_LIBRARY = "sy-common"
FORBIDDEN_FOR_NODES = {"fluxbee-sdk", SY_LIBRARY}


def dependencies(manifest: dict) -> set[str]:
    """Every crate a manifest depends on, in any dependency table, by its package name."""
    found = set()

    def take(table: dict) -> None:
        for name, spec in table.items():
            package = spec.get("package") if isinstance(spec, dict) else None
            found.add(package or name)

    for key in ("dependencies", "dev-dependencies", "build-dependencies"):
        take(manifest.get(key, {}))
    for target in manifest.get("target", {}).values():
        for key in ("dependencies", "dev-dependencies", "build-dependencies"):
            take(target.get(key, {}))
    return found


def check(io_dir: Path) -> list[str]:
    problems = []
    workspace_file = io_dir / "Cargo.toml"
    if not workspace_file.is_file():
        return [f"{workspace_file} is missing"]
    workspace = tomllib.loads(workspace_file.read_text())
    members = set(workspace.get("workspace", {}).get("members", []))
    crates = {p.parent.name for p in io_dir.glob("*/Cargo.toml") if p.parent.name != "target"}
    for missing in sorted(crates - members):
        problems.append(f"nodes/io/{missing} holds a crate the workspace does not name")
    for gone in sorted(members - crates):
        problems.append(f"the workspace names nodes/io/{gone}, which holds no crate")

    for name in sorted(crates):
        manifest = tomllib.loads((io_dir / name / "Cargo.toml").read_text())
        package = manifest.get("package", {}).get("name", name)
        deps = dependencies(manifest)
        if name.startswith("io-"):
            if SKELETON_CRATE not in deps:
                problems.append(f"nodes/io/{name}: a channel IO node depends on {SKELETON_CRATE}")
            for forbidden in sorted(deps & FORBIDDEN_FOR_NODES):
                problems.append(
                    f"nodes/io/{name}: a channel IO node does not depend on {forbidden}: "
                    f"what it needs comes through {SKELETON_CRATE}"
                )
            main = io_dir / name / "src" / "main.rs"
            if not main.is_file() or "io_skeleton::run::<" not in main.read_text():
                problems.append(f"nodes/io/{name}: its src/main.rs calls io_skeleton::run::<..>()")
        elif SY_LIBRARY in deps:
            problems.append(f"nodes/io/{name}: a library here depends on no {SY_LIBRARY}")
    return problems


def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


def sound_tree(root: Path) -> None:
    write(root / "Cargo.toml", '[workspace]\nmembers = ["skeleton", "io-chat"]\n')
    write(root / "skeleton/Cargo.toml", '[package]\nname = "io-skeleton"\n[dependencies]\nfluxbee-sdk.workspace = true\n')
    write(root / "io-chat/Cargo.toml", '[package]\nname = "io-chat"\n[dependencies]\nio-skeleton = { path = "../skeleton" }\n')
    write(root / "io-chat/src/main.rs", "fn main() { io_skeleton::run::<Chat>() }\n")


BROKEN = {
    "a node without the skeleton": lambda r: write(
        r / "io-chat/Cargo.toml", '[package]\nname = "io-chat"\n[dependencies]\nanyhow = "1"\n'),
    "a node with sy-common": lambda r: write(
        r / "io-chat/Cargo.toml",
        '[package]\nname = "io-chat"\n[dependencies]\nio-skeleton = { path = "../skeleton" }\nsy-common = { path = "../../sy/common" }\n'),
    "a node with fluxbee-sdk in its dev-dependencies": lambda r: write(
        r / "io-chat/Cargo.toml",
        '[package]\nname = "io-chat"\n[dependencies]\nio-skeleton = { path = "../skeleton" }\n[dev-dependencies]\nfluxbee-sdk = { path = "x" }\n'),
    "a node with sy-common renamed": lambda r: write(
        r / "io-chat/Cargo.toml",
        '[package]\nname = "io-chat"\n[dependencies]\nio-skeleton = { path = "../skeleton" }\ntools = { package = "sy-common", path = "../../sy/common" }\n'),
    "a node whose main does not run the skeleton": lambda r: write(
        r / "io-chat/src/main.rs", "fn main() { my_own_loop() }\n"),
    "the skeleton with sy-common": lambda r: write(
        r / "skeleton/Cargo.toml",
        '[package]\nname = "io-skeleton"\n[dependencies]\nsy-common = { path = "../../sy/common" }\n'),
    "a family library with sy-common": lambda r: (
        write(r / "mail/Cargo.toml", '[package]\nname = "io-mail"\n[dependencies]\nsy-common = { path = "../../sy/common" }\n'),
        write(r / "Cargo.toml", '[workspace]\nmembers = ["skeleton", "io-chat", "mail"]\n'),
    ),
    "a crate the workspace does not name": lambda r: write(
        r / "io-other/Cargo.toml", '[package]\nname = "io-other"\n[dependencies]\nio-skeleton = { path = "../skeleton" }\n'),
}


def self_test() -> int:
    failures = []
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp) / "sound"
        sound_tree(base)
        if check(base):
            failures.append(f"the sound tree fails: {check(base)}")
        for label, breaks in BROKEN.items():
            broken = Path(tmp) / label.replace(" ", "-")
            shutil.copytree(base, broken)
            breaks(broken)
            if not check(broken):
                failures.append(f"not caught: {label}")
    for failure in failures:
        print(f"io-skeleton guard self-test: {failure}")
    if failures:
        return 1
    print(f"io-skeleton guard self-test: OK ({len(BROKEN)} broken trees caught)")
    return 0


def main() -> int:
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    problems = check(IO_DIR)
    for problem in problems:
        print(f"io-skeleton guard: {problem}")
    if problems:
        print("io-skeleton guard: FAILED. Every channel IO node is built on the IO skeleton "
              "(docs/io/io-skeleton-v1.md).")
        return 1
    print("io-skeleton guard: OK (every channel IO node in nodes/io is built on the IO skeleton)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
