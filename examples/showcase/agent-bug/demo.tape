# fastC showcase: an agent-written frame parser with a u32 overflow bug.
#
# Render from the repository root (needs vhs, z3 and cc on PATH, and
# `cargo build --release -p fastc`):
#
#   vhs examples/showcase/agent-bug/demo.tape
#
# Writes examples/showcase/agent-bug/demo.gif. About 60 seconds:
#   1. the function and its contracts; the happy-path test passes
#   2. fastc prove at V3: the overflow check of offset + len, with the input
#   3. the same input crashes the C version
#   4. the fix; fastc prove: proven; V3 build passes

Output examples/showcase/agent-bug/demo.gif

Set FontSize 15
Set Width 1400
Set Height 760
Set Theme "Catppuccin Mocha"
Set PlaybackSpeed 1.0
Set TypingSpeed 45ms

# ---- Setup (hidden): a scratch copy, a fresh cache, fastc on PATH ----
Hide
Type "export FASTC_REPO=$PWD PATH=$PWD/target/release:$PATH NO_COLOR=1"
Enter
Type "export XDG_CACHE_HOME=$(mktemp -d) && D=$PWD/examples/showcase/agent-bug && cd $(mktemp -d)"
Enter
Type "cp $D/before.fc $D/after.fc $D/bug.c $D/test.sh . && cc -std=c11 -o bug bug.c"
Enter
Type `mkdir -p frame/src && cp after.fc frame/src/main.fc && printf '[package]\nname = "frame"\nversion = "0.1.0"\n' > frame/fastc.toml`
Enter
Type "PS1='$ ' && clear"
Enter
Show

# ==== 1. The function an agent wrote, and its happy-path test ====
Type "sed -n 8,18p before.fc"
Enter
Sleep 5s

Type "./test.sh before.fc"
Enter
Sleep 3s

# ==== 2. The prover disagrees ====
Type "fastc prove before.fc --function payload_end --level V3"
Enter
Sleep 7s

# ==== 3. The same input against the C version ====
Type "./bug 65535 1 4294967295"
Enter
Sleep 4s

Type "clear"
Enter

# ==== 4. Fix, prove, build at V3 ====
Type "diff before.fc after.fc"
Enter
Sleep 4s

Type "fastc prove after.fc --function payload_end"
Enter
Sleep 5s

Type "cd frame && fastc build --level V3 --cc 2>&1 | grep -E 'Contracts|complete'"
Enter
Sleep 5s
