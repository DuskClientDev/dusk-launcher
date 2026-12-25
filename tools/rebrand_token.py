#!/usr/bin/env python3
"""Safely replace a whole token in tracked text files.

Replaces only the token given by ``--from`` (case-preserving), never
substrings inside other words, so a replacement cannot corrupt words that
merely contain the source token.

Dry-run by default. Pass --apply to write changes.
"""

from __future__ import annotations

import argparse
import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
SKIP_SUFFIXES = {
    ".png", ".jpg", ".jpeg", ".gif", ".ico", ".icns", ".zip", ".jar", ".nbt",
    ".bin", ".wasm", ".ttf", ".otf", ".woff", ".woff2", ".so", ".dylib",
    ".dll", ".exe", ".webp", ".mp3", ".ogg",
}


def token_pattern(token: str) -> re.Pattern[str]:
    return re.compile(
        rf"(?<![A-Za-z0-9_])({re.escape(token)})(?![A-Za-z0-9_])",
        re.IGNORECASE,
    )


def replacement(source: str, target: str):
    def repl(match: re.Match[str]) -> str:
        original = match.group(1)
        if original.isupper():
            return target.upper()
        if original[:1].isupper():
            return target.capitalize()
        return target.lower()

    return repl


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
    ap = argparse.ArgumentParser()
    ap.add_argument("--from", dest="source", required=True, help="token to replace")
    ap.add_argument("--to", dest="target", required=True, help="replacement token")
    ap.add_argument("--apply", action="store_true", help="write changes (default: dry-run)")
    args = ap.parse_args()

    pattern = token_pattern(args.source)
    repl = replacement(args.source, args.target)
    changed = 0
    replacements = 0
    for rel in tracked_files():
        path = ROOT / rel
        if not is_text(path):
            continue
        text = path.read_text(encoding="utf-8")
        new, n = pattern.subn(repl, text)
        if n:
            changed += 1
            replacements += n
            print(f"{'edit' if args.apply else 'would edit'} {rel} ({n})")
            if args.apply:
                path.write_text(new, encoding="utf-8", newline="")

    mode = "applied" if args.apply else "dry-run"
    print(f"{mode}: {changed} files, {replacements} replacements")
    if not args.apply:
        print("Re-run with --apply to write changes.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
