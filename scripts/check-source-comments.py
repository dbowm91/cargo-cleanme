#!/usr/bin/env python3
"""Keep the source out of the planning record.

A comment in `src/` should say what the code does, what invariant it
protects, or how it fails. It should not say which ticket introduced it.

The repository has been bitten by the ticket form three times. The 2026-10-19
documentation pass, the 2026-10-25 citation re-derivation, and the 2026-11-22
comment polish each preserved the identifiers they were not asked to remove.
The pattern is the repository's own: a defect that is measured by counting
one thing is only removed when a gate counts that thing. Nothing counted the
identifiers in comments, so nothing removed them.

This gate counts them. It scans the comments in `src/` for a numbered plan,
corrective, or ADR identifier and fails when it finds one.

What it matches, and only this:

  `C001` through `C099`   a corrective plan
  `M003` through `M099`, optionally followed by a single letter
                          a milestone plan, such as `M006F` or `M011B`
  `ADR 001` through `ADR 099`
                          a decision record
  `L-1` through `L-99`,        a section label from a lettering scheme
  `H-1` through `H-99`,        that no document in this repository defines. It
  `M-1` through `M-99`        is the same rot as a ticket: a reader who
                          follows it finds nothing, and the comment says
                          nothing on its own without it.
  `F1:` through `F99:`        a finding label in the same position. The
                          colon is required, so an ordinary `F4` key name
                          is not a match.

The same labels **without** the hyphen: `L7`, `H3`, `O2`, `M5`, and
the joined forms `H3/O1` and `M5/M9`. The hyphenated spelling is only
one of the two the repository used, and the 2026-12-08 removal pass took
the hyphenated one and left these behind, so a reader who follows `(L7)`
still finds nothing. `F` keeps its colon requirement, because `F4` is a
key name.

What it deliberately does not match:

  - The bare word "plan". `src/update.rs` legitimately uses `UpdatePlan`
    and an "install plan".
  - Identifiers in code rather than in a comment. The two test environment
    variables that carried a plan identifier were renamed rather than
    exempted.
  - Identifiers inside a string literal in *code*. Only comments are
    scanned. A quoted span inside a comment is part of the comment, so an
    identifier inside quotation marks is still reported: exempting it would
    let a planning label hide inside quotes.
  - A three-digit number that is not a plan. The pattern requires the exact
    letter prefix, and a word boundary on both sides, so a hexadecimal
    constant such as `0xC003` is not a match.

Usage:
    python3 scripts/check-source-comments.py
    python3 scripts/check-source-comments.py --self-test
"""
from __future__ import annotations

import argparse
import os
import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SRC = REPO / "src"

# The trees this gate reads. `src/` is the crate's own source; `examples/`
# and `xtask/` are Rust too and are read with the same scanner. The package
# manifest is read with the hash-comment scanner below.
RUST_ROOTS = [REPO / "src", REPO / "examples", REPO / "xtask"]
HASH_COMMENT_FILES = [REPO / "Cargo.toml"]

IDENTIFIER = re.compile(
    r"(?<![0-9A-Za-z_])"
    r"(?:C[0-9]{3}|M[0-9]{3}[A-F]?|ADR[ ]+[0-9]{3}|[LHM]-[0-9]{1,3}|F[0-9]{1,2}:)"
    r"(?![0-9A-Za-z_])"
)

# The un-hyphenated spelling of the same section labels: `L7`, `H3`, `O2`,
# `M5`, and the joined forms `H3/O1` and `M5/M9`. A three-digit milestone
# (`M018`) is not a match here: the trailing lookahead rejects `M01` of
# `M018` because the next character is a digit.
LABEL = re.compile(
    r"(?<![0-9A-Za-z_])"
    r"(?:[LHMO][0-9]{1,2})"
    r"(?![0-9A-Za-z_])"
)

def comment_lines(text: str) -> list[tuple[int, str]]:
    """Every comment line in the text, with its line number.

    String and char literals are skipped, so a string that happens to hold
    "ADR 007" is not a comment. Block comments are nested, as Rust allows; only
    their text is captured, and scanning resumes with normal code after the
    closing delimiter so following code is never reported as comment text.
    """
    segments: dict[int, list[str]] = {}

    def record(lineno: int, fragment: str) -> None:
        if fragment:
            segments.setdefault(lineno, []).append(fragment)

    i = 0
    n = len(text)
    line = 1
    block_depth = 0
    while i < n:
        ch = text[i]
        if ch == "\n":
            line += 1
            i += 1
            continue
        if block_depth > 0:
            if text.startswith("/*", i):
                block_depth += 1
                record(line, "/*")
                i += 2
                continue
            if text.startswith("*/", i):
                block_depth -= 1
                record(line, "*/")
                i += 2
                continue
            # Capture ordinary block-comment text up to the next delimiter or
            # newline: the closing delimiter may sit on this same line.
            candidates = [
                position
                for position in (
                    text.find("\n", i),
                    text.find("/*", i),
                    text.find("*/", i),
                )
                if position != -1
            ]
            stop = min(candidates) if candidates else n
            record(line, text[i:stop])
            i = stop
            continue
        if ch == '"':
            i = _skip_string(text, i)
            continue
        if ch == "'" and _is_char_literal(text, i):
            i = _skip_char(text, i)
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            end = text.find("\n", i)
            fragment = text[i:] if end == -1 else text[i:end]
            record(line, fragment)
            if end == -1:
                break
            line += 1
            i = end + 1
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            block_depth = 1
            record(line, "/*")
            i += 2
            continue
        i += 1
    return [(lineno, " ".join(parts)) for lineno, parts in sorted(segments.items())]


def _skip_string(text: str, start: int) -> int:
    """Index just past the string literal that starts at start."""
    i = start + 1
    n = len(text)
    while i < n:
        if text[i] == "\\":
            i += 2
            continue
        if text[i] == '"' or text[i] == "\n":
            return i + 1 if text[i] == '"' else i
        i += 1
    return n


def _is_char_literal(text: str, start: int) -> bool:
    """True when the apostrophe at start opens a char literal, not a lifetime."""
    if start + 2 >= len(text):
        return False
    if text[start + 2] == "'":
        return True
    return text[start + 1] == "\\" and start + 3 < len(text) and text[start + 3] == "'"


def _skip_char(text: str, start: int) -> int:
    if text[start + 2] == "'":
        return start + 3
    return start + 4

def scan_text(text: str, label: str) -> list[str]:
    """The findings for one file: one line per offending comment line."""
    findings: list[str] = []
    for lineno, line in comment_lines(text):
        hits = sorted(
            {m.group(0) for m in IDENTIFIER.finditer(line)}
            | {m.group(0) for m in LABEL.finditer(line)}
        )
        if hits:
            findings.append(
                f"{label}:{lineno}: comment names a planning identifier: "
                + ", ".join(hits)
            )
    return findings


def hash_comment_lines(text: str) -> list[tuple[int, str]]:
    """Every `#` comment line in a TOML file, with its line number.

    A `#` inside a quoted string is not a comment. The scanner tracks the
    two quote characters TOML strings use and treats a `#` outside one as
    the start of a comment.

    TOML's multi-line string forms are not handled: the scanner would read
    their contents as code. The manifest this gate reads does not use them,
    and the failure mode is a false report rather than a missed one.
    """
    found: list[tuple[int, str]] = []
    line = 1
    in_string: str | None = None
    i = 0
    n = len(text)
    while i < n:
        ch = text[i]
        if ch == "\n":
            line += 1
            in_string = None
            i += 1
            continue
        if in_string is not None:
            if ch == "\\" and in_string == '"':
                i += 2
                continue
            if ch == in_string:
                in_string = None
            i += 1
            continue
        if ch in ('"', "'"):
            in_string = ch
            i += 1
            continue
        if ch == "#":
            end = text.find("\n", i)
            segment = text[i:] if end == -1 else text[i:end]
            found.append((line, segment))
            if end == -1:
                break
            line += 1
            i = end + 1
            continue
        i += 1
    return found


def scan_hash_comments(text: str, label: str) -> list[str]:
    """The findings for one hash-comment file: one line per offending line."""
    findings: list[str] = []
    for lineno, line in hash_comment_lines(text):
        hits = sorted(
            {m.group(0) for m in IDENTIFIER.finditer(line)}
            | {m.group(0) for m in LABEL.finditer(line)}
        )
        if hits:
            findings.append(
                f"{label}:{lineno}: comment names a planning identifier: "
                + ", ".join(hits)
            )
    return findings


def scan_tree() -> list[str]:
    """Every finding in the scanned trees, in a stable order."""
    findings: list[str] = []
    for root in RUST_ROOTS:
        if not root.is_dir():
            continue
        for path in sorted(root.rglob("*.rs")):
            label = path.relative_to(REPO).as_posix()
            findings.extend(scan_text(path.read_text(encoding="utf-8"), label))
    for path in HASH_COMMENT_FILES:
        if not path.is_file():
            continue
        label = path.relative_to(REPO).as_posix()
        findings.extend(scan_hash_comments(path.read_text(encoding="utf-8"), label))
    return findings


def self_test() -> int:
    """Every rule must fire on a known-bad sample and stay quiet on a good one."""
    failures: list[str] = []

    def expect(label: str, text: str, should_fail: bool) -> None:
        got = scan_text(text, "sample.rs")
        if should_fail and not got:
            failures.append(f"{label}: expected a failure, got none")
        elif not should_fail and got:
            failures.append(f"{label}: expected clean, got {got}")

    def expect_hash(label: str, text: str, should_fail: bool) -> None:
        got = scan_hash_comments(text, "Cargo.toml")
        if should_fail and not got:
            failures.append(f"{label}: expected a failure, got none")
        elif not should_fail and got:
            failures.append(f"{label}: expected clean, got {got}")

    # The control: a comment with no identifier anywhere in it.
    control = "// The walk is per root, so one failure is attributable.\n"
    if IDENTIFIER.search(control):
        failures.append("control: the control sample already carries an identifier")
    expect("control", control, False)

    # A plan identifier as a comment prefix.
    expect("plan prefix", "// M018: the walk is per root\n", True)

    # A corrective identifier as a comment prefix.
    expect("corrective prefix", "// C003: one row per workspace\n", True)

    # An ADR identifier in parentheses.
    expect("adr parenthetical", "/// rejected (ADR 006): narrowing hides claimants\n", True)

    # A section-scoped ADR identifier.
    expect("adr section", "// ADR 007 section 3 makes the block boundary-scoped\n", True)

    # A milestone identifier with a letter suffix.
    expect("milestone suffix", "// the M006F traversal harness\n", True)

    # An identifier on a doc comment rather than a plain comment.
    expect("doc comment", "/// C047: a blocked learned root\n", True)

    # An identifier inside a block comment.
    expect("block comment", "/* M014: the elsewhere case reports skipped rows */\n", True)

    # A block comment spans lines; only the comment lines are scanned and the
    # identifier keeps its own line number instead of being reported on the
    # opening line.
    multiline = scan_text("/*\nM018: the walk is per root\n*/\n", "sample.rs")
    if multiline != [
        "sample.rs:2: comment names a planning identifier: M018"
    ]:
        failures.append(
            f"multi-line block comment: expected the finding on line 2, got {multiline}"
        )

    # Rust nests block comments: an inner delimiter must not close the outer.
    nested = scan_text(
        '/* outer /* C003 inner */ still C004 */ let label = "M018";\n',
        "sample.rs",
    )
    if (
        len(nested) != 1
        or "C003" not in nested[0]
        or "C004" not in nested[0]
        or "M018" in nested[0]
    ):
        failures.append(
            f"nested block comment: expected only the block's identifiers, got {nested}"
        )

    # A block comment closes and scanning resumes in code: a quoted identifier
    # after the block is a string literal, not a comment.
    expect(
        "code after a block comment is not comment text",
        '/* plain */ let label = "ADR 007";\n',
        False,
    )

    # An identifier at the end of a comment line.
    expect("trailing identifier", "// the unit is skipped (C003)\n", True)

    # A section label from an undefined lettering scheme.
    expect("section label", "// L-1: fail closed on a desynced index\n", True)

    # A section label in parentheses, at the end of a line.
    expect("section label parenthetical", "// the fallback applies (L-4).\n", True)

    # A hazard label as a comment prefix.
    expect("hazard label", "// H-3: authorization infrastructure failure\n", True)

    # A milestone sub-label as a comment prefix.
    expect("milestone sub-label", "// M-4: an unreadable root is uncertainty\n", True)

    # A section label in the middle of a sentence.
    expect("section label mid-sentence", "// every walk is real work: the H-2 re-discovery\n", True)

    # A finding label, which needs its colon.
    expect("finding label", "// F1: a private group cannot carry a shared build\n", True)

    # The un-hyphenated spelling of a section label. The 2026-12-08 pass took
    # the hyphenated form and left these, so a reader following `(L7)` found
    # nothing.
    expect("bare label", "// the walk stopped at the boundary (L7).\n", True)
    expect("bare label prefix", "// L6: the counter claimed directories\n", True)
    expect("bare hazard label", "// H3: the universe is re-proven once\n", True)
    expect("bare joined labels", "// H3/O1: the ownership universe is re-proven\n", True)
    expect("bare joined labels", "// M5/M9: an inherited value no longer forces\n", True)
    expect("bare sub-label", "// the ancestor is indexed too (L5/O2).\n", True)
    expect("bare milestone-shaped label", "// M5: an inherited value\n", True)

    # --- The cases that must stay clean. ---

    # The bare word "plan" is not an identifier.
    expect("bare word plan", "// the install plan is computed from the index\n", False)

    # A type name that merely contains a letter pattern.
    expect("UpdatePlan", "// UpdatePlan is an enum in the update module\n", False)

    # A hexadecimal constant in code, not a comment.
    expect("hex constant in code", "let mask = 0xC003;\n", False)

    # An identifier inside a string literal in code.
    expect("string literal in code", 'let label = "ADR 007";\n', False)

    # A hyphenated word that is not a section label.
    expect("lowercase label", "// a level-1 fallback is not a label\n", False)

    # A hyphenated token whose prefix is a letter the scheme never used.
    expect("unlisted prefix", "// the UTF-8 encoding of the path\n", False)

    # A function-key name is not a finding label.
    expect("bare F-key", "// press F4 to reload the view\n", False)

    # A three-digit milestone is not the un-hyphenated label form: the
    # trailing lookahead rejects `M01` of `M018`. This asserts the label
    # rule alone; `M018` is still a planning identifier under the milestone
    # rule, so it is reported once, by that rule.
    if LABEL.search("// M018 is a milestone\n"):
        failures.append("milestone is not a bare label: the label rule matched M018")

    # An identifier inside a quoted span in a doc comment is still a comment
    # naming a ticket. The plan exempts string literals in *code*, because
    # only comments are scanned; a quoted span inside a comment is part of the
    # comment, and exempting it would let a planning label hide inside
    # quotation marks.
    expect("quoted identifier in doc", '/// prints "M018" and exits\n', True)

    # A longer word that merely starts with the letters.
    expect("MC003 is not an identifier", "// MC003 is not a milestone\n", False)

    # A three-digit number with no letter prefix.
    expect("bare number", "// 007 is not an identifier\n", False)

    # A longer token after the digits: the word boundary stops the match.
    expect("trailing letters", "// M018Z is not a milestone\n", False)

    # A lifetime is not a char literal, so the scanner keeps going.
    expect("lifetime", "fn f<'a>(x: &'a str) { let _ = x; }\n", False)

    # A char literal holds a quote-like character and must not desynchronise
    # the scanner.
    expect("char literal", "let c = '\\'';\n", False)

    # --- The hash-comment scanner, used for the package manifest. ---

    # A comment naming a milestone is a comment.
    expect_hash("manifest comment", "# Interactive selection (M014): raw mode\n", True)

    # The same token inside a quoted value is not a comment.
    expect_hash("manifest value", 'name = "M014"\n', False)

    # A single-quoted value is a string too.
    expect_hash("manifest literal", "path = 'C014'\n", False)

    # The un-hyphenated label form is caught here as well.
    expect_hash("manifest label", "# the gate reported (L7).\n", True)

    if failures:
        print("check-source-comments: self-test FAILED", file=sys.stderr)
        for failure in failures:
            print(f"  - {failure}", file=sys.stderr)
        return 1
    print("check-source-comments: self-test passed")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="verify the rules fire on bad input and stay quiet on good input",
    )
    args = parser.parse_args()

    if args.self_test:
        return self_test()

    if not SRC.is_dir():
        print(
            "check-source-comments: cannot locate src/; run from the repository",
            file=sys.stderr,
        )
        return 1

    problems = scan_tree()
    if problems:
        print("check-source-comments: FAILED", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print(
            "\nA comment in the source should say what the code does, what"
            " invariant it protects, or how it fails. It should not say which"
            " ticket introduced it: the identifier rots, and a reader of the"
            " source learns the ticket rather than the reason.",
            file=sys.stderr,
        )
        return 1
    print(
        "check-source-comments: no comment in src/ names a plan, corrective,"
        " ADR, or section identifier"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
