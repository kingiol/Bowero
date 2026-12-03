#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
output_dir="${1:-dist}"
binary="${BOWERO_RELEASE_BIN:-target/release/bowero}"
version="$("$binary" --version | awk '{ print $2 }')"
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) platform=macos-arm64; target=aarch64-apple-darwin ;;
  Linux-x86_64) platform=linux-x86_64; target=x86_64-unknown-linux-gnu ;;
  *) printf >&2 'Unsupported release target\n'; exit 1 ;;
esac
name="bowero-${version}-${platform}"

staging="$(mktemp -d)"
trap 'rm -rf -- "$staging"' EXIT
bundle="$staging/$name"
mkdir -p "$bundle/examples/"{offline,live/feishu,plugins/python_source,plugins/python_sink,plugins/go_source,server} "$output_dir"
cp "$binary" "$bundle/bowero"
cp LICENSE QUICKSTART.md "$bundle/"
cp examples/offline/{pipeline.yaml,input.jsonl} "$bundle/examples/offline/"
cp examples/live/feishu/{README.md,pipeline.yaml,relay.mjs} "$bundle/examples/live/feishu/"
cp examples/plugins/pipeline.yaml "$bundle/examples/plugins/"
cp examples/plugins/go_source/{README.md,go.mod,main.go,plugin.yaml,pipeline.yaml} "$bundle/examples/plugins/go_source/"
cp examples/server/{README.md,go.mod,main.go} "$bundle/examples/server/"
for role in source sink; do
  plugin="examples/plugins/python_$role"
  cp -p "$plugin/plugin.yaml" "$plugin/$role.py" "$bundle/$plugin/"
done
python3 scripts/collect-release-notices.py "$target" "$bundle/THIRD_PARTY"
COPYFILE_DISABLE=1 tar --no-xattrs -C "$staging" -czf "$output_dir/$name.tar.gz" "$name"
(cd "$output_dir" && shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256")
