#!/usr/bin/env bash
# Install the standalone Pancake compiler that fastC's Pancake backend
# (`fastc build --backend pancake`, docs/backends.md) is tested against.
#
# It downloads the pinned CakeML release archive, checks its SHA-256
# against the digest GitHub published for the asset, builds it with the
# archive's own Makefile (a C compiler and make; no root), and prints the
# path of the `pancake` binary. Point FASTC_PANCAKE at it, or put its
# directory on PATH.
#
#   scripts/install-pancake.sh [DIR]     # default: ~/.local/share/fastc
#
# Supported hosts: Linux on x86-64, AArch64 and RISC-V64.
set -euo pipefail

# CakeML release v3757 (2026-12-10), commit fdca1b784d46507b099f2641e32f013a042aacc4,
# HOL4 b92a6db59ff2b41870fb3481adec0323bdb8803f. Digests from
# `gh api repos/CakeML/cakeml/releases/tags/v3757` (assets[].digest).
RELEASE=v3757
declare -A DIGESTS=(
  [x64]=b8ee3b43e2180f0f74be1138d321e6540d52d6ebf46b9a0ad0231feb4a6febe4
  [arm8]=97f08e4280b68422ec870e71561d9a4668f1461fee0f2ce939e5baad14955225
  [riscv]=72fb0f841de87483545ae0d04ee869db99415020279c7d94d5508abc5a148372
)

case "$(uname -m)" in
  x86_64 | amd64) arch=x64 ;;
  aarch64 | arm64) arch=arm8 ;;
  riscv64) arch=riscv ;;
  *)
    echo "install-pancake: no Pancake release for $(uname -m)" >&2
    exit 1
    ;;
esac

root="${1:-${HOME}/.local/share/fastc}"
dest="${root}/pancake-${RELEASE}"
bin="${dest}/pancake-${arch}/pancake"
if [ -x "${bin}" ]; then
  echo "${bin}"
  exit 0
fi

asset="pancake-${arch}.tar.gz"
url="https://github.com/CakeML/cakeml/releases/download/${RELEASE}/${asset}"
tmp="$(mktemp -d)"
trap 'rm -rf "${tmp}"' EXIT

echo "install-pancake: downloading ${url}" >&2
curl -fsSL --retry 3 -o "${tmp}/${asset}" "${url}"
got="$(sha256sum "${tmp}/${asset}" | cut -d' ' -f1)"
if [ "${got}" != "${DIGESTS[${arch}]}" ]; then
  echo "install-pancake: SHA-256 mismatch for ${asset}: got ${got}, expected ${DIGESTS[${arch}]}" >&2
  exit 1
fi

mkdir -p "${dest}"
tar -xzf "${tmp}/${asset}" -C "${dest}"
make -s -C "${dest}/pancake-${arch}" pancake >&2
"${bin}" --version >&2
echo "${bin}"
