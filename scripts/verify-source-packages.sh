#!/usr/bin/env bash
set -euo pipefail

runtime_archive="${1:?Pass the Runtime archive}"
embedded="${2:?Pass the prebuilt Embedded example}"
directory="$(cd "$(dirname "$runtime_archive")" && pwd)"
runtime_name="$(basename "$runtime_archive" .tar.gz)"
suffix="${runtime_name#bowero-}"
smoke="$(mktemp -d)"
trap 'rm -rf -- "$smoke"' EXIT

packages=("$directory/"bowero-source-*"-$suffix.tar.gz")
test "${#packages[@]}" -eq 17

extract_verified() {
  local archive="$(basename "$1")"
  (cd "$directory" && shasum -a 256 -c "$archive.sha256")
  tar -xzf "$1" -C "$smoke"
}

extract_verified "$directory/$runtime_name.tar.gz"
runtime="$smoke/$runtime_name/bowero"
version="$("$runtime" --version | awk '{ print $2 }')"
test "${suffix#"$version"-}" != "$suffix"

# Validate templates without contacting services or using live credentials.
export BOWERO_GMAIL_ACCOUNT=fixture@example.com
export BOWERO_GITLAB_TOKEN=fixture-gitlab-token
export BOWERO_DISCORD_BOT_TOKEN=fixture-bot-token
export BOWERO_IMAP_PASSWORD=fixture-password
export BOWERO_MYSQL_CONNECTION='mysql://fixture:fixture@127.0.0.1/fixture'
export BOWERO_REDIS_URL='redis://127.0.0.1:6379/fixture'
export BOWERO_SLACK_TOKEN=fixture-slack-token
export BOWERO_WEBHOOK_TOKEN=fixture-token
export BOWERO_TELEGRAM_BOT_TOKEN=123:fixture-token
export BOWERO_POSTGRES_CONNECTION='postgresql://fixture@127.0.0.1/fixture'
export BOWERO_S3_ACCESS_KEY=fixture-access-key
export BOWERO_S3_SECRET_KEY=fixture-secret-key

for archive in "${packages[@]}"; do
  extract_verified "$archive"
  plugin="$smoke/$(basename "$archive" .tar.gz)"
  test -s "$plugin/LICENSE"
  test -s "$plugin/THIRD_PARTY/INDEX.txt"
  test -s "$plugin/README.md"
  test "$("$plugin/bowero-source-plugin" --version | awk '{ print $2 }')" = "$version"
  if [ "$plugin" = "$smoke/bowero-source-gmail-$suffix" ]; then
    (umask 077; printf '%s\n' '{"client_id":"fixture","client_secret":"fixture","refresh_token":"fixture"}' > "$plugin/gmail.credentials.json")
  elif [ "$plugin" = "$smoke/bowero-source-google-calendar-$suffix" ]; then
    test -s "$plugin/google_authorize.py"
    (umask 077; printf '%s\n' '{"client_id":"fixture","client_secret":"fixture","refresh_token":"fixture"}' > "$plugin/calendar.credentials.json")
  fi
  "$runtime" validate "$plugin/pipeline.yaml"
done

jsonl="$smoke/bowero-source-local-jsonl-$suffix"
embedded_plugin="$smoke/embedded-jsonl"
cp -R "$jsonl" "$embedded_plugin"
"$runtime" run "$jsonl/pipeline.yaml" --once --state-dir "$smoke/state"
"$embedded" "$embedded_plugin/pipeline.yaml" --once --state-dir "$smoke/embedded-state"
"$embedded" "$jsonl/pipeline.yaml" --once --state-dir "$smoke/state"
python3 - "$jsonl/output" "$embedded_plugin/output" <<'PYTHON'
import json
import sqlite3
import sys
from pathlib import Path


def output_records(directory):
    with sqlite3.connect(directory / "activity.db") as db:
        records = [json.loads(row[0]) for row in db.execute("SELECT record_json FROM records ORDER BY id")]
    with (directory / "activity.jsonl").open(encoding="utf-8") as output:
        lines = sorted((json.loads(line) for line in output), key=lambda record: record["id"])
    assert len(records) == len(lines) == 3
    assert records == lines
    for record in records:
        del record["ingested_at"]
    return records


assert output_records(Path(sys.argv[1])) == output_records(Path(sys.argv[2]))
PYTHON
