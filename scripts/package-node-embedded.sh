#!/usr/bin/env bash
set -euo pipefail

repo="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="${1:-$repo/dist}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

cd "$repo"
case "$(node -p 'process.platform + "-" + process.arch')" in
  darwin-arm64) library=libbowero_node_embedded.dylib ;;
  linux-x64) library=libbowero_node_embedded.so ;;
  *) echo "Unsupported embedded Node.js build target" >&2; exit 1 ;;
esac
profile="${BOWERO_CARGO_PROFILE:-release}"
cargo build --locked -p bowero-node-embedded --profile "$profile" --target-dir "$repo/target"
if [ "$profile" = dev ]; then profile=debug; fi
cp "$repo/target/$profile/$library" "$stage/bowero.node"
cp LICENSE "$stage/LICENSE"
node - "$stage" <<'JS'
const fs = require("node:fs");
const path = require("node:path");
const { version } = require("./sdks/node/package.json");
const packageInfo = {
  name: `@bowero/embedded-${process.platform}-${process.arch}`,
  version,
  os: [process.platform],
  cpu: [process.arch],
  main: "bowero.node",
  files: ["bowero.node", "LICENSE"],
  license: "MIT",
  publishConfig: { access: "public" },
};
if (process.platform === "linux") packageInfo.libc = ["glibc"];
fs.writeFileSync(path.join(process.argv[2], "package.json"), JSON.stringify(packageInfo));
JS
(cd "$stage" && npm pack --pack-destination "$out")
