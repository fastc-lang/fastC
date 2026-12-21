#!/usr/bin/env bash
# Runtime of the Pancake backend against the C backend compiled with
# gcc -O2, on integer programs in the verified core (docs/backends.md).
#
#   benchmarks/pancake/run.sh [RUNS]     # default 5; best of RUNS
#
# Needs a built `fastc` (FASTC, default target/release/fastc), the
# `pancake` compiler (FASTC_PANCAKE, or on PATH; see
# scripts/install-pancake.sh) and gcc. Both builds keep every fastC check
# (overflow, division, shift and contract checks): the C backend in C,
# the Pancake backend in Pancake. Each program's output must match.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "${here}/../.." && pwd)"
fastc="${FASTC:-${root}/target/release/fastc}"
pancake="${FASTC_PANCAKE:-$(command -v pancake || true)}"
runs="${1:-5}"
if [ ! -x "${fastc}" ] || [ -z "${pancake}" ]; then
  echo "need fastc (${fastc}) and pancake (FASTC_PANCAKE or PATH)" >&2
  exit 1
fi
out="$(mktemp -d)"
trap 'rm -rf "${out}"' EXIT

# Best wall-clock time of `runs` runs of "$@", in milliseconds.
best_ms() {
  local best=""
  for _ in $(seq "${runs}"); do
    local t0 t1 ms
    t0=$(date +%s%N)
    "$@" > /dev/null
    t1=$(date +%s%N)
    ms=$(( (t1 - t0) / 1000000 ))
    if [ -z "${best}" ] || [ "${ms}" -lt "${best}" ]; then best="${ms}"; fi
  done
  echo "${best}"
}

echo "| program | C backend, gcc -O2 (ms) | Pancake backend (ms) | Pancake / C |"
echo "|---|---:|---:|---:|"
for src in "${here}"/*.fc; do
  b="$(basename "${src}" .fc)"
  "${fastc}" compile "${src}" -o "${out}/${b}.c" > /dev/null
  gcc -std=c11 -O2 -w "${out}/${b}.c" -o "${out}/${b}_c" -lm
  "${fastc}" compile --emit pancake "${src}" -o "${out}/${b}.pnk" > /dev/null
  "${pancake}" --no_warn < "${out}/${b}.pnk" > "${out}/${b}.S"
  gcc -O2 -w "${out}/${b}.S" "${out}/${b}_ffi.c" -I "${out}" -o "${out}/${b}_pnk"
  if [ "$("${out}/${b}_c")" != "$("${out}/${b}_pnk")" ]; then
    echo "${b}: the backends' outputs differ" >&2
    exit 1
  fi
  c=$(best_ms "${out}/${b}_c")
  p=$(best_ms "${out}/${b}_pnk")
  ratio=$(awk -v p="${p}" -v c="${c}" 'BEGIN { if (c == 0) c = 1; printf "%.1fx", p / c }')
  echo "| ${b} | ${c} | ${p} | ${ratio} |"
done
