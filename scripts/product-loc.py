#!/usr/bin/env python3
"""Count product (non-test) Rust lines under crates/*/src.

Usage: scripts/product-loc.py [--files] [repo-root]

Excluded as test code:
  - files named tests.rs or *_tests.rs, anything under a tests/ directory,
    and the TUI test harness (harness.rs)
  - any item that directly follows a `#[cfg(test)]` attribute

Prints two numbers per crate: `lines` is every remaining line, `code` drops
blank lines and lines that hold only a comment. `--files` adds a per-file
breakdown.
"""
import sys
from pathlib import Path

TEST_FILES = {"tests.rs", "harness.rs"}


def is_test_file(path: Path) -> bool:
    return (
        path.name in TEST_FILES
        or path.name.endswith("_tests.rs")
        or "tests" in path.parts
        or "testdata" in path.parts
    )


def brace_delta(line: str) -> int:
    """Net `{`/`}` count of a line, ignoring string, char, and comment text."""
    delta, i, n = 0, 0, len(line)
    while i < n:
        c = line[i]
        if c == "/" and line[i : i + 2] == "//":
            break
        if c == '"':
            i += 1
            while i < n and line[i] != '"':
                i += 2 if line[i] == "\\" else 1
        elif c == "'" and i + 2 < n and (line[i + 2] == "'" or line[i + 1] == "\\"):
            i = line.index("'", i + 2)
        elif c == "{":
            delta += 1
        elif c == "}":
            delta -= 1
        i += 1
    return delta


def product_lines(text: str) -> list[str]:
    """Lines of `text` with every `#[cfg(test)]` item removed."""
    out, lines, i = [], text.splitlines(), 0
    while i < len(lines):
        if lines[i].strip() != "#[cfg(test)]":
            out.append(lines[i])
            i += 1
            continue
        i += 1
        depth, opened = 0, False
        while i < len(lines):
            line = lines[i]
            delta = brace_delta(line)
            opened = opened or "{" in line
            depth += delta
            i += 1
            if (opened and depth <= 0) or (not opened and line.rstrip().endswith((";", ","))):
                break
    return out


def is_code(line: str) -> bool:
    s = line.strip()
    return bool(s) and not s.startswith("//")


def main() -> None:
    args = [a for a in sys.argv[1:] if a != "--files"]
    root = Path(args[0]) if args else Path(__file__).resolve().parent.parent
    per_file = "--files" in sys.argv
    totals: dict[str, list[int]] = {}
    rows = []
    for path in sorted(root.glob("crates/*/src/**/*.rs")):
        rel = path.relative_to(root)
        if is_test_file(rel):
            continue
        kept = product_lines(path.read_text())
        lines, code = len(kept), sum(map(is_code, kept))
        crate = rel.parts[1]
        t = totals.setdefault(crate, [0, 0])
        t[0] += lines
        t[1] += code
        rows.append((lines, code, str(rel)))
    if per_file:
        for lines, code, rel in sorted(rows, reverse=True):
            print(f"{lines:7d} {code:7d}  {rel}")
        print()
    print(f"{'crate':12s} {'lines':>7s} {'code':>7s}")
    for crate, (lines, code) in totals.items():
        print(f"{crate:12s} {lines:7d} {code:7d}")
    print(f"{'total':12s} {sum(t[0] for t in totals.values()):7d} {sum(t[1] for t in totals.values()):7d}")


if __name__ == "__main__":
    main()
