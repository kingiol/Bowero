#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
cd "$repo"

export BOWERO_FIXTURES="$repo/examples"
export BOWERO_CARGO_PROFILE="${BOWERO_CARGO_PROFILE:-dev}"
python="${BOWERO_PYTHON:-python3}"
"$python" -m venv "$scratch/venv"
"$scratch/venv/bin/python" -m pip install 'maturin>=1.9,<2'
"$scratch/venv/bin/maturin" build --locked --profile "$BOWERO_CARGO_PROFILE" \
  --manifest-path sdks/python/native/Cargo.toml \
  --interpreter "$scratch/venv/bin/python" --out "$scratch"
"$scratch/venv/bin/python" -m pip install --no-index --find-links "$scratch" bowero-sdk
"$scratch/venv/bin/python" -I sdks/python/tests/embedded_integration.py

mkdir "$scratch/node"
scripts/package-node-embedded.sh "$scratch/node"
npm pack ./sdks/node --pack-destination "$scratch/node"
cp sdks/node/embedded.integration.mjs "$scratch/node"
node scripts/install-node-sdk-candidate.mjs "$scratch/node"
(cd "$scratch/node" && node --test embedded.integration.mjs)

mkdir "$scratch/go-module"
cp -R sdks/go/. "$scratch/go-module"
cp LICENSE "$scratch/go-module/LICENSE"
scripts/package-go-embedded.sh "$scratch"
tar -xzf "$scratch"/bowero-go-embedded-*.tar.gz -C "$scratch/go-module"
"$python" scripts/verify-go-embedded-install.py "$scratch/go-module" "$scratch/go-install"

if [ "$#" -gt 0 ]; then
  mkdir -p "$1"
  cp "$scratch"/bowero_sdk-*.whl "$scratch"/node/*.tgz "$scratch"/bowero-go-embedded-*.tar.gz "$1/"
fi
