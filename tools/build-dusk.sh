#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT/launcher"

echo "==> Building Dusk launcher (release)"
DUSK_MSA_CLIENT_ID="${DUSK_MSA_CLIENT_ID:-}" cargo build --release --bin dusk

OUT="$ROOT/dist/dusk"
mkdir -p "$OUT"
cp -f target/release/dusk "$OUT/dusk"
chmod +x "$OUT/dusk"

echo "==> Built: $OUT/dusk"
ls -lh "$OUT/dusk"
