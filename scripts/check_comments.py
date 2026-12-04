#!/usr/bin/env python3
"""Check tracked source against the reviewed per-file comment counts."""

import argparse
from collections import Counter
import io
import json
from pathlib import Path
import re
import subprocess
import tokenize

from check_file_size import skip_reason

ROOT = Path(__file__).resolve().parents[1]
BASELINE = ROOT / "scripts/comment_baseline.json"
C_STYLE = {".c", ".cpp", ".h", ".hpp", ".js", ".jsx", ".ts", ".tsx",
           ".kt", ".kts", ".rs", ".swift", ".css"}
MARKUP = {".html", ".xml", ".plist", ".xcprivacy"}
HASH_STYLE = {".sh", ".toml", ".yaml", ".yml", ".properties"}
SKIP_DIRS = {"fixtures", "gen", "migration", "migrations"}
DIRECTIVE = re.compile(
    r"^(?:eslint(?:-\w+)*|prettier-ignore(?:-\w+)?|biome-ignore(?:-\w+)?|"
    r"@ts-(?:expect-error|ignore|check|nocheck)|nolint(?:nextline|begin|end)?|"
    r"noqa|stylelint-(?:disable|enable)(?:-\w+)?|@vite-ignore|"
    r"@jsx(?:ImportSource|Frag|Runtime)?|type:\s*ignore|fmt:\s*(?:off|on|skip)|"
    r"shellcheck|pragma)(?![\w-])", re.IGNORECASE,
)
LICENCE = re.compile(r"^(?:SPDX-(?:License-Identifier|FileCopyrightText):|Copyright\b|"
                     r"(?:MIT|Apache|BSD) Licen[cs]e\b|Licensed under\b)", re.IGNORECASE)


def git_files():
    output = subprocess.check_output(["git", "ls-files", "-z", "--cached"], cwd=ROOT)
    return sorted(set(filter(None, output.decode().split("\0"))))


def source_kind(path):
    if SKIP_DIRS.intersection(path.parts[:-1]) or path.stem in {"fixtures", "migration"}:
        return None
    if path.suffix == ".py":
        return "python"
    if path.suffix in C_STYLE:
        return path.suffix
    if path.suffix in MARKUP:
        return "markup"
    if path.suffix in HASH_STYLE or path.name in {"CMakeLists.txt", "pre-commit"}:
        return "hash"
    if path.suffix == ".nsi":
        return "nsis"
    return None


def tokens(source, kind):
    if kind == "python":
        for token in tokenize.generate_tokens(io.StringIO(source).readline):
            if token.type == tokenize.COMMENT:
                yield token.start[0], token.end[0], token.string
        return

    if kind == "markup":
        pattern = r"<!\[CDATA\[[\s\S]*?\]\]>|(?P<comment><!--[\s\S]*?-->)"
    else:
        strings = [r'"(?:\\[\s\S]|[^"\\])*"', r"'(?:\\[\s\S]|[^'\\\n])*'"]
        if kind == ".rs":
            strings[1] = r"'(?:\\(?:u\{[\da-fA-F_]+\}|x[\da-fA-F]{2}|[^\n])|[^'\\\n])'"
            strings.insert(0, r'(?:b|c)?r(?P<hashes>\#*)"[\s\S]*?"(?P=hashes)')
        if kind == ".swift":
            strings.insert(0, r'(?P<hashes>#+)(?P<quote>"""|")[\s\S]*?(?P=quote)(?P=hashes)')
        if kind in {".kt", ".kts", ".swift", "hash"}:
            strings.insert(0, r'"""[\s\S]*?"""')
        if kind in {".js", ".jsx", ".ts", ".tsx", "hash"}:
            strings.insert(0, r'`(?:\\[\s\S]|[^`\\])*`')
        if kind in {".js", ".jsx", ".ts", ".tsx"}:
            strings.append(r"(?<=[=(,:!])(?:[ \t]*)/(?![/*])(?:\\.|\[(?:\\.|[^\]\\\n])*\]|[^/\\[\n])+/[a-z]*")
        markers = {
            "hash": r"(?<![\w${\\])#[^\n]*",
            "nsis": r"[;#][^\n]*|/\*",
            ".css": r"/\*",
        }
        if kind == "nsis":
            strings.insert(0, r"\{\{[^\n]*?\}\}")
        marker = markers.get(kind, r"//[^\n]*|/\*")
        pattern = "|".join([*strings, f"(?P<comment>{marker})"])
    matcher = re.compile(pattern)
    cursor = 0
    line = 1
    while match := matcher.search(source, cursor):
        start, end = match.span()
        if match.group("comment") == "/*":
            depth = 1
            for delimiter in re.compile(r"/\*|\*/").finditer(source, end):
                if delimiter[0] == "/*":
                    if kind in {".rs", ".kt", ".kts", ".swift"}:
                        depth += 1
                else:
                    depth -= 1
                if depth == 0:
                    end = delimiter.end()
                    break
            else:
                end = len(source)
        line += source.count("\n", cursor, start)
        end_line = line + source.count("\n", start, end)
        if match.group("comment") is not None:
            yield line, end_line, source[start:end]
        line = end_line
        cursor = end


def comment_body(comment):
    return comment.removesuffix("-->").removesuffix("*/").lstrip("/!*#;<- \t").strip()


def inventory():
    for name in git_files():
        path = ROOT / name
        kind = source_kind(Path(name))
        if not kind or not path.is_file() or path.is_symlink():
            continue
        data = path.read_bytes()
        if skip_reason(name, data[:8192]):
            continue
        source = data.decode("utf-8").replace("\r\n", "\n")
        script_metadata = False
        licence_end = 0
        for line, end_line, comment in tokens(source, kind):
            if kind == "python" and comment == "# /// script":
                script_metadata = True
                continue
            if script_metadata:
                script_metadata = comment != "# ///"
                continue
            if comment.startswith(("/// <reference ", "//# sourceMappingURL=")):
                continue
            body = comment_body(comment)
            if (line <= 10 and LICENCE.match(body)) or (licence_end and line == licence_end + 1):
                licence_end = end_line
                continue
            if line == end_line and re.fullmatch(r"ADR-\d{4}", body):
                continue
            if (line == 1 and comment.startswith("#!")) or DIRECTIVE.match(body):
                continue
            yield name, comment


def counts():
    return dict(sorted(Counter(entry[0] for entry in inventory()).items()))


def check():
    expected = json.loads(BASELINE.read_text(encoding="utf-8"))
    actual = counts()
    failures = []
    for name in sorted(expected.keys() | actual.keys()):
        old, new = expected.get(name, 0), actual.get(name, 0)
        if old != new:
            failures.append(f"{name}: baseline {old}, found {new}")
    return failures


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--counts", action="store_true", help="print current counts for review")
    args = parser.parse_args()
    if args.counts:
        print(json.dumps(counts(), indent=2))
        return 0
    failures = check()
    if failures:
        print("\n".join(failures))
        print("Remove redundant comments and update reviewed counts in scripts/comment_baseline.json.")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
