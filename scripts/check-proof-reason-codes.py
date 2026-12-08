#!/usr/bin/env python3
"""Keep a proof failure's reason code out of its own prose.

A `ProofFailure` carries a machine-readable `CleanupReasonCode` and a
human-readable detail. The code is a contract value: a consumer branches on
it. The detail is prose, and prose gets edited.

The hazard is that the two can be linked by matching English. The crate has
a public fallback that does exactly that: `impl From<String> for
ProofFailure` runs the detail through `proof_skip_code`, which matches
substrings such as "became active" or "vanished" and returns a reason code.
Every production site uses `ProofFailure::new` with an explicit code
instead, so the fallback has no in-tree caller today. It is kept, because
removing a published `impl` is a semver decision and this repository has a
policy for dead public API: `architecture/overview.md` section 10.1 keeps
it and records it.

This gate is the enforcement point for that policy. It does not remove the
fallback and it does not change any reason code. It fails the build when a
future contributor reintroduces the prose path.

What it rejects:

  R1  `proof_skip_code` may have exactly one production caller: the body
      of `impl From<String> for ProofFailure`. A call anywhere else, a
      second call inside that impl, or no call inside it at all means the
      reason code is derived from prose outside the one place that is
      allowed to derive it.
  R2  `ProofFailure::from`, `<ProofFailure>::from`,
      `From::<ProofFailure>::from` and `Into::<ProofFailure>::into` are
      rejected outside the two fallback impls themselves.
  R3  A conversion call inside a function whose signature mentions
      `ProofFailure` is rejected. This is the rule that catches the shape
      that would slip through, because the type is inferred and never
      written down: `Err("ownership could not be re-proven".into())`.
  R4  Inside an impl block for `ProofFailure`, a conversion whose receiver
      is a string literal is rejected. A receiver that is a plain
      identifier, such as the `detail.into()` in `ProofFailure::new`, is
      not: that one converts to a String, which the struct field declares.

Comments are removed before the scan, so a comment that names the fallback
is a note rather than a violation. String literals are kept, because a
string literal receiver is exactly what R4 has to see.

Usage:
    python3 scripts/check-proof-reason-codes.py
    python3 scripts/check-proof-reason-codes.py --self-test
"""
from __future__ import annotations

import argparse
import os
import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SRC = REPO / "src"

CLASSIFIER = "proof_skip_code"
STRING_IMPL = "From<String> for ProofFailure"


def strip_comments(text: str) -> str:
    """Return the text with every comment removed, strings left intact.

    Line numbers are preserved: a removed comment contributes its newlines
    and nothing else.
    """
    out: list[str] = []
    i = 0
    n = len(text)
    while i < n:
        ch = text[i]
        if ch == "/" and i + 1 < n and text[i + 1] == "/":
            j = text.find("\n", i)
            if j == -1:
                j = n
            out.append("\n" * text.count("\n", i, j))
            i = j
            continue
        if ch == "/" and i + 1 < n and text[i + 1] == "*":
            depth = 1
            i += 2
            while i < n and depth > 0:
                if text.startswith("/*", i):
                    depth += 1
                    i += 2
                elif text.startswith("*/", i):
                    depth -= 1
                    i += 2
                else:
                    if text[i] == "\n":
                        out.append("\n")
                    i += 1
            out.append(" ")
            continue
        if ch == '"':
            j = i + 1
            while j < n:
                if text[j] == "\\":
                    j += 2
                    continue
                if text[j] == '"' or text[j] == "\n":
                    break
                j += 1
            end = j + 1 if j < n and text[j] == '"' else j
            out.append(text[i:end])
            i = end
            continue
        if ch == "'" and i + 2 < n:
            if text[i + 2] == "'":
                out.append(text[i:i + 3])
                i += 3
                continue
            if text[i + 1] == "\\" and i + 3 < n and text[i + 3] == "'":
                out.append(text[i:i + 4])
                i += 4
                continue
        out.append(ch)
        i += 1
    return "".join(out)


def mask_literals(text: str) -> str:
    """Blank out string and char literal contents, keeping every offset.

    Brace matching runs on this, so a brace inside a literal cannot move a
    block boundary.
    """
    out: list[str] = []
    i = 0
    n = len(text)
    while i < n:
        ch = text[i]
        if ch == '"':
            j = i + 1
            while j < n:
                if text[j] == "\\":
                    j += 2
                    continue
                if text[j] == '"' or text[j] == "\n":
                    break
                j += 1
            end = j + 1 if j < n and text[j] == '"' else j
            out.append(" " * (end - i))
            i = end
            continue
        if ch == "'" and i + 2 < n:
            if text[i + 2] == "'":
                out.append(" " * 3)
                i += 3
                continue
            if text[i + 1] == "\\" and i + 3 < n and text[i + 3] == "'":
                out.append(" " * 4)
                i += 4
                continue
        out.append(ch)
        i += 1
    return "".join(out)


def line_of(text: str, index: int) -> int:
    return text.count("\n", 0, index) + 1


def block_end(masked: str, open_index: int) -> int:
    """Index just past the brace that closes the block opened at open_index."""
    depth = 0
    i = open_index
    n = len(masked)
    while i < n:
        ch = masked[i]
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return n


class Shape:
    """The structural facts one file carries."""

    def __init__(self, path: str, text: str) -> None:
        self.path = path
        self.text = text
        self.stripped = strip_comments(text)
        self.masked = mask_literals(self.stripped)
        self.impls: list[tuple[int, int, str]] = []
        for match in re.finditer(
            r"(?m)^\s*impl\b[^\n{]*ProofFailure[^\n{]*\{", self.stripped
        ):
            open_index = self.masked.index("{", match.start())
            end = block_end(self.masked, open_index)
            header = " ".join(self.stripped[match.start():match.end()].split())
            self.impls.append((open_index, end, header))
        self.tests: list[tuple[int, int]] = []
        for match in re.finditer(r"(?m)^\s*#\[cfg\(test\)\]", self.stripped):
            if self.stripped.find("{", match.end()) == -1:
                continue
            open_index = self.masked.index("{", match.end())
            self.tests.append((open_index, block_end(self.masked, open_index)))
        self.functions: list[tuple[int, int, int]] = []
        for match in re.finditer(
            r"(?m)^\s*(?:pub\s+)?(?:async\s+)?fn\s+\w+", self.stripped
        ):
            brace = self.stripped.find("{", match.end())
            if brace == -1:
                continue
            if "ProofFailure" not in self.stripped[match.end():brace]:
                continue
            open_index = self.masked.index("{", match.end())
            self.functions.append(
                (match.start(), open_index, block_end(self.masked, open_index))
            )

    def in_impl(self, index: int, header_part: str | None = None) -> bool:
        for start, end, header in self.impls:
            if not start <= index < end:
                continue
            if header_part is None or header_part in header:
                return True
        return False

    def in_test(self, index: int) -> bool:
        return any(start <= index < end for start, end in self.tests)


CONVERSION = re.compile(r"\.into\(\)|\bFrom::from\s*\(|\bInto::into\s*\(")
LITERAL_RECEIVER = re.compile(r"\"[^\"\n]*\"\s*\.into\(\)")
FALLBACK_CALL = re.compile(
    r"ProofFailure\s*::\s*from"
    r"|<\s*ProofFailure\s*>\s*::\s*from"
    r"|\bFrom\s*::\s*<\s*ProofFailure\s*>\s*::\s*from"
    r"|\bInto\s*::\s*<\s*ProofFailure\s*>\s*::\s*into"
)
CLASSIFIER_CALL = re.compile(r"(?<!fn )\b" + CLASSIFIER + r"\s*\(")


def scan_file(shape: Shape) -> list[str]:
    """The file-level rules: R2, R3 and R4."""
    path = shape.path
    stripped = shape.stripped
    problems: list[str] = []

    for match in FALLBACK_CALL.finditer(stripped):
        if shape.in_impl(match.start()) or shape.in_test(match.start()):
            continue
        problems.append(
            f"{path}:{line_of(stripped, match.start())}: a ProofFailure is built "
            f"from prose through {match.group(0).strip()}; construct it with "
            f"ProofFailure::new and an explicit CleanupReasonCode"
        )

    for _, open_index, end in shape.functions:
        body = stripped[open_index:end]
        for match in CONVERSION.finditer(body):
            problems.append(
                f"{path}:{line_of(stripped, open_index + match.start())}: a "
                f"conversion inside a ProofFailure-signature function can "
                f"produce a ProofFailure from prose; construct it with "
                f"ProofFailure::new and an explicit CleanupReasonCode"
            )

    for start, end, header in shape.impls:
        body = stripped[start:end]
        for match in LITERAL_RECEIVER.finditer(body):
            problems.append(
                f"{path}:{line_of(stripped, start + match.start())}: a string "
                f"literal is converted inside {header}; a ProofFailure must "
                f"carry an explicit CleanupReasonCode"
            )

    return problems


def scan_classifier(shapes: list[Shape]) -> list[str]:
    """The tree-level rule: R1, the one permitted caller of the classifier."""
    problems: list[str] = []
    owner = None
    impl_calls = 0
    other_calls: list[tuple[Shape, int]] = []
    for shape in shapes:
        for match in CLASSIFIER_CALL.finditer(shape.stripped):
            if shape.in_impl(match.start(), STRING_IMPL):
                owner = shape
                impl_calls += 1
                continue
            if shape.in_test(match.start()):
                continue
            other_calls.append((shape, match.start()))

    if owner is None:
        problems.append(
            "the impl From<String> for ProofFailure is missing, so the prose "
            "classifier has no permitted caller"
        )
    elif impl_calls != 1:
        problems.append(
            f"{owner.path}: the impl From<String> for ProofFailure calls "
            f"{CLASSIFIER} {impl_calls} times; it must call it exactly once"
        )

    for shape, index in other_calls:
        problems.append(
            f"{shape.path}:{line_of(shape.stripped, index)}: {CLASSIFIER} is "
            f"called outside the impl From<String> for ProofFailure; a reason "
            f"code derived from prose can be reclassified by an edit to the "
            f"message"
        )
    return problems


def scan_files(files: dict[str, str]) -> list[str]:
    shapes = [Shape(name, text) for name, text in sorted(files.items())]
    problems: list[str] = []
    for shape in shapes:
        problems.extend(scan_file(shape))
    problems.extend(scan_classifier(shapes))
    return problems


def scan_tree() -> list[str]:
    files = {
        str(path.relative_to(REPO)): path.read_text(encoding="utf-8")
        for path in sorted(SRC.rglob("*.rs"))
    }
    return scan_files(files)


PREAMBLE = """
use crate::cleanup::{CleanupReasonCode, ProofFailure};

fn proof_skip_code(detail: &str) -> CleanupReasonCode {
    let _ = detail;
    CleanupReasonCode::SkippedSafety
}

impl From<String> for ProofFailure {
    fn from(detail: String) -> Self {
        let code = proof_skip_code(&detail);
        Self { code, detail, authorization_infrastructure: false }
    }
}

impl From<&str> for ProofFailure {
    fn from(detail: &str) -> Self {
        detail.to_owned().into()
    }
}
"""

PREAMBLE_NO_CLASSIFIER = """
use crate::cleanup::{CleanupReasonCode, ProofFailure};

fn proof_skip_code(detail: &str) -> CleanupReasonCode {
    let _ = detail;
    CleanupReasonCode::SkippedSafety
}

impl From<String> for ProofFailure {
    fn from(detail: String) -> Self {
        Self {
            code: CleanupReasonCode::SkippedSafety,
            detail,
            authorization_infrastructure: false,
        }
    }
}

impl From<&str> for ProofFailure {
    fn from(detail: &str) -> Self {
        detail.to_owned().into()
    }
}
"""


def self_test() -> int:
    """The comparison must fire on a wrong shape and stay quiet on a right one."""
    failures: list[str] = []

    def expect(
        label: str, body: str, should_fail: bool, preamble: str = PREAMBLE
    ) -> None:
        files = {"src/cleanup.rs": preamble, "src/case.rs": body}
        got = scan_files(files)
        if should_fail and not got:
            failures.append(f"{label}: expected a failure, got none")
        elif not should_fail and got:
            failures.append(f"{label}: expected clean, got {got}")

    expect(
        "an explicit construction",
        """
fn ok() -> Result<(), ProofFailure> {
    Err(ProofFailure::new(
        CleanupReasonCode::SkippedSafety,
        "the workspace could not be re-proven",
    ))
}
""",
        False,
    )

    # The shape that would slip through: the type is inferred, so the
    # reason code comes from the English of the message.
    expect(
        "a prose-derived construction",
        """
fn inferred() -> Result<(), ProofFailure> {
    Err("ownership could not be re-proven".into())
}
""",
        True,
    )

    expect(
        "an explicit fallback call",
        """
fn explicit() -> Result<(), ProofFailure> {
    Err(ProofFailure::from("ownership could not be re-proven"))
}
""",
        True,
    )

    expect(
        "a turbofished fallback call",
        """
fn turbofish() -> Result<(), ProofFailure> {
    Err(From::<ProofFailure>::from("ownership could not be re-proven"))
}
""",
        True,
    )

    # A comment that names the fallback is a note, not a construction.
    expect(
        "a comment that names the fallback",
        """
// Do not write ProofFailure::from("...") here; use ProofFailure::new.
fn commented() -> Result<(), ProofFailure> {
    Err(ProofFailure::new(
        CleanupReasonCode::SkippedSafety,
        "the workspace could not be re-proven",
    ))
}
""",
        False,
    )

    # A conversion elsewhere in the tree is not a ProofFailure hazard.
    expect(
        "a conversion outside a proof-scoped function",
        """
fn unrelated() -> Result<(), String> {
    Err("something else entirely".into())
}
""",
        False,
    )

    # A second production caller of the classifier is the hazard the rule
    # exists for.
    expect(
        "a second production caller of the classifier",
        """
fn second(detail: &str) -> CleanupReasonCode {
    proof_skip_code(detail)
}
""",
        True,
    )

    # The classifier may not be called from the &str fallback either: it
    # must delegate to the String fallback, which owns the classification.
    expect(
        "a classifier call in the &str fallback",
        """
impl From<&str> for ProofFailure {
    fn from(detail: &str) -> Self {
        let code = proof_skip_code(detail);
        Self { code, detail: detail.to_owned(), authorization_infrastructure: false }
    }
}
""",
        True,
    )

    # A missing classifier call in the String fallback is a silent
    # behaviour change, so it fails too.
    expect(
        "a String fallback that never classifies",
        "",
        True,
        PREAMBLE_NO_CLASSIFIER,
    )

    if failures:
        for failure in failures:
            print(f"check-proof-reason-codes: self test FAILED: {failure}")
        return 1
    print(
        "check-proof-reason-codes: self test passed; all rules verified in "
        "both directions"
    )
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Fail when a ProofFailure can be built from prose."
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="run the guard's own negative and positive samples",
    )
    args = parser.parse_args()

    if args.self_test:
        return self_test()

    problems = scan_tree()
    if problems:
        print("check-proof-reason-codes: FAILED")
        for problem in problems:
            print(f"  - {problem}")
        print(
            "A reason code is a machine contract value and the detail is "
            "prose. Construct a ProofFailure with ProofFailure::new and an "
            "explicit CleanupReasonCode, so an edit to the message cannot "
            "reclassify the failure."
        )
        return 1
    print(
        "check-proof-reason-codes: clean; every ProofFailure carries an "
        "explicit reason code and the prose classifier has one caller"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
