"""Run-local transport for the complete, passing fault-injection build."""

import hashlib
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tarfile
import tempfile


def context(root, settings, jobs, timeout):
    def output(*cmd):
        return subprocess.check_output(cmd, cwd=root, text=True).strip()

    keys = ("GITHUB_SHA", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT", "GITHUB_WORKFLOW_REF",
            "GITHUB_REPOSITORY", "ImageOS", "ImageVersion", "RUNNER_OS", "RUNNER_ARCH")
    identity = {k: os.environ[k] for k in keys}
    if (not all(identity.values()) or output("git", "rev-parse", "HEAD") != identity["GITHUB_SHA"]
            or Path(os.environ["GITHUB_WORKSPACE"]) != root or output("git", "diff", "HEAD", "--name-only")):
        raise ValueError("expected clean workflow checkout at GITHUB_SHA")
    tools = {tool: output(tool, "--version") for tool in ("cargo", "gcc", "cc", "clang", "z3", "ldd")}
    tools["rustc"] = output("rustc", "-vV")
    flags = {k: v for k, v in os.environ.items()
             if k.startswith(("FASTC_", "RUST_TEST_", "INSTA_")) or k in ("CC", "RUSTFLAGS")}
    return dict(identity=identity, root=str(root), settings=settings, jobs=jobs, timeout=timeout,
                tools=tools, flags=hashlib.sha256(json.dumps(flags, sort_keys=True).encode()).hexdigest())


def files(root, bins):
    """Cargo's auto-discovered integration targets, library and binary tests."""
    expected = {"lib", "bin"} | {p.stem for p in (root / "crates/fastc/tests").glob("*.rs")}
    if len(bins) != len(expected) or {name for name, _ in bins} != expected:
        raise ValueError("incomplete or duplicate fault suites")
    profile = root / "target/faults"
    paths = [Path(path) for _, path in bins]
    if len(set(paths)) != len(paths):
        raise ValueError("duplicate Cargo executable paths")
    for (name, _), path in zip(bins, paths):
        # The stable toolchain on ubuntu-latest uses a per-unit output
        # directory. Cargo also supports the earlier flat deps layout.
        target = "fastc" if name in ("lib", "bin") else name
        unit = re.fullmatch(re.escape(target) + r"-([a-f0-9]{16})", path.name)
        if not unit or path.parent not in (
            profile / "deps",
            profile / "build/fastc" / unit[1] / "out",
        ):
            raise ValueError(f"unexpected Cargo executable for {name}: {path}")
    # env!("CARGO_BIN_EXE_fastc") is absolute, and distinct from the bin test.
    return [profile / "fastc", *paths]


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def pack(root, bundle, ctx, bins):
    paths = files(root, bins)
    manifest = json.dumps(dict(context=ctx, bins=bins, baseline="passed")).encode()
    with tempfile.TemporaryDirectory(dir=bundle.parent) as tmp:
        raw = Path(tmp) / "build.tar"
        with tarfile.open(raw, "w", dereference=True) as tar:
            info = tarfile.TarInfo("manifest.json")
            info.size = len(manifest)
            tar.addfile(info, io.BytesIO(manifest))
            for p in paths:
                if not p.is_file() or p.resolve() != p or not p.stat().st_size:
                    raise ValueError(f"invalid build output: {p}")
                tar.add(p, arcname=p.relative_to(root).as_posix(), recursive=False)
        subprocess.run(["zstd", "--long=27", "-T2", raw, "-o", bundle], check=True)
    print(f"passing baseline: {len(bins)} suites, {bundle.stat().st_size} compressed bytes")
    with open(os.environ["GITHUB_OUTPUT"], "a") as out:
        print(f"digest={digest(bundle)}", file=out)


def restore(root, bundle, ctx):
    if digest(bundle) != os.environ["FAULT_BUNDLE_SHA256"]:
        raise ValueError("fault bundle digest mismatch")
    with tempfile.TemporaryDirectory(dir=bundle.parent) as tmp:
        raw = Path(tmp) / "build.tar"
        subprocess.run(["zstd", "-d", bundle, "-o", raw], check=True)
        with tarfile.open(raw, "r:") as tar:
            members = tar.getmembers()
            if (not members or members[0].name != "manifest.json"
                    or any(not m.isfile() or m.size <= 0 for m in members)):
                raise ValueError("invalid fault bundle")
            manifest = json.load(tar.extractfile(members[0]))
            if manifest["baseline"] != "passed" or manifest["context"] != ctx:
                raise ValueError("baseline or execution context mismatch")
            bins = manifest["bins"]
            paths = files(root, bins)
            if [m.name for m in members[1:]] != [p.relative_to(root).as_posix() for p in paths]:
                raise ValueError("bundle does not match executable inventory")
            for path, member in zip(paths, members[1:]):
                if path.resolve() != path:
                    raise ValueError("unexpected linked destination")
                path.parent.mkdir(parents=True, exist_ok=True)
                with path.open("xb") as dst:
                    shutil.copyfileobj(tar.extractfile(member), dst)
                path.chmod(0o755)
    print(f"verified passing baseline: {len(bins)} suites", flush=True)
    return bins
