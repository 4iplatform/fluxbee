#!/usr/bin/env python3
"""Guard for FINDINGS A-149 and the IO spec's R8: every channel IO node is built on the IO skeleton,
and is named by what it does, then by its provider or technology (docs/io/io-skeleton-v1.md §1: R1,
R2, R4 and R8; §8).

In nodes/io, a directory named io-* is a channel IO node and any other is a library (the skeleton, a
family, provider or technology crate):

- a channel IO node depends on io-skeleton, and on neither fluxbee-sdk nor sy-common (the SY
  services' library, nodes/sy/common), and its src/main.rs calls io_skeleton::run;
- its directory is io-<function>-<provider or technology>, its crate is named the same, and its
  contract's channel, the literal in Contract::new("<channel>", ...) in its src, is its function, or
  its provider or technology when an address is good there alone (the ICH's type: `slack`);
- io-skeleton and every library depend on no sy-common; a library's directory is one word, and its
  crate io-<directory>;
- the workspace's members are the directories that hold a Cargo.toml;
- in packaging/base-nodes.json, a channel IO runtime is io.<function>.<provider or technology>, built
  from that node in nodes/io;
- in packaging/solutions, every IO a package launches runs io.<function>.<provider or technology>
  and is named IO.<provider or technology>.<short id> (its middle name part; SY.deploy adds the
  address its order carries, R8), and a connection package is <function>-<provider or technology>,
  of the family <function>.

A word is lowercase letters and digits, a letter first.

The system services that were IO nodes (IO.cloud, IO.web, IO.blob) are SY services in nodes/sy
since the SY move (docs/io-to-sy-v1.md): nothing here is an exception.

`--self-test` runs the guard on a small tree, sound, then in each other sound form, then broken one
rule at a time, and fails unless the sound trees pass and every broken one fails.
"""
import json
import re
import shutil
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
IO_DIR = ROOT / "nodes" / "io"
BASE_NODES = ROOT / "packaging" / "base-nodes.json"
SOLUTIONS = ROOT / "packaging" / "solutions"
SKELETON_CRATE = "io-skeleton"
SY_LIBRARY = "sy-common"
FORBIDDEN_FOR_NODES = {"fluxbee-sdk", SY_LIBRARY}
WORD = "[a-z][a-z0-9]*"
NODE_DIR = re.compile(f"io-({WORD})-({WORD})")
LIBRARY_DIR = re.compile(WORD)
IO_RUNTIME = re.compile(rf"io\.({WORD})\.({WORD})")
CONTRACT_CHANNEL = re.compile(r'Contract::new\(\s*"([^"]*)"')
R8 = "docs/io/io-skeleton-v1.md R8"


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


def contract_channels(node_dir: Path) -> set[str]:
    """The channels a node's contract names: the first argument of each Contract::new in its src."""
    found = set()
    for source in sorted((node_dir / "src").rglob("*.rs")):
        found.update(CONTRACT_CHANNEL.findall(source.read_text()))
    return found


def check_node(io_dir: Path, name: str, manifest: dict, problems: list[str]) -> None:
    deps = dependencies(manifest)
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

    named = NODE_DIR.fullmatch(name)
    if not named:
        problems.append(
            f"nodes/io/{name}: a channel IO node's directory is io-<function>-<provider or "
            f"technology>, two words of lowercase letters and digits ({R8})"
        )
    package = manifest.get("package", {}).get("name", name)
    if package != name:
        problems.append(f"nodes/io/{name}: its crate is named as its directory, not '{package}' ({R8})")
    if named:
        function, provider = named.group(1), named.group(2)
        channels = contract_channels(io_dir / name)
        if not channels:
            problems.append(
                f'nodes/io/{name}: no Contract::new("<channel>", ...) in its src: its contract names '
                f'its function, "{function}", as a literal ({R8})'
            )
        for channel in sorted(channels - {function, provider}):
            problems.append(
                f'nodes/io/{name}: its contract\'s channel is "{channel}", neither its function '
                f'"{function}" nor its provider or technology "{provider}" ({R8})'
            )


def check_library(name: str, manifest: dict, problems: list[str]) -> None:
    if SY_LIBRARY in dependencies(manifest):
        problems.append(f"nodes/io/{name}: a library here depends on no {SY_LIBRARY}")
    if not LIBRARY_DIR.fullmatch(name):
        problems.append(
            f"nodes/io/{name}: a library's directory is one word, the function, provider or "
            f"technology it serves ({R8})"
        )
    package = manifest.get("package", {}).get("name", name)
    if package != f"io-{name}":
        problems.append(f"nodes/io/{name}: a library's crate is io-{name}, not '{package}' (R4)")


def check_base_nodes(base_nodes: Path, nodes: set[str], problems: list[str]) -> None:
    if not base_nodes.is_file():
        problems.append(f"{base_nodes} is missing")
        return
    for entry in json.loads(base_nodes.read_text()).get("runtimes", []):
        runtime = entry.get("runtime", "")
        crate = entry.get("crate", "")
        workspace = entry.get("workspace", "")
        if not runtime.startswith("io.") and workspace != "nodes/io":
            continue
        named = IO_RUNTIME.fullmatch(runtime)
        if not named:
            problems.append(
                f"base-nodes.json: the channel IO runtime '{runtime}' is io.<function>.<provider or "
                f"technology> ({R8})"
            )
        elif crate != f"io-{named.group(1)}-{named.group(2)}":
            problems.append(
                f"base-nodes.json: the runtime '{runtime}' is built from the crate "
                f"io-{named.group(1)}-{named.group(2)}, not '{crate}' ({R8})"
            )
        if workspace != "nodes/io":
            problems.append(
                f"base-nodes.json: the channel IO runtime '{runtime}' is built from nodes/io, "
                f"not '{workspace}'"
            )
        elif crate not in nodes:
            problems.append(
                f"base-nodes.json: the runtime '{runtime}' names the crate '{crate}', which "
                f"nodes/io does not hold"
            )


def check_packages(solutions: Path, problems: list[str]) -> None:
    if not solutions.is_dir():
        problems.append(f"{solutions} is missing")
        return
    for path in sorted(solutions.glob("*/*.json")):
        where = f"solutions/{path.parent.name}/{path.name}"
        try:
            package = json.loads(path.read_text())
        except json.JSONDecodeError:
            problems.append(f"{where} does not read as JSON")
            continue
        for node in package.get("nodes", []):
            if node.get("kind") != "IO":
                continue
            role = node.get("role", "?")
            runtime = node.get("runtime", "")
            named = IO_RUNTIME.fullmatch(runtime)
            if not named:
                problems.append(
                    f"{where}: the IO '{role}' runs '{runtime}', not io.<function>.<provider or "
                    f"technology> ({R8})"
                )
                continue
            function, provider = named.groups()
            if node.get("middle") != provider:
                problems.append(
                    f"{where}: the IO '{role}' runs {runtime}, so its middle name part is "
                    f"'{provider}', not '{node.get('middle')}' ({R8})"
                )
            if package.get("kind") != "connection":
                continue
            if package.get("id") != f"{function}-{provider}":
                problems.append(
                    f"{where}: a connection whose IO runs {runtime} is the package "
                    f"{function}-{provider}, not '{package.get('id')}' ({R8})"
                )
            if package.get("family") != function:
                problems.append(
                    f"{where}: a connection whose IO runs {runtime} is of the family "
                    f"'{function}', not '{package.get('family')}' ({R8})"
                )


def check(io_dir: Path, base_nodes: Path, solutions: Path) -> list[str]:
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

    nodes = set()
    for name in sorted(crates):
        manifest = tomllib.loads((io_dir / name / "Cargo.toml").read_text())
        if name.startswith("io-"):
            nodes.add(name)
            check_node(io_dir, name, manifest, problems)
        else:
            check_library(name, manifest, problems)
    check_base_nodes(base_nodes, nodes, problems)
    check_packages(solutions, problems)
    return problems


def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


def node_manifest(name: str, extra: str = "") -> str:
    return f'[package]\nname = "{name}"\n[dependencies]\nio-skeleton = {{ path = "../skeleton" }}\n{extra}'


def node_main(channel: str = '"chat"', main: str = "io_skeleton::run::<Chat>()") -> str:
    return (
        f'fn contract() -> Contract {{ Contract::new({channel}, "chat") }}\n'
        f"fn main() {{ {main} }}\n"
    )


def base_nodes(*entries: tuple[str, str, str]) -> str:
    runtimes = [{"runtime": r, "crate": c, "workspace": w} for r, c, w in entries]
    return json.dumps({"schema_version": 1, "runtimes": runtimes})


def members(*names: str) -> str:
    return "[workspace]\nmembers = [" + ", ".join(f'"{n}"' for n in names) + "]\n"


def package(package_id: str, kind: str, family: str | None, *ios: tuple[str, str, str]) -> str:
    nodes = [{"role": "brain", "kind": "AI", "runtime": "ai.generic"}]
    nodes += [{"role": role, "kind": "IO", "middle": middle, "runtime": runtime} for role, middle, runtime in ios]
    body = {"id": package_id, "version": "1", "kind": kind, "nodes": nodes}
    if family is not None:
        body["family"] = family
    return json.dumps(body)


def connection(package_id: str = "chat-acme", family: str = "chat", middle: str = "acme",
               runtime: str = "io.chat.acme") -> str:
    return package(package_id, "connection", family, ("room", middle, runtime))


SHIPPED = [("ai.generic", "ai-generic", "nodes/ai"), ("io.chat.acme", "io-chat-acme", "nodes/io")]


def sound_tree(root: Path) -> None:
    io = root / "io"
    write(io / "Cargo.toml", members("skeleton", "io-chat-acme"))
    write(io / "skeleton/Cargo.toml", '[package]\nname = "io-skeleton"\n[dependencies]\nfluxbee-sdk.workspace = true\n')
    write(io / "io-chat-acme/Cargo.toml", node_manifest("io-chat-acme"))
    write(io / "io-chat-acme/src/main.rs", node_main())
    write(root / "base-nodes.json", base_nodes(*SHIPPED))
    write(root / "solutions/plain/1.json", package("plain", "executive", None))
    write(root / "solutions/chat-acme/1.json", connection())


def another_crate(root: Path, directory: str, manifest: str, main: str | None = None) -> None:
    """A crate more in the sound tree, named in the workspace's members."""
    write(root / "io" / directory / "Cargo.toml", manifest)
    if main is not None:
        write(root / "io" / directory / "src/main.rs", main)
    write(root / "io/Cargo.toml", members("skeleton", "io-chat-acme", directory))


NODE = "io/io-chat-acme"
BROKEN = {
    "a node without the skeleton": lambda r: write(
        r / NODE / "Cargo.toml", '[package]\nname = "io-chat-acme"\n[dependencies]\nanyhow = "1"\n'),
    "a node with sy-common": lambda r: write(
        r / NODE / "Cargo.toml", node_manifest("io-chat-acme", 'sy-common = { path = "../../sy/common" }\n')),
    "a node with fluxbee-sdk in its dev-dependencies": lambda r: write(
        r / NODE / "Cargo.toml", node_manifest("io-chat-acme", '[dev-dependencies]\nfluxbee-sdk = { path = "x" }\n')),
    "a node with sy-common renamed": lambda r: write(
        r / NODE / "Cargo.toml",
        node_manifest("io-chat-acme", 'tools = { package = "sy-common", path = "../../sy/common" }\n')),
    "a node whose main does not run the skeleton": lambda r: write(
        r / NODE / "src/main.rs", node_main(main="my_own_loop()")),
    "the skeleton with sy-common": lambda r: write(
        r / "io/skeleton/Cargo.toml",
        '[package]\nname = "io-skeleton"\n[dependencies]\nsy-common = { path = "../../sy/common" }\n'),
    "a family library with sy-common": lambda r: another_crate(
        r, "chat", '[package]\nname = "io-chat"\n[dependencies]\nsy-common = { path = "../../sy/common" }\n'),
    "a crate the workspace does not name": lambda r: (
        write(r / "io/io-chat-other/Cargo.toml", node_manifest("io-chat-other")),
        write(r / "io/io-chat-other/src/main.rs", node_main()),
    ),
    "a node named by one word": lambda r: another_crate(r, "io-chat", node_manifest("io-chat"), node_main()),
    "a node whose crate is not named as its directory": lambda r: write(
        r / NODE / "Cargo.toml", node_manifest("io-acme")),
    "a node whose contract's channel is neither its function nor its provider": lambda r: write(
        r / NODE / "src/main.rs", node_main(channel='"talk"')),
    "a node whose contract names its channel by no literal": lambda r: write(
        r / NODE / "src/main.rs", node_main(channel="CHANNEL")),
    "a library named by two words": lambda r: another_crate(
        r, "chat-common", '[package]\nname = "io-chat-common"\n'),
    "a library whose crate is not io-<directory>": lambda r: another_crate(
        r, "chat", '[package]\nname = "chat-common"\n'),
    "a channel IO runtime named by one word": lambda r: write(
        r / "base-nodes.json", base_nodes(("io.chat", "io-chat-acme", "nodes/io"))),
    "a runtime built from another node's crate": lambda r: write(
        r / "base-nodes.json", base_nodes(("io.chat.other", "io-chat-acme", "nodes/io"))),
    "a channel IO runtime built outside nodes/io": lambda r: write(
        r / "base-nodes.json", base_nodes(("io.chat.acme", "io-chat-acme", "nodes/sy"))),
    "a runtime whose crate nodes/io does not hold": lambda r: write(
        r / "base-nodes.json", base_nodes(*SHIPPED, ("io.chat.zed", "io-chat-zed", "nodes/io"))),
    "a connection package not named <function>-<provider>": lambda r: write(
        r / "solutions/chat-acme/1.json", connection(package_id="chat-other")),
    "a connection package of another family": lambda r: write(
        r / "solutions/chat-acme/1.json", connection(family="talk")),
    "a package whose IO runs a runtime named by one word": lambda r: write(
        r / "solutions/plain/1.json", package("plain", "executive", None, ("room", "acme", "io.chat"))),
    "a package whose IO's middle name part is not its provider": lambda r: write(
        r / "solutions/chat-acme/1.json", connection(middle="chat")),
}


# The tree's other sound forms: the guard passes each.
SOUND = {
    "a node whose contract's channel is its provider": lambda r: write(
        r / NODE / "src/main.rs", node_main(channel='"acme"')),
}


def check_tree(root: Path) -> list[str]:
    return check(root / "io", root / "base-nodes.json", root / "solutions")


def self_test() -> int:
    failures = []
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp) / "sound"
        sound_tree(base)
        if check_tree(base):
            failures.append(f"the sound tree fails: {check_tree(base)}")
        for label, changes in SOUND.items():
            sound = Path(tmp) / re.sub(r"[^a-z0-9]+", "-", label)
            shutil.copytree(base, sound)
            changes(sound)
            if check_tree(sound):
                failures.append(f"{label} fails: {check_tree(sound)}")
        for label, breaks in BROKEN.items():
            broken = Path(tmp) / re.sub(r"[^a-z0-9]+", "-", label)
            shutil.copytree(base, broken)
            breaks(broken)
            if not check_tree(broken):
                failures.append(f"not caught: {label}")
    for failure in failures:
        print(f"io-skeleton guard self-test: {failure}")
    if failures:
        return 1
    print(
        f"io-skeleton guard self-test: OK ({len(SOUND)} other sound trees pass, "
        f"{len(BROKEN)} broken trees caught)"
    )
    return 0


def main() -> int:
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    problems = check(IO_DIR, BASE_NODES, SOLUTIONS)
    for problem in problems:
        print(f"io-skeleton guard: {problem}")
    if problems:
        print("io-skeleton guard: FAILED. Every channel IO node is built on the IO skeleton, and named "
              "by what it does, then by its provider or technology (docs/io/io-skeleton-v1.md R1, R8).")
        return 1
    print("io-skeleton guard: OK (every channel IO node in nodes/io is built on the IO skeleton and "
          "named by R8)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
