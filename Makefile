.DEFAULT_GOAL := help

BOWERO_CONTROL_TOKEN ?= local-dev-token
CONTROL_ADDR ?= 127.0.0.1:7788
TEST ?=
export BOWERO_CONTROL_TOKEN

.PHONY: help build demo plugins serve status start stop test test-cli test-official fmt check

help:
	@printf '%s\n' \
	  'Bowero development commands' \
	  '' \
	  'Run' \
	  '  make build          Build CLI and official Source plugin binaries' \
	  '  make demo           Run and verify a fresh offline example' \
	  '  make plugins        Run and verify a fresh Python plugin example' \
	  '' \
	  'Debug (use a second terminal for status/start/stop)' \
	  '  make serve          Serve an offline Pipeline, initially stopped; Ctrl+C exits' \
	  '  make status         Show Pipeline status' \
	  '  make start          Start the Pipeline' \
	  '  make stop           Stop the Pipeline; keep the API server running' \
	  '' \
	  'Test' \
	  '  make test           Run all Rust tests (live services excluded)' \
	  '  make test-cli       Run CLI acceptance tests; optional TEST=<filter>' \
	  '  make test-official  Run local official Source integration tests' \
	  '' \
	  'Quality' \
	  '  make fmt            Format Rust code' \
	  '  make check          Check formatting and run Clippy' \
	  '' \
	  'Examples keep their files under .state/dev/.' \
	  'Control API defaults to 127.0.0.1:7788 with a local development token.' \
	  'Override CONTROL_ADDR and BOWERO_CONTROL_TOKEN consistently in both terminals.'

build:
	cargo build --locked -p bowero

demo:
	@set -eu; \
	mkdir -p .state/dev; \
	demo_dir="$$(mktemp -d .state/dev/offline.XXXXXX)"; \
	printf 'Example directory: %s\n' "$$demo_dir"; \
	cp examples/offline/pipeline.yaml examples/offline/input.jsonl "$$demo_dir/"; \
	cargo run --locked -p bowero -- validate "$$demo_dir/pipeline.yaml"; \
	cargo run --locked -p bowero -- run "$$demo_dir/pipeline.yaml" --once --state-dir "$$demo_dir/state"; \
	test "$$(sqlite3 "$$demo_dir/output/activity.db" 'SELECT count(*) FROM records;')" -eq 3; \
	test "$$(wc -l < "$$demo_dir/output/activity.jsonl")" -eq 3; \
	printf 'Verified: SQLite=3, JSONL=3\n'

plugins:
	@set -eu; \
	mkdir -p .state/dev; \
	demo_dir="$$(mktemp -d .state/dev/plugins.XXXXXX)"; \
	printf 'Example directory: %s\n' "$$demo_dir"; \
	cp examples/plugins/pipeline.yaml "$$demo_dir/"; \
	for role in source sink; do \
	  mkdir -p "$$demo_dir/python_$$role"; \
	  cp "examples/plugins/python_$$role/plugin.yaml" "examples/plugins/python_$$role/$$role.py" "$$demo_dir/python_$$role/"; \
	done; \
	cargo run --locked -p bowero -- run "$$demo_dir/pipeline.yaml" --once --state-dir "$$demo_dir/state"; \
	test "$$(sqlite3 "$$demo_dir/output/activity.db" 'SELECT count(*) FROM records;')" -eq 3; \
	test "$$(sqlite3 "$$demo_dir/output/plugin.db" 'SELECT count(*) FROM output;')" -eq 3; \
	printf 'Verified: built-in SQLite=3, plugin SQLite=3\n'

serve:
	@mkdir -p .state/dev/serve
	@cp examples/offline/pipeline.yaml examples/offline/input.jsonl .state/dev/serve/
	@printf 'Control API: http://%s (Pipeline initially stopped)\n' '$(CONTROL_ADDR)'
	@cargo run --locked -p bowero -- serve .state/dev/serve/pipeline.yaml --state-dir .state/dev/serve/state --listen '$(CONTROL_ADDR)' --no-start

status:
	@curl --fail-with-body --silent --show-error -H "Authorization: Bearer $$BOWERO_CONTROL_TOKEN" 'http://$(CONTROL_ADDR)/v1/status'
	@printf '\n'

start stop:
	@curl --fail-with-body --silent --show-error -X POST -H "Authorization: Bearer $$BOWERO_CONTROL_TOKEN" 'http://$(CONTROL_ADDR)/v1/pipeline/$@'
	@printf '\n'

test:
	cargo test --locked --workspace

test-cli:
	cargo test --locked -p bowero --test acceptance $(TEST) -- --nocapture

test-official:
	cargo test --locked -p bowero --test official_sources $(TEST) -- --nocapture

fmt:
	cargo fmt --all

check:
	cargo fmt --all -- --check
	cargo clippy --locked --workspace --all-targets -- -D warnings
