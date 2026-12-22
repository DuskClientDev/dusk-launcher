#!/usr/bin/env python3
"""Guard against Horizon->Dusk rebrand corruption.

Fails if tracked source contains the known bad token "dusktal" (a corrupted
substring of "horizontal"), and fails if core Dusk branding strings disappear.
"""

from __future__ import annotations

import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
SKIP_SUFFIXES = {
    ".png", ".jpg", ".jpeg", ".gif", ".ico", ".icns", ".zip", ".jar", ".nbt",
    ".bin", ".wasm", ".ttf", ".otf", ".woff", ".woff2", ".so", ".dylib",
    ".dll", ".exe", ".webp", ".mp3", ".ogg",
}

REQUIRED = {
    "crates/dusk-client/src/game/interface/debug_lines.rs": [
        "Dusk GPU",
        "Dusk passes",
        "Dusk pass detail",
        "/dusk)",
    ],
}


def tracked_files() -> list[str]:
    out = subprocess.check_output(["git", "ls-files"], cwd=ROOT, text=True)
    return [line for line in out.splitlines() if line]


def is_text(path: pathlib.Path) -> bool:
    if path.suffix.lower() in SKIP_SUFFIXES:
        return False
    try:
        data = path.read_bytes()
    except OSError:
        return False
    if b"\x00" in data:
        return False
    try:
        data.decode("utf-8")
    except UnicodeDecodeError:
        return False
    return True


def main() -> int:
    errors: list[str] = []

    for rel in tracked_files():
        path = ROOT / rel
        if not is_text(path):
            continue
        text = path.read_text(encoding="utf-8", errors="ignore")
        lower = text.lower()
        if "dusktal" in lower:
            for i, line in enumerate(text.splitlines(), 1):
                if "dusktal" in line.lower():
                    errors.append(f"{rel}:{i}: contains corrupted token 'dusktal': {line.strip()[:160]}")
                    break

    for rel, needles in REQUIRED.items():
        path = ROOT / rel
        if not path.exists():
            errors.append(f"{rel}: required branding file missing")
            continue
        text = path.read_text(encoding="utf-8", errors="ignore")
        for needle in needles:
            if needle not in text:
                errors.append(f"{rel}: missing required Dusk branding string {needle!r}")

    if errors:
        print("branding check failed:", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print("branding check ok")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
