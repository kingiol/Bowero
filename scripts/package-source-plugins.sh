#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
output_dir="${1:-dist}"
binary="${BOWERO_SOURCE_PLUGIN_BIN:-target/release/bowero-source-plugin}"
version="$("$binary" --version | awk '{ print $2 }')"
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) platform=macos-arm64; target=aarch64-apple-darwin ;;
  Linux-x86_64) platform=linux-x86_64; target=x86_64-unknown-linux-gnu ;;
  *) printf >&2 'Unsupported release target\n'; exit 1 ;;
esac

staging="$(mktemp -d)"
trap 'rm -rf -- "$staging"' EXIT
mkdir -p "$output_dir"
python3 scripts/collect-release-notices.py "$target" "$staging/THIRD_PARTY"
for fixture in examples/official/*; do
  source="${fixture##*/}"
  name="bowero-source-${source//_/-}-${version}-${platform}"
  bundle="$staging/$name"
  mkdir "$bundle"
  cp "$binary" "$bundle/bowero-source-plugin"
  cp LICENSE "$fixture/"{README.md,plugin.yaml,pipeline.yaml} "$bundle/"
  cp -R "$staging/THIRD_PARTY" "$bundle/"
  if [ "$source" = local_jsonl ]; then
    cp examples/offline/input.jsonl "$bundle/"
  elif [ "$source" = gmail ]; then
    cp examples/live/gmail_authorize.py "$bundle/"
  elif [ "$source" = google_calendar ]; then
    cp examples/live/gmail_authorize.py "$bundle/google_authorize.py"
  fi
  COPYFILE_DISABLE=1 tar --no-xattrs -C "$staging" -czf "$output_dir/$name.tar.gz" "$name"
  (cd "$output_dir" && shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256")
done
