#!/usr/bin/env bash
# Local quality gate mirroring CI (.github/workflows/ci.yml).
# Run this before requesting review (see docs/CAPABILITY_PLAN.md §4.3).
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

step() { printf '\n==> %s\n' "$1"; }

step "cargo fmt --check"
cargo fmt --check

step "cargo clippy (locked, all targets, -D warnings)"
cargo clippy --locked --all-targets -- -D warnings

step "cargo test (locked, all targets)"
cargo test --locked --all-targets

if command -v python3 >/dev/null 2>&1; then
  step "Web API self-check tests"
  if ! out="$(python3 website/backend/test_server.py 2>&1)"; then
    printf '%s\n' "$out" | tail -n 30
    echo "Web API self-check tests FAILED." >&2
    exit 1
  fi
  printf '%s\n' "$out" | tail -n 1

  step "Python syntax check"
  python3 -m py_compile scripts/review_metrics.py website/backend/server.py website/backend/test_server.py
else
  echo "python3 not found - skipping Python checks" >&2
fi

if command -v node >/dev/null 2>&1; then
  step "JavaScript syntax check"
  for f in website/app.js website/auth.js website/plugins.js website/site.js website/theme.js; do
    node --check "$f"
  done
else
  echo "node not found - skipping JS syntax check" >&2
fi

step "Shell syntax check"
bash -n install.sh website/deploy-vps.sh

printf '\nAll local quality gates passed.\n'
