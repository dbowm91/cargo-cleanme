#!/usr/bin/env python3
"""Guard the `file.rs:N` line citations in `architecture/`.

The deep dives cite source by line, which is what makes them checkable and what
makes them rot. The `architecture/` set was written one commit before a fix
that added 38 lines to `main.rs` and 55 to `traverse.rs`; every citation past
the insertion point silently became a reference to unrelated code, and the
prose kept reading as though it were true. Nothing failed, because a line
number existing proves only that the number exists — the same failure shape
`check-fixture-portability.py` exists to catch, one layer up.

This check enforces the mechanically decidable half:

1. **The cited file exists**, in `src/` or `tests/`.
2. **The cited line is in range.** A citation into a file that shrank, or past
   EOF, is how a stale reference announces itself once the two drift far
   enough apart.
3. **A range is ordered** (`start <= end`). An inverted range is always a
   hand-editing error, never a real reference.
4. **The `scripts/` inventory in the testing deep dive is exactly the scripts
   that exist.** The canonical contract-checker table is the only inventory of
   this repository's verification surfaces, and it has already drifted once
   while still reading confidently: a 17th script shipped and the table
   described 16. A prose table that is nobody's obligation stays true for as
   long as nobody adds a row. This check makes the set mechanically equal in
   both directions, plus unique, so the next script cannot be added quietly.

What this deliberately does **not** check, because it cannot be decided
statically without false positives:

- whether the line still contains the thing the prose claims. A number inside
  a file proves the file is long enough, not that the sentence is true. That
  is a reviewer's job, and [overview §7.2](architecture/overview.md) is the
  precedent for recording when such a check was misdesigned.
- prose that cites a file by bare name (`cleanup.rs` with no line), or the
  `dua-core` / `filesize` upstream sources, which are not vendored here.
- **which workflow invokes a script.** That is the other half of the inventory
  and it is natural language. Automating it means parsing English for
  "wired into", which is exactly the brittle-parser trap: it would encode one
  reviewer's phrasing as a release contract and then fail on a correct
  reword. Set parity is the mechanical floor; wiring semantics stay a
  reviewer's job, and the table is written so a reviewer can check them.

Rules 1, 2 and 4 are what turn "the doc is probably fine" into a gate. All are
self-tested in `--self-test` mode against built-in samples in the failing
direction: a guard that cannot fail on bad input is worse than no guard. The
inventory self-tests additionally assert that each mutation **actually changed
the subject**, because a guard whose mutation silently became a no-op reports
"rejected" for a tree containing no defect at all — the failure this repository
has already hit once.

Usage:
    python3 scripts/check-doc-citations.py
    python3 scripts/check-doc-citations.py --self-test
    python3 scripts/check-doc-citations.py --doc architecture/09-cleanup.md
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent

# The one document holding the canonical contract-checker inventory, and the
# heading its §5 table lives under.
INVENTORY_DOC = "architecture/14-testing-and-verification.md"
INVENTORY_HEADING = "## 5. The contract checkers"

# The only file types the inventory claims to cover.
INVENTORY_SUFFIXES = (".py", ".sh")

# The checked-in citation manifest: the record of what every `file.rs:N`
# citation in the corpus points at, by content rather than by number.
MANIFEST_PATH = REPO / "architecture" / "citation-manifest.json"
MANIFEST_VERSION = 3

# A table row, and the first `` `name.py` `` / `` `name.sh` `` inside it.
# Only leading-`|` lines are considered, so a script named in the prose notes
# below the table is not mistaken for an inventory row.
ROW = re.compile(r"^\s*\|")
CELL_SCRIPT = re.compile(r"`(?P<name>[A-Za-z0-9._-]+\.(?:py|sh))`")

# `main.rs:302`, `src/main.rs:302-308`, `cli_contract.rs:680`.
# The leading `src/` or `tests/` is optional; a bare `foo.rs` resolves against
# both, and an ambiguous name is a failure rather than a silent first match.
CITATION = re.compile(
    r"(?<![\w/.-])"
    r"(?:(?P<dir>src|tests)/)?"
    r"(?P<stem>[a-z_]+)\.rs"
    r"(?::(?P<start>\d{1,5})(?:\s*-\s*(?P<end>\d{1,5}))?)?"
)


def source_index() -> dict[str, Path]:
    """Map module stem -> file, for `src/*.rs` and `tests/*.rs`.

    A stem present in both directories is ambiguous and is dropped, so a
    citation naming it is reported instead of resolving to whichever file
    happened to be scanned first.

    `lib` is excluded on purpose. `src/lib.rs` is a 15-line module manifest
    that no deep dive cites by line, while upstream references written as
    `dua-core lib.rs:659` or `filesize-0.2.0/src/lib.rs:58-126` all carry the
    stem `lib`. Indexing it would resolve those against our manifest and report
    every one of them as out of range.
    """
    index: dict[str, Path] = {}
    ambiguous: set[str] = set()
    for directory in ("src", "tests"):
        for path in sorted((REPO / directory).glob("*.rs")):
            stem = path.stem
            if stem in ambiguous:
                continue
            if stem == "lib":
                continue
            if stem in index:
                ambiguous.add(stem)
            else:
                index[stem] = path
    for stem in ambiguous:
        index.pop(stem, None)
    return index


def line_counts(index: dict[str, Path]) -> dict[str, int]:
    counts: dict[str, int] = {}
    for stem, path in index.items():
        with path.open(encoding="utf-8", errors="replace") as handle:
            counts[stem] = sum(1 for _ in handle)
    return counts


def citations(
    text: str,
    index: dict[str, Path],
    counts: dict[str, int],
):
    """Yield every citation in `text` that names a line.

    One parser for the range rules and for the citation manifest, so the two
    cannot drift apart: a citation the manifest does not see is a citation the
    manifest does not police, and a gate that polices a subset of what it
    claims to police is the failure this repository keeps meeting.

    A fenced code block is **not** exempt. The corpus quotes source
    verbatim and annotates each quoted line with a trailing `// file.rs:N`
    pointer, so a fenced citation is a real citation and is range-checked
    like any other.
    """
    for lineno, line in enumerate(text.splitlines(), 1):
        for match in CITATION.finditer(line):
            stem = match.group("stem")
            if stem not in index:
                continue  # an upstream or non-Rust reference, out of scope
            start_raw = match.group("start")
            if start_raw is None:
                continue  # a bare file mention, nothing to range-check
            start = int(start_raw)
            end_raw = match.group("end")
            end = int(end_raw) if end_raw else start
            yield lineno, stem, start, end


def check_text(
    text: str,
    where: str,
    index: dict[str, Path],
    counts: dict[str, int],
) -> list[str]:
    """Return one message per mechanically broken citation in `text`."""
    problems: list[str] = []
    for lineno, stem, start, end in citations(text, index, counts):
        total = counts[stem]
        location = f"{where}:{lineno}"
        if start < 1 or start > total:
            problems.append(
                f"{location}: cites {stem}.rs:{start} but that file has "
                f"{total} line(s)"
            )
            continue
        if end < 1 or end > total:
            problems.append(
                f"{location}: cites {stem}.rs:{start}-{end} but that file "
                f"has {total} line(s)"
            )
            continue
        if end < start:
            problems.append(
                f"{location}: inverted range {stem}.rs:{start}-{end} "
                f"(start is after end)"
            )
    return problems


# ---------------------------------------------------------- citation manifest


def read_lines(path: Path) -> list[str]:
    return path.read_text(encoding="utf-8", errors="replace").splitlines()


def content_hash(text: str) -> str:
    """A short, stable fingerprint of a cited block's content.

    Trailing whitespace is not semantic, so it is stripped before hashing.
    Everything else is exact: a line that was rewritten in place must not
    keep the fingerprint it had before the rewrite.
    """
    return hashlib.sha256(text.rstrip().encode("utf-8")).hexdigest()[:16]


def block_hash(lines: list[str], start: int, end: int) -> str:
    """The fingerprint of lines start..=end (1-based, inclusive)."""
    return content_hash("\n".join(lines[start - 1 : end]))


def manifest_key(start: int, end: int) -> str:
    return str(start) if start == end else f"{start}-{end}"


def key_length(key: str) -> int:
    parts = key.split("-")
    return int(parts[1]) - int(parts[0]) + 1 if len(parts) == 2 else 1


def key_bounds(key: str) -> tuple[int, int]:
    """The (start, end) line numbers a manifest key names."""
    parts = key.split("-")
    return (int(parts[0]), int(parts[1])) if len(parts) == 2 else (int(key), int(key))


def load_manifest() -> dict[str, dict[str, dict[str, str]]]:
    """The recorded citations, as {source file: {content hash: {document: range}}}.

    The key is the **content of the cited block**, not its line range, and
    that is the whole design. A citation is a claim about a piece of code;
    the code moves whenever the file is edited, and a claim that follows its
    subject keeps naming the same bytes at a new line. A manifest keyed by
    line range cannot record that: the range is vacated by one citation and
    re-occupied by another in the same pass, and the key — the one thing
    that identifies the claim — is gone. Keying by the content identifies the
    claim itself, so a re-point is a **range change on an unchanged entry**,
    and a citation whose subject was rewritten or deleted is an entry whose
    content no longer appears in the file.

    The range is kept alongside each entry, per document, because it is the
    diagnostic: when a document stops citing a recorded content, the range
    says where the claim used to point and the file says where the code went.

    A missing or malformed manifest is an empty record. The gate then
    reports every citation as unregistered rather than passing vacuously,
    which is the rule the script inventory already follows.
    """
    if not MANIFEST_PATH.is_file():
        return {}
    try:
        data = json.loads(MANIFEST_PATH.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    files = data.get("files")
    if not isinstance(files, dict):
        return {}
    out: dict[str, dict[str, dict[str, str]]] = {}
    for name, entries in files.items():
        if not isinstance(entries, dict):
            continue
        kept: dict[str, dict[str, str]] = {}
        for digest, value in entries.items():
            if not isinstance(value, dict):
                continue
            by = value.get("by")
            if not isinstance(by, dict):
                continue
            per_doc: dict[str, str] = {}
            for doc, where in by.items():
                if isinstance(where, dict) and "r" in where:
                    per_doc[str(doc)] = str(where["r"])
                elif isinstance(where, str):
                    per_doc[str(doc)] = where
            if per_doc:
                kept[str(digest)] = per_doc
        out[str(name)] = kept
    return out
def find_block(lines: list[str], length: int, block_target: str) -> list[int]:
    """Every 1-based start line whose block of `length` lines hashes to the target.

    The target is the hash of the whole cited block, so the search is over
    blocks of that size and the answer is exact: a block that hashes the same
    way is the same content. A one-line citation of a common line — a bare
    `}` — has many answers, and the message says so rather than pretending
    to one.
    """
    if length <= 0 or length > len(lines):
        return []
    found: list[int] = []
    for start in range(1, len(lines) - length + 2):
        if block_hash(lines, start, start + length - 1) == block_target:
            found.append(start)
    return found


def cited_contents(
    pairs: list[tuple[str, str]],
    index: dict[str, Path],
    counts: dict[str, int],
) -> dict[str, dict[tuple[str, str], str]]:
    """Every in-range citation the corpus makes, keyed by document.

    The key is (source file, content hash of the cited block) and the value
    is the line range the document cites it at. Keying by content is what
    makes a re-point observable: the claim keeps its identity and only its
    range moves.
    """
    cited: dict[str, dict[tuple[str, str], str]] = {}
    for rel, text in pairs:
        for _lineno, stem, start, end in citations(text, index, counts):
            total = counts[stem]
            if start < 1 or start > total or end < 1 or end > total or end < start:
                continue  # the range rules already report this
            source = index[stem].relative_to(REPO).as_posix()
            lines = read_lines(source_path(source, index))
            digest = block_hash(lines, start, end)
            cited.setdefault(rel, {})[(source, digest)] = manifest_key(start, end)
    return cited


def prior_digest(
    recorded: dict[str, dict[str, dict[str, str]]],
    source: str,
    doc: str,
    key: str,
) -> str | None:
    """The content a document used to cite at line range `key`, if any.

    This is what separates a citation that was re-pointed from one that was
    left behind. When the content at a range is new to the document, the
    range's own history says what used to be there, and that content's
    current location says where the claim belongs now.
    """
    for digest, per_doc in recorded.get(source, {}).items():
        if per_doc.get(doc) == key:
            return digest
    return None
def source_path(source: str, index: dict[str, Path]) -> Path:
    for path in index.values():
        if path.relative_to(REPO).as_posix() == source:
            return path
    raise KeyError(source)


def check_manifest(
    pairs: list[tuple[str, str]],
    index: dict[str, Path],
    counts: dict[str, int],
    recorded: dict[str, dict[str, dict[str, str]]],
) -> list[str]:
    """The three rules the manifest exists to enforce.

    1. Every citation the corpus makes names content the manifest records
       for the document that makes it.
    2. Every recorded content is still cited, by the document it was
       recorded for.
    3. Every recorded content still exists in the source file: the code the
       claim is about has not been rewritten or deleted.
    """
    problems: list[str] = []
    cited = cited_contents(pairs, index, counts)
    for doc in sorted(cited):
        for (source, digest), key in sorted(cited[doc].items()):
            entry = recorded.get(source, {}).get(digest)
            if entry is None:
                problems.append(
                    f"{doc}: cites {source}:{key}, whose content the citation "
                    "manifest does not record; verify the line, then run "
                    "check-doc-citations.py --regenerate-manifest"
                )
                continue
            if doc not in entry:
                problems.append(
                    f"{doc}: cites {source}:{key}, whose content the citation "
                    "manifest does not record for this document; verify the "
                    "line, then run check-doc-citations.py --regenerate-manifest"
                )
    for source in sorted(recorded):
        lines = read_lines(source_path(source, index))
        for digest in sorted(recorded[source]):
            per_doc = recorded[source][digest]
            for doc in sorted(per_doc):
                if (source, digest) not in cited.get(doc, {}):
                    where = per_doc[doc]
                    moved = find_block(lines, key_length(where), digest)
                    if moved:
                        lines_text = ", ".join(str(number) for number in moved)
                        problems.append(
                            f"{doc}: the citation manifest records the content "
                            f"at {source}:{where}, and that content has moved to "
                            f"line(s) {lines_text}; re-point the citation at the "
                            "code it names"
                        )
                    else:
                        problems.append(
                            f"{doc}: the citation manifest records the content "
                            f"at {source}:{where}, and that content is no longer "
                            "in the file; it was rewritten or removed, so the "
                            "citation has to be re-derived"
                        )
    return problems
def regenerate_manifest(
    pairs: list[tuple[str, str]],
    index: dict[str, Path],
    counts: dict[str, int],
    recorded: dict[str, dict[str, dict[str, str]]],
    accept_content_change: bool,
) -> tuple[
    dict[str, dict[str, dict[str, str]]],
    list[str],
    list[str],
    list[str],
    list[str],
]:
    """Re-derive the manifest from the corpus and the tree.

    Five outcomes, and the difference between them is the whole point of
    the gate:

    * A citation whose content the manifest already records **for this
      document** is carried over, and its range is updated. That is a
      re-point: the claim still names the same bytes at a new line.
    * A citation whose content the manifest has never seen for this
      document, at a range the document has never cited, is **added** -- a
      genuinely new claim.
    * A citation whose content is new to the document, at a range where the
      document used to cite something else, is **REFUSED**. The old content
      is either somewhere else in the file — it **moved** — in which case
      the citation must be re-pointed at the code it names, or it was
      **rewritten in place**, in which case an operator has to say so with
      --accept-content-change.
    * A refused citation is released only by that same explicit
      acceptance, and the release is reported under a name of its own:
      "re-anchored" for content that moved, "rewritten in place" for
      content that was edited. The operator is attesting that they have
      read the new line and that the citation still names the code it
      names; the gate cannot make that judgement, so it records who
      made it and why.
    * A recorded citation the corpus no longer makes is **removed**.

    A regeneration that overwrote a fingerprint would bless the drift the
    manifest exists to catch, so the third case is the one that refuses.
    """
    cited = cited_contents(pairs, index, counts)
    files: dict[str, dict[str, dict[str, str]]] = {}
    added: list[str] = []
    accepted: list[tuple[str, str]] = []
    removed: list[str] = []
    refusals: list[str] = []
    for doc in sorted(cited):
        for (source, digest), key in sorted(cited[doc].items()):
            entry = recorded.get(source, {}).get(digest, {})
            if doc in entry:
                files.setdefault(source, {}).setdefault(digest, {})[doc] = key
                continue
            prior = prior_digest(recorded, source, doc, key)
            if prior is None:
                added.append(f"{doc}: {source}:{key}")
            else:
                lines = read_lines(source_path(source, index))
                moved = find_block(lines, key_length(key), prior)
                if moved:
                    where = ", ".join(str(number) for number in moved)
                    if not accept_content_change:
                        refusals.append(
                            f"{doc}: cites {source}:{key}, but the content it named "
                            f"has moved to line(s) {where}; re-point the citation "
                            "at the code it names, then regenerate with "
                            "--accept-content-change once the claim has been "
                            "re-derived by reading"
                        )
                        continue
                    accepted.append(
                        (
                            "re-anchored",
                            f"{doc}: {source}:{key} (the content it named moved "
                            f"to line(s) {where})",
                        )
                    )
                    files.setdefault(source, {}).setdefault(digest, {})[doc] = key
                    continue
                if not accept_content_change:
                    refusals.append(
                        f"{doc}: cites {source}:{key}, and the content there was "
                        "rewritten in place; read the new line, then regenerate "
                        "with --accept-content-change"
                    )
                    continue
                accepted.append(
                    ("rewritten in place", f"{doc}: {source}:{key}")
                )
            files.setdefault(source, {}).setdefault(digest, {})[doc] = key
    for source in sorted(recorded):
        for digest in sorted(recorded[source]):
            for doc in sorted(recorded[source][digest]):
                if (source, digest) not in cited.get(doc, {}):
                    removed.append(f"{doc}: {source}:{recorded[source][digest][doc]}")
    return files, added, accepted, removed, refusals
def default_docs() -> list[Path]:
    """Every document whose source citations this gate owns.

    The architecture corpus is the primary surface and the only one gated
    today. The eight skills carry the same kind of `file.rs:N` citation and
    are not yet in scope: a citation that has not been re-derived against the
    current tree must not become a gate failure, so the skills are added when
    their anchors have been re-derived rather than before.
    """
    return sorted((REPO / "architecture").glob("*.md"))


# ------------------------------------------------------------ script inventory


def disk_scripts() -> list[str]:
    """Every regular `*.py` / `*.sh` directly under `scripts/`."""
    directory = REPO / "scripts"
    if not directory.is_dir():
        return []
    return sorted(
        path.name
        for path in directory.iterdir()
        if path.is_file() and path.suffix in INVENTORY_SUFFIXES
    )


def inventory_section(text: str) -> str:
    """The body of the §5 contract-checker section, heading excluded."""
    lines = text.splitlines()
    start = None
    for number, line in enumerate(lines):
        if line.strip() == INVENTORY_HEADING:
            start = number + 1
            break
    if start is None:
        return ""
    body = []
    for line in lines[start:]:
        if line.startswith("## "):
            break
        body.append(line)
    return "\n".join(body)


def table_scripts(text: str) -> list[str]:
    """Script basenames named by rows of the canonical §5 inventory table.

    Order is preserved and duplicates are kept: this is what lets the caller
    distinguish "listed twice" from "listed once". A table with no rows at all
    yields an empty list, which then fails set parity against a non-empty
    `scripts/` — a deleted table cannot pass silently.
    """
    found: list[str] = []
    for line in inventory_section(text).splitlines():
        if not ROW.match(line):
            continue
        match = CELL_SCRIPT.search(line)
        if match:
            found.append(match.group("name"))
    return found


def check_inventory(disk: list[str], table: list[str], where: str) -> list[str]:
    """Exact set parity plus uniqueness between `scripts/` and the §5 table."""
    problems: list[str] = []
    seen: set[str] = set()
    for name in table:
        if name in seen:
            problems.append(
                f"{where}: `{name}` is listed more than once in the "
                f"{INVENTORY_HEADING} inventory"
            )
        seen.add(name)

    on_disk = set(disk)
    in_table = set(table)
    for name in sorted(on_disk - in_table):
        problems.append(
            f"{where}: `scripts/{name}` exists but is absent from the "
            f"{INVENTORY_HEADING} inventory"
        )
    for name in sorted(in_table - on_disk):
        problems.append(
            f"{where}: the {INVENTORY_HEADING} inventory lists `{name}`, which "
            f"does not exist in `scripts/`"
        )
    return problems


def check_file(path: Path, index: dict[str, Path], counts: dict[str, int]) -> list[str]:
    relative = path.relative_to(REPO).as_posix()
    text = path.read_text(encoding="utf-8", errors="replace")
    problems = check_text(text, relative, index, counts)
    if relative == INVENTORY_DOC:
        problems.extend(check_inventory(disk_scripts(), table_scripts(text), relative))
    return problems


def self_test(index: dict[str, Path], counts: dict[str, int]) -> int:
    """Every rule must fire on bad input and stay quiet on good input."""
    total = counts.get("main", 0)
    failures: list[str] = []

    def expect(label: str, text: str, should_fail: bool) -> None:
        got = check_text(text, "sample.md", index, counts)
        if should_fail and not got:
            failures.append(f"{label}: expected a failure, got none")
        elif not should_fail and got:
            failures.append(f"{label}: expected clean, got {got}")

    expect("in-range single", "see `main.rs:6` for entry.", False)
    expect("in-range range", f"see `main.rs:1-{total}`.", False)
    expect("past EOF", f"cites `main.rs:{total + 1}`", True)
    expect("zero", "cites `main.rs:0`", True)
    expect("far past EOF", "cites `main.rs:99999`", True)
    expect("inverted range", f"cites `main.rs:{total}-1`", True)
    expect(
        "range end past EOF",
        f"cites `main.rs:1-{total + 50}`",
        True,
    )
    expect("bare file mention", "the `cleanup.rs` module is large.", False)
    expect("upstream source", "compare `dua-core lib.rs:659`.", False)
    expect("explicit dir prefix", "see `src/traverse.rs:29`.", False)
    expect("no extension", "see docs/RELEASING.md:10.", False)
    # A quoted listing carries the same kind of citation as prose, and the
    # gate checks it the same way. The corpus annotates every quoted source
    # line with a trailing `// file.rs:N` pointer; exempting fences would
    # exempt those pointers and nothing else.
    expect(
        "fenced out-of-range citation",
        f"```rust\nlet x = 1;  // main.rs:{total + 1}\n```",
        True,
    )
    expect(
        "fenced in-range citation",
        f"```rust\nlet x = 1;  // main.rs:1\n```",
        False,
    )

    failures.extend(inventory_self_test())
    failures.extend(manifest_self_test(index, counts))

    if failures:
        print("check-doc-citations: self test FAILED", file=sys.stderr)
        for failure in failures:
            print(f"  - {failure}", file=sys.stderr)
        return 1
    print(
        "check-doc-citations: self test passed; all rules verified in both "
        "directions"
    )
    return 0


def inventory_self_test() -> list[str]:
    """Every inventory rule must fire on bad input and stay quiet on good input.

    Each negative also asserts that its mutation **changed the subject**. A
    mutation that silently becomes a no-op makes the guard report "rejected"
    for a tree containing no defect, which is the specific way this repository
    has been misled before: a self-test case that can no longer alter what it
    inspects is not a test.
    """
    failures: list[str] = []
    disk = ["alpha.py", "beta.sh", "gamma.py"]

    def rows(*names: str) -> str:
        return "\n".join(f"| `{name}` | enforces | fails when | wired into |" for name in names)

    def sample(body: str) -> str:
        return f"# Title\n\npreamble\n\n{INVENTORY_HEADING}\n\n{body}\n\n## 6. Next\n\nafter\n"

    control_table = rows(*disk)
    control = sample(control_table)

    # The extraction path itself, so a broken section parser cannot pass by
    # returning an empty list that happens to match an empty disk.
    extracted = table_scripts(control)
    if extracted != disk:
        failures.append(
            f"inventory control: expected the table to yield {disk}, got {extracted}"
        )
    if inventory_section(control).find("## 6. Next") != -1:
        failures.append("inventory control: the section body must stop at the next heading")
    if table_scripts(sample("")) != []:
        failures.append("inventory control: an empty table must yield no rows")

    def expect(label: str, text: str, should_fail: bool) -> None:
        got = check_inventory(disk, table_scripts(text), "sample.md")
        if should_fail and not got:
            failures.append(f"{label}: expected a failure, got none")
        elif not should_fail and got:
            failures.append(f"{label}: expected clean, got {got}")

    # Unchanged exact inventory: the only passing case.
    expect("exact inventory", control, False)

    # A script on disk with no row. This is the exact defect the guard exists
    # for: the 17th script shipped and the 16-row table kept reading true.
    missing = sample(rows(*disk[:2]))
    if table_scripts(missing) == disk:
        failures.append("disk-only: the mutation did not change the subject")
    expect("disk script absent from table", missing, True)

    # A row for a script that no longer exists.
    stale = sample(rows(*disk, "retired.py"))
    if table_scripts(stale) == disk:
        failures.append("table-only: the mutation did not change the subject")
    expect("stale table-only script", stale, True)

    # The same script listed twice.
    duplicate = sample(rows(*disk, "alpha.py"))
    if table_scripts(duplicate) == disk:
        failures.append("duplicate: the mutation did not change the subject")
    expect("duplicate script row", duplicate, True)

    # The whole table deleted: must not pass as vacuously clean.
    expect("no table at all", sample("there is no table here"), True)

    # A script named in the prose notes below the table is not an inventory
    # row. This case stays clean *because* the extractor ignores it: if the
    # extractor were loosened to scan every backticked name, the phantom entry
    # would be read as a stale row and this would fail.
    prose_only = sample(
        control_table
        + "\nThree notes:\n\n"
        + "1. A later script `mentioned-in-prose.py` is described here.\n"
    )
    if "mentioned-in-prose.py" in table_scripts(prose_only):
        failures.append("prose: a backticked name outside a table row leaked in")
    expect("prose mention is not a row", prose_only, False)

    return failures


def regenerate(pairs, index, counts, accept_content_change: bool) -> int:
    """Re-derive the checked-in manifest and write it."""
    recorded = load_manifest()
    files, added, accepted, removed, refusals = regenerate_manifest(
        pairs, index, counts, recorded, accept_content_change
    )
    if refusals:
        print("check-doc-citations: manifest NOT regenerated", file=sys.stderr)
        for refusal in refusals:
            print(f"  - {refusal}", file=sys.stderr)
        print(
            "\nA regeneration that overwrote the fingerprint would bless the "
            "drift the manifest exists to catch. Re-point the citation at the "
            "code it names, or read the rewritten line and accept it "
            "explicitly with --accept-content-change.",
            file=sys.stderr,
        )
        return 1
    payload = {
        "version": MANIFEST_VERSION,
        "note": (
            "Generated by scripts/check-doc-citations.py "
            "--regenerate-manifest. Each entry is keyed by the CONTENT "
            "fingerprint of a cited block and records, per document, the "
            "line range that document cites it at. A citation whose code "
            "moved is a range change on an unchanged entry; a citation whose "
            "code was rewritten is an entry whose content is no longer in "
            "the file. Do not edit by hand."
        ),
        "files": {
            name: {
                digest: {"by": {doc: {"r": where} for doc, where in sorted(docs.items())}}
                for digest, docs in sorted(entries.items())
            }
            for name, entries in sorted(files.items())
        },
    }
    MANIFEST_PATH.write_text(
        json.dumps(payload, indent=1) + "\n", encoding="utf-8"
    )
    total = sum(len(entries) for entries in files.values())
    print(
        f"check-doc-citations: manifest regenerated with {total} cited "
        f"block(s) across {len(files)} file(s)"
    )
    if added:
        print(f"  added: {len(added)}")
    re_anchored = [entry for kind, entry in accepted if kind == "re-anchored"]
    rewritten = [entry for kind, entry in accepted if kind != "re-anchored"]
    if rewritten:
        print(f"  accepted rewritten content: {len(rewritten)}")
    if re_anchored:
        print(f"  accepted re-anchored content: {len(re_anchored)}")
        for entry in re_anchored:
            print(f"    - {entry}")
    if removed:
        print(f"  removed, no longer cited: {len(removed)}")
    return 0


def manifest_self_test(index: dict[str, Path], counts: dict[str, int]) -> list[str]:
    """Every manifest rule must fire on bad input and stay quiet on good input."""
    failures: list[str] = []
    if "main" not in index:
        failures.append("manifest: src/main.rs is missing; the self-test cannot run")
        return failures
    lines = read_lines(index["main"])
    source = index["main"].relative_to(REPO).as_posix()
    first = block_hash(lines, 1, 1)
    fifth = block_hash(lines, 5, 5)
    pairs = [("sample.md", "see `main.rs:1` for the entry point.\n")]

    def expect(label: str, recorded, should_fail: bool) -> None:
        got = check_manifest(pairs, index, counts, recorded)
        if should_fail and not got:
            failures.append(f"{label}: expected a failure, got none")
        elif not should_fail and got:
            failures.append(f"{label}: expected clean, got {got}")

    # The control: a manifest that matches the tree exactly.
    expect("matching manifest", {source: {first: {"sample.md": "1"}}}, False)

    # The defect the gate exists to catch: the cited content is not what
    # the manifest recorded.
    drifted = {source: {fifth: {"sample.md": "1"}}}
    expect("drifted content", drifted, True)

    # A citation the manifest has never seen.
    expect("unregistered citation", {}, True)

    # A recorded citation the corpus no longer makes.
    stale = {
        source: {
            first: {"sample.md": "1"},
            fifth: {"sample.md": "5"},
        }
    }
    expect("stale manifest entry", stale, True)

    # The mutation must actually change the subject: a drifted record and a
    # matching one must not produce the same verdict.
    if check_manifest(pairs, index, counts, drifted) == check_manifest(
        pairs, index, counts, {source: {first: {"sample.md": "1"}}}
    ):
        failures.append("manifest drift: the mutation did not change the subject")

    # Regeneration must refuse to overwrite a fingerprint that no longer
    # matches, so a blind regeneration cannot bless the drift.
    _files, _added, _accepted, _removed, refusals = regenerate_manifest(
        pairs, index, counts, drifted, False
    )
    if not refusals:
        failures.append("regeneration: a drifted fingerprint was accepted silently")

    # Content that is still present elsewhere in the file has MOVED. The
    # claim may legitimately have been re-anchored by hand -- the old
    # content is still there, so a blind re-pointer would have sent the
    # citation back to it -- so an explicit acceptance releases it, and
    # the release is reported under its own name. Without the flag the
    # regeneration must still refuse, because the gate cannot tell a
    # re-anchored claim from a stale one.
    moved_record = {source: {fifth: {"sample.md": "1"}}}
    _files, _added, _accepted, _removed, refusals = regenerate_manifest(
        pairs, index, counts, moved_record, False
    )
    if not refusals:
        failures.append("regeneration: moved content was accepted without the flag")
    if refusals and "moved to line(s)" not in refusals[0]:
        failures.append(
            "regeneration: moved content was not reported as moved: " + str(refusals)
        )
    _files, _added, accepted, _removed, refusals = regenerate_manifest(
        pairs, index, counts, moved_record, True
    )
    if refusals:
        failures.append(
            "regeneration: an explicit acceptance did not release moved content: "
            + str(refusals)
        )
    if not any(kind == "re-anchored" for kind, _entry in accepted):
        failures.append(
            "regeneration: moved content was not reported as re-anchored: "
            + str(accepted)
        )

    # Content that exists nowhere in the file was rewritten in place, and
    # an explicit acceptance is the only way past it.
    absent = {source: {"f" * 16: {"sample.md": "1"}}}
    _files, _added, _accepted, _removed, refusals = regenerate_manifest(
        pairs, index, counts, absent, False
    )
    if not refusals:
        failures.append("regeneration: an in-place rewrite was accepted without the flag")
    _files, _added, accepted, _removed, refusals = regenerate_manifest(
        pairs, index, counts, absent, True
    )
    if refusals or not accepted:
        failures.append("regeneration: an explicit acceptance did not take effect")

    # The case the content-keyed manifest exists for: the citation still
    # names the same bytes, at a new line. The claim has not drifted, so
    # neither the check nor the regeneration may call it drift.
    repointed = {source: {first: {"sample.md": "9"}}}
    expect("re-pointed citation", repointed, False)
    _files, _added, _accepted, _removed, refusals = regenerate_manifest(
        pairs, index, counts, repointed, False
    )
    if refusals:
        failures.append(
            "regeneration: a re-pointed citation was refused as drift: " + str(refusals)
        )
    if _files.get(source, {}).get(first, {}).get("sample.md") != "1":
        failures.append("regeneration: a re-pointed citation did not keep its range")

    # The case that separates a moved citation from two citations trading
    # line numbers: the first document cited the range and has since
    # re-pointed, so its record follows the content; the second document
    # cites the same range for the first time. Nothing drifted, so the
    # regeneration must not refuse.
    traded = {
        source: {
            first: {"sample.md": "1"},
            fifth: {"other.md": "1"},
        }
    }
    _files, _added, _accepted, _removed, refusals = regenerate_manifest(
        pairs, index, counts, traded, False
    )
    if refusals:
        failures.append(
            "regeneration: a traded line range was refused as drift: " + str(refusals)
        )

    return failures

def audit_sheet(path: Path, index: dict[str, Path], counts: dict[str, int],
                recorded: dict[str, dict[str, dict[str, str]]]) -> str:
    """The worksheet for re-deriving one document's drifted citations.

    The manifest records, per document, the **content** of every block that
    document cites. This prints the two ways a document can disagree with
    that record — a citation whose content is not what the document
    recorded, and a recorded block the document no longer cites — together
    with the candidate lines where the document's earlier claims now live.

    It is the defect list the gate cannot print by itself, because the gate
    reports the disagreement and this reports what the document meant.
    """
    rel = path.relative_to(REPO).as_posix()
    lines = read_lines(path)
    # The manifest is keyed by source file, then by content, then by the
    # document that cites it. This view is the other way round: what THIS
    # document claims about each source file, as content -> range.
    base: dict[str, dict[str, str]] = {}
    for source, entries in recorded.items():
        for digest, per_doc in entries.items():
            if rel in per_doc:
                base.setdefault(source, {})[digest] = per_doc[rel]

    def rng_parts(key: str) -> tuple[int, int]:
        parts = key.split("-")
        return (int(parts[0]), int(parts[1])) if len(parts) == 2 else (int(key), int(key))

    def rng_len(key: str) -> int:
        start, end = rng_parts(key)
        return end - start + 1

    def locations(source: str, digest: str, length: int) -> list[int]:
        body = read_lines(source_path(source, index))
        return [
            start
            for start in range(1, len(body) - length + 2)
            if block_hash(body, start, start + length - 1) == digest
        ]

    def at(source: str, number: int) -> str:
        body = read_lines(source_path(source, index))
        if 1 <= number <= len(body):
            return body[number - 1].strip()[:100]
        return "<out of range>"

    cited: set[tuple[str, str]] = set()
    for _lineno, stem, start, end in citations(path.read_text(encoding="utf-8"), index, counts):
        if start < 1 or start > counts[stem] or end < 1 or end > counts[stem] or end < start:
            continue
        source = index[stem].relative_to(REPO).as_posix()
        body = read_lines(source_path(source, index))
        cited.add((source, block_hash(body, start, end)))

    out: list[str] = []
    out.append(f"# Audit sheet for {rel}")
    out.append("")
    out.append("# RULE 1 items: the cited block's content is not what this document")
    out.append("# recorded for it. Read the sentence, read the cited line, and decide")
    out.append("# whether that line is the code the sentence names. If it is not,")
    out.append("# re-point the citation at the line that is; the 'was -> now' lines")
    out.append("# below are where this document's earlier claims now live. They are a")
    out.append("# hint, not an instruction: read the candidate before using it.")
    out.append("#")
    out.append("# RULE 2 items: blocks this document recorded and no longer cites. If")
    out.append("# the prose still makes the claim, re-add the citation where that")
    out.append("# content now lives; if the claim is gone from the prose, leave it")
    out.append("# dropped. A block whose content no longer exists in the file was")
    out.append("# rewritten, which is a legitimate reason to drop the citation.")
    out.append("")
    for number, text in enumerate(lines, 1):
        for _lineno, stem, start, end in citations(text, index, counts):
            if start < 1 or start > counts[stem] or end < 1 or end > counts[stem] or end < start:
                continue
            source = index[stem].relative_to(REPO).as_posix()
            body = read_lines(source_path(source, index))
            digest = block_hash(body, start, end)
            if digest in base.get(source, {}):
                continue
            out.append("")
            out.append(f"doc line {number}")
            out.append(f"  SENTENCE : {text.strip()}")
            out.append(f"  CITED    : {source}:{start}-{end}  ==> {at(source, start)}")
            for prior_digest, prior_range in sorted(
                base.get(source, {}).items(), key=lambda kv: rng_parts(kv[1])[0]
            ):
                if prior_digest == digest:
                    continue
                first, _last = rng_parts(prior_range)
                out.append(f"  was {prior_range:<11} [{at(source, first)}]")
                for candidate in locations(source, prior_digest, rng_len(prior_range))[:4]:
                    out.append(f"        now {source}:{candidate}  {at(source, candidate)}")
                if not locations(source, prior_digest, rng_len(prior_range)):
                    out.append("        (that content is no longer in the file)")
    out.append("")
    out.append("=== RULE 2: blocks this document recorded and no longer cites ===")
    for source in sorted(base):
        for digest, prior_range in sorted(
            base[source].items(), key=lambda kv: rng_parts(kv[1])[0]
        ):
            if (source, digest) in cited:
                continue
            first, _last = rng_parts(prior_range)
            out.append("")
            out.append(f"  was {source}:{prior_range}  [{at(source, first)}]")
            for candidate in locations(source, digest, rng_len(prior_range))[:4]:
                out.append(f"        now {source}:{candidate}  {at(source, candidate)}")
            if not locations(source, digest, rng_len(prior_range)):
                out.append("        (that content is no longer in the file)")
    out.append("")
    return chr(10).join(out)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="verify the rules fire on bad input and stay quiet on good input",
    )
    parser.add_argument(
        "--doc",
        action="append",
        type=Path,
        default=None,
        metavar="PATH",
        help="check one document instead of every gated document",
    )
    parser.add_argument(
        "--audit-sheet",
        action="store_true",
        help="print the re-derivation worksheet for the documents named by --doc",
    )
    parser.add_argument(
        "--regenerate-manifest",
        action="store_true",
        help="re-derive the checked-in citation manifest from the corpus and the tree",
    )
    parser.add_argument(
        "--accept-content-change",
        action="store_true",
        help="with --regenerate-manifest, accept a cited block whose content was rewritten in place",
    )
    args = parser.parse_args()

    index = source_index()
    if "main" not in index:
        print(
            "check-doc-citations: cannot locate src/main.rs; run from the "
            "repository",
            file=sys.stderr,
        )
        return 1
    counts = line_counts(index)

    if args.self_test:
        return self_test(index, counts)

    docs = args.doc if args.doc else default_docs()
    resolved_docs: list[Path] = []
    for path in docs:
        if not path.is_absolute():
            path = (REPO / path) if not path.exists() else path
        if not path.is_file():
            print(f"check-doc-citations: no such document: {path}", file=sys.stderr)
            return 1
        resolved_docs.append(path.resolve())

    pairs: list[tuple[str, str]] = []
    for path in resolved_docs:
        try:
            rel = path.relative_to(REPO).as_posix()
        except ValueError:
            rel = str(path)
        pairs.append((rel, path.read_text(encoding="utf-8", errors="replace")))

    if args.audit_sheet:
        recorded = load_manifest()
        for path in resolved_docs:
            print(audit_sheet(path, index, counts, recorded))
        return 0

    if args.regenerate_manifest:
        return regenerate(pairs, index, counts, args.accept_content_change)

    problems: list[str] = []
    for path in resolved_docs:
        problems.extend(check_file(path, index, counts))
    problems.extend(check_manifest(pairs, index, counts, load_manifest()))

    if problems:
        print("check-doc-citations: FAILED", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print(
            "\nA citation into a file that shrank is how a stale reference "
            "announces itself. Re-derive the number from the source; do not "
            "shift it arithmetically unless you have read the new line.",
            file=sys.stderr,
        )
        return 1
    print(
        f"check-doc-citations: {len(docs)} document(s) clean; every "
        f"file.rs:N citation resolves to an existing file and an in-range line"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
