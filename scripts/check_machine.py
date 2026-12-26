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
    checks = []
    for state in machine.states:
        prefix = machine.path(parents, state)
        for event in machine.events:
            trace = machine.replay(prefix + [event])
            name = f"check_pair_{len(checks)}"
            checks.append(name)
            yield f"fn {name}() -> bool {{"
            yield "    let current: MachineState = machine_initial();"
            yield f"    if (current != MachineState_Tag{machine.initial}) {{ return false; }}"
            for i, row in enumerate(trace):
                tag = "MachineEvent_Tag" + row["event"]
                yield f"    let r{i}: opt(MachineEvent) = machine_step(addrm(current), {tag});"
                if row["accepted"]:
                    yield f"    if (is_some(r{i})) {{ return false; }}"
                else:
                    yield f"    if let rejected{i} = unwrap_checked(r{i}) {{"
                    yield f"        if (rejected{i} != {tag}) {{ return false; }}"
                    yield "    } else { return false; }"
                yield f"    if (current != MachineState_Tag{row['state']}) {{ return false; }}"
            yield "    return true;"
            yield "}"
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
        subprocess.run([fastc, "compile", "main.fc", "-o", "main.c"], cwd=root, check=True)
        if Path(args.cc).stem.lower() in {"cl", "clang-cl"}:
            cc_args = ["/nologo", "/std:c11", "main.c", "/Fecheck.exe"]
        else:
            cc_args = ["-std=c11", "main.c", "-o", "check.exe"]
        subprocess.run([cc, *cc_args], cwd=root, check=True)
        subprocess.run([str(root / "check.exe")], cwd=root, check=True, timeout=30)
    print(f"{len(m.table)} pairs matched: {m.digest}")


if __name__ == "__main__":
    main()
