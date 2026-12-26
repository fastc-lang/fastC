"""Compile each machine's transition matrix and compare it to interpreted traces."""
import argparse
from pathlib import Path
import shutil
import subprocess
import tempfile

from machine import Machine


def conformance(machine):
    yield from machine.fastc()
    parents = machine.paths()
    indices = {s: i for i, s in enumerate(machine.states)}
    # Share the predecessor tree instead of spelling out the full trace
    # for each cell. Every check still starts from a fresh initial state.
    for state, parent in parents.items():
        yield f"fn reach_{indices[state]}(current: mref(MachineState)) -> bool {{"
        if parent is not None:
            previous, event = parent
            yield f"    if (!reach_{indices[previous]}(current)) {{ return false; }}"
            yield f"    if (is_some(machine_step(current, MachineEvent_Tag{event}))) {{ return false; }}"
        yield f"    return deref(current) == MachineState_Tag{state};"
        yield "}"
    checks = []
    for state in machine.states:
        prefix = machine.path(parents, state)
        for event in machine.events:
            row = machine.replay(prefix + [event])[-1]
            name = f"check_pair_{len(checks)}"
            checks.append(name)
            yield f"fn {name}() -> bool {{"
            yield "    let current: MachineState = machine_initial();"
            yield f"    if (!reach_{indices[state]}(addrm(current))) {{ return false; }}"
            tag = "MachineEvent_Tag" + row["event"]
            yield f"    let r: opt(MachineEvent) = machine_step(addrm(current), {tag});"
            if row["accepted"]:
                yield "    if (is_some(r)) { return false; }"
            else:
                yield "    if let rejected = unwrap_checked(r) {"
                yield f"        if (rejected != {tag}) {{ return false; }}"
                yield "    } else { return false; }"
            yield f"    return current == MachineState_Tag{row['state']};"
            yield "}"
    level = 0
    while len(checks) > 16:
        groups = []
        for i in range(0, len(checks), 16):
            group = f"check_group_{level}_{i}"
            groups.append(group)
            yield f"fn {group}() -> bool {{"
            for name in checks[i:i + 16]:
                yield f"    if (!{name}()) {{ return false; }}"
            yield "    return true;"
            yield "}"
        checks = groups
        level += 1
    yield "fn main() -> i32 {"
    for name in checks:
        yield f"    if (!{name}()) {{ return 1; }}"
    yield "    return 0;"
    yield "}"


def executable(command):
    """Resolve PATH names and relative paths before changing directory."""
    found = shutil.which(command)
    if found is None:
        raise FileNotFoundError(f"compiler not found: {command}")
    return str(Path(found).absolute())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("file", type=Path)
    parser.add_argument("--fastc", default="fastc")
    parser.add_argument("--cc", default="cc")
    args = parser.parse_args()
    fastc, cc = executable(args.fastc), executable(args.cc)
    m = Machine(args.file.read_text(encoding="utf-8"))
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "main.fc").write_text("\n".join(conformance(m)) + "\n", encoding="utf-8")
        subprocess.run([fastc, "compile", "--level", "V3", "main.fc", "-o", "main.c"],
                       cwd=root, check=True)
        if Path(args.cc).stem.lower() in {"cl", "clang-cl"}:
            cc_args = ["/nologo", "/std:c11", "main.c", "/Fecheck.exe"]
        else:
            cc_args = ["-std=c11", "main.c", "-o", "check.exe"]
        subprocess.run([cc, *cc_args], cwd=root, check=True)
        subprocess.run([str(root / "check.exe")], cwd=root, check=True, timeout=30)
    print(f"{len(m.table)} pairs matched: {m.digest}")


if __name__ == "__main__":
    main()
