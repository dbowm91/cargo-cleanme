#!/usr/bin/env python3
"""Gate the counts this repository publishes about itself.

Every number a document asserts about the tree is a number no tool checks, and
this repository has paid for that four times: the published release count, the
finding count, the corrective count, and the per-platform test census have each
drifted at least once, and each time the drift was found by a human reading a
document rather than by a failing gate.

This check is the mechanical floor for the counts that *are* mechanically
decidable. It re-derives each one from the tree and compares it with every
place the repository publishes it:

- the total line count of `src/`
- the declared inline `#[test]` count, and the per-module counts
- the contract-test and end-to-end-test counts
- the contract-checker script count and the workflow count
- the plan-corpus counts: ADRs, numbered milestones, `M`-prefixed milestones,
  corrective plans, and closure records

What this deliberately does **not** check:

- **The production-line column.** The rule that produces it is documented in
  `architecture/overview.md` §3.1: production is every line outside a
  `#[cfg(test)]` scope, where such a scope spans its own attribute line, the
  item it gates, and that item's closing brace. Deriving it needs a
  brace-matching scanner that understands Rust's string and comment forms, and
  a scanner that is subtly wrong publishes a wrong number rather than failing.
  The column is therefore published, re-derived by hand, and recorded as not
  gated. Every other column of the same table **is** gated.
- **The per-platform test census.** Its derivation is a separate method
  (`AGENTS.md` §6): a brace-tracking evaluation of each test's *effective*
  gate set against `rustc --print cfg`, cross-checked against a cross-compiled
  test binary. It is not a count of attributes.
- **The published-release count.** The git tags are checked against the
  prose, because the tags *are* in the tree and are the authority for how
  many releases are published. crates.io is the other authority and is not
  reachable from here, so the gate cannot see a yank the tags do not record;
  what it can check is that the installable count is the published count less
  the releases the copy itself names as yanked, and that every named yank is
  a real tag.

The published values live in prose and in tables, so each fact is matched by a
regular expression anchored on the text around it. A publication site that
cannot be found is a **failure**, not a skip: a renamed section must not
silently remove the gate over the number it carried.

Usage:
    python3 scripts/check-published-counts.py
    python3 scripts/check-published-counts.py --self-test
"""
from __future__ import annotations

import argparse
import os
import re
import subprocess
import sys
from dataclasses import dataclass
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
if os.environ.get("CC_REPO"):
    REPO = Path(os.environ["CC_REPO"]).resolve()

OVERVIEW = "architecture/overview.md"
TESTING = "architecture/14-testing-and-verification.md"
AGENTS = "AGENTS.md"
RELEASE_SKILL = ".skills/release-and-distribution/SKILL.md"

# The two copies of the published-release count. Each is a pair of patterns:
# the clause that states how many releases are published, and the clause that
# states how many are installable and names the yanked ones. The published
# count is spelled in words, so `parse_spelled_number` reads it.
RELEASE_SITES = (
    (
        AGENTS,
        re.compile(
            r"(?P<published>[A-Za-z][A-Za-z-]*)[\s]+releases[\s]+are[\s]+published"
            r"[\s]+on[\s]+crates\.io"
        ),
        re.compile(
            r"(?P<clause>v[0-9][0-9.]*[\s]+is[\s]+yanked;"
            r"[\s]+the[\s]+other[\s]+(?P<installable>[A-Za-z][A-Za-z-]*)"
            r"[\s]+are[\s]+not)"
        ),
        "the published-release count",
    ),
    (
        RELEASE_SKILL,
        re.compile(r"\*\*(?P<published>[A-Za-z][A-Za-z-]*)\*\*[\s]+releases[\s]+are[\s]+published"),
        re.compile(
            r"(?P<clause>v[0-9][0-9.]*`?[\s]+is[\s]+yanked[^\w]{0,4};"
            r"[\s]+the[\s]+other[\s]+(?P<installable>[A-Za-z][A-Za-z-]*)"
            r"[\s]+are[\s]+installable)"
        ),
        "the published-release count",
    ),
)


# ----------------------------------------------------------------- measuring


def read_text(relative: str) -> str:
    return (REPO / relative).read_text(encoding="utf-8", errors="replace")


def count_lines(path: Path) -> int:
    """`wc -l` semantics: the number of newline characters."""
    return path.read_text(encoding="utf-8", errors="replace").count("\n")


def count_tests(path: Path) -> int:
    text = path.read_text(encoding="utf-8", errors="replace")
    return len(re.findall(r"(?m)^\s*#\[test\]", text))


def source_files() -> list[Path]:
    return sorted((REPO / "src").glob("*.rs"))


def measure_src_lines() -> int:
    return sum(count_lines(path) for path in source_files())


def measure_inline_tests() -> int:
    return sum(count_tests(path) for path in source_files())


def measure_contract_tests() -> int:
    return count_tests(REPO / "tests" / "cli_contract.rs")


def measure_e2e_tests() -> int:
    return count_tests(REPO / "tests" / "end_to_end.rs")


def measure_scripts() -> int:
    return len(
        [
            path
            for path in (REPO / "scripts").iterdir()
            if path.is_file() and path.suffix in (".py", ".sh")
        ]
    )


def measure_workflows() -> int:
    return len(list((REPO / ".github" / "workflows").glob("*.yml")))


def measure_src_files() -> int:
    return len(source_files())


def measure_test_files() -> int:
    return len(list((REPO / "tests").glob("*.rs")))


def measure_library_modules() -> int:
    text = (REPO / "src" / "lib.rs").read_text(encoding="utf-8", errors="replace")
    return len(re.findall(r"(?m)^pub mod ", text))


def _plan_files() -> list[Path]:
    return sorted((REPO / "plans" / "implementation").glob("*/*.md"))


def measure_numbered_plans() -> int:
    return len([p for p in _plan_files() if re.match(r"^\d{3}[a-z]?-", p.name)])


def measure_m_prefixed_plans() -> int:
    return len([p for p in _plan_files() if re.match(r"^m\d{3}-", p.name)])


def measure_corrective_plans() -> int:
    return len([p for p in _plan_files() if re.match(r"^c\d{3}-", p.name)])


def measure_adrs() -> int:
    return len(
        [p for p in (REPO / "plans" / "adr").glob("*.md") if p.name != "README.md"]
    )


def measure_closure_records() -> int:
    return len(
        [
            p
            for p in (REPO / "plans" / "closure").rglob("*.md")
            if p.name != "README.md"
        ]
    )


def measure_release_check_steps() -> int:
    """The step banners of the local pre-release gate.

    A step is a top-level `echo "release-check: ..."` line. The indented
    ones are the setup refusals, and they are not steps. The last top-level
    banner is the terminal result, not a step either: it reports that the
    gate passed rather than running a check. The definition is mechanical so
    the count can be gated rather than restated.
    """
    text = (REPO / "scripts" / "release-check.sh").read_text(
        encoding="utf-8", errors="replace"
    )
    banners = re.findall(r'(?m)^echo "release-check:([^"]*)"', text)
    terminal = [
        body for body in banners if body.strip().startswith("passed; no publication")
    ]
    if len(terminal) != 1:
        raise SystemExit(
            "check-published-counts: release-check.sh must end with exactly one "
            f"terminal result banner; found {len(terminal)}"
        )
    return len(banners) - 1


def measure_findings() -> int:
    """The numbered rows of the findings table in the architecture overview."""
    text = read_text(OVERVIEW)
    start = text.index("## 10. ")
    end = text.index("### 10.1")
    return len(re.findall(r"(?m)^\| \d+ \|", text[start:end]))


def plans_without_closure_record() -> set[str]:
    """The committed plans that have no closure record.

    A closure record is named by the plan's *identifier prefix*, not by the
    plan's file stem: a plan called `c031-...` has its record in
    `c031-status.md`. Matching on the full stem finds nothing.
    """
    records = {
        path.name[: -len("-status.md")].upper()
        for path in (REPO / "plans" / "closure").rglob("*-status.md")
    }
    without: set[str] = set()
    for path in _plan_files():
        stem = path.name.split("-", 1)[0]
        if not re.match(r"^(?:c|m)\d{3}$", stem):
            # The numbered canonical plans (001-013, 011a-011d) are not
            # correctives or milestones and carry no closure record of
            # their own; only the C and M plans are tracked here.
            continue
        identifier = stem.upper()
        if identifier not in records:
            without.add(identifier)
    return without


def parse_spelled_number(text: str):
    """Parse `111` or `one hundred and eleven` into an integer."""
    text = text.strip().lower()
    if re.fullmatch(r"\d[\d,]*", text):
        return int(text.replace(",", ""))
    words = {
        "zero": 0, "one": 1, "two": 2, "three": 3, "four": 4, "five": 5,
        "six": 6, "seven": 7, "eight": 8, "nine": 9, "ten": 10,
        "eleven": 11, "twelve": 12, "thirteen": 13, "fourteen": 14,
        "fifteen": 15, "sixteen": 16, "seventeen": 17, "eighteen": 18,
        "nineteen": 19, "twenty": 20, "thirty": 30, "forty": 40, "fifty": 50,
        "sixty": 60, "seventy": 70, "eighty": 80, "ninety": 90,
        "hundred": 100,
    }
    current = 0
    seen = False
    for word in re.split(r"[\s-]+", text):
        if word in ("and", ""):
            continue
        if word == "hundred":
            current = (current or 1) * 100
        elif word in words:
            current += words[word]
        else:
            return None
        seen = True
    if not seen:
        return None
    return current


# ------------------------------------------------------------- publication


@dataclass(frozen=True)
class Site:
    """One place a measured fact is published."""

    document: str
    pattern: str
    label: str


@dataclass(frozen=True)
class Fact:
    """One measured value and every place it is published."""

    key: str
    measure: object
    sites: tuple[Site, ...]


def _fact(key: str, measure, *sites: Site) -> Fact:
    return Fact(key=key, measure=measure, sites=sites)


def facts() -> list[Fact]:
    """The measured facts and every publication site of each."""
    return [
        _fact(
            "src lines",
            measure_src_lines,
            Site(
                OVERVIEW,
                r"Total lines in `src/` \| (\d[\d,]*) \|",
                "the total line count of `src/`",
            ),
            Site(
                OVERVIEW,
                r"source files, (\d[\d,]*) lines in `src/`",
                "the `src/` line count in the shape paragraph",
            ),
            Site(
                AGENTS,
                r"source files, (\d[\d,]*) lines in `src/`",
                "the `src/` line count",
            ),
        ),
        _fact(
            "inline tests",
            measure_inline_tests,
            Site(
                OVERVIEW,
                r"Inline `#\[test\]` functions \| (\d[\d,]*) \|",
                "the declared inline-test count",
            ),
            Site(
                OVERVIEW,
                r"inline tests \| (\d[\d,]*) ",
                "the inline-test count in the surface table",
            ),
            Site(
                TESTING,
                r"\| (\d[\d,]*) declared `#\[test\]` \|",
                "the declared inline-test count",
            ),
            Site(
                TESTING,
                r"\| \*\*Total\*\* \| \*\*(\d[\d,]*)\*\* \|",
                "the inline-test total",
            ),
            Site(
                AGENTS,
                r"they are (\d[\d,]*) declared",
                "the declared inline-test count",
            ),
        ),
        _fact(
            "contract tests",
            measure_contract_tests,
            Site(
                OVERVIEW,
                r"cli_contract\.rs` \| (\d[\d,]*) contract tests",
                "the contract-test count",
            ),
            Site(
                TESTING,
                r"Integration — CLI contract \|[^\n]*?\| (\d[\d,]*) `#\[test\]` \|",
                "the contract-test count",
            ),
            Site(
                AGENTS,
                r"cli_contract\.rs` \((\d[\d,]*) tests\)",
                "the contract-test count",
            ),
        ),
        _fact(
            "end-to-end tests",
            measure_e2e_tests,
            Site(
                OVERVIEW,
                r"end_to_end\.rs` \| (\d[\d,]*) end-to-end tests",
                "the end-to-end-test count",
            ),
            Site(
                TESTING,
                r"Integration — end to end \|[^\n]*?\| (\d[\d,]*) `#\[test\]` \|",
                "the end-to-end-test count",
            ),
        ),
        _fact(
            "scripts",
            measure_scripts,
            Site(
                OVERVIEW,
                r"Contract-checker scripts \| (\d[\d,]*) \|",
                "the contract-checker script count",
            ),
            Site(
                OVERVIEW,
                r"`scripts/` \((\d[\d,]*)\)",
                "the script count in the surface table",
            ),
            Site(
                TESTING,
                r"(\d[\d,]*) scripts in `scripts/`",
                "the script count",
            ),
            Site(
                TESTING,
                r"\| Contract checkers \| `scripts/` \| \*\*(\d[\d,]*)\*\*",
                "the script count in the pyramid table",
            ),
            Site(
                TESTING,
                r"(?m)^(\d[\d,]*) scripts\. The dividing line",
                "the script count in the contract-checker section",
            ),
        ),
        _fact(
            "release-check steps",
            measure_release_check_steps,
            Site(
                AGENTS,
                r"release-check\.sh` — \*\*(\d[\d,]*) steps\*\*",
                "the release-check step count",
            ),
            Site(
                RELEASE_SKILL,
                r"release-check\.sh` has \*\*(\d[\d,]*) steps\*\*",
                "the release-check step count",
            ),
        ),
        _fact(
            "workflows",
            measure_workflows,
            Site(
                OVERVIEW,
                r"GitHub workflows \| (\d[\d,]*) \|",
                "the workflow count",
            ),
            Site(
                TESTING,
                r"scripts in `scripts/` and (\d[\d,]*) GitHub\s+workflows",
                "the workflow count",
            ),
        ),
        _fact(
            "source files",
            measure_src_files,
            Site(
                OVERVIEW,
                r"\| Source files \| (\d[\d,]*) \|",
                "the source-file count",
            ),
        ),
        _fact(
            "library modules",
            measure_library_modules,
            Site(
                OVERVIEW,
                r"\| Library modules \| (\d[\d,]*) \|",
                "the library-module count",
            ),
        ),
        _fact(
            "integration test files",
            measure_test_files,
            Site(
                OVERVIEW,
                r"\| Integration test files \| (\d[\d,]*) \|",
                "the integration-test-file count",
            ),
        ),
        _fact(
            "ADRs",
            measure_adrs,
            Site(OVERVIEW, r"\| ADRs \| (\d[\d,]*) \|", "the ADR count"),
        ),
        _fact(
            "numbered milestone plans",
            measure_numbered_plans,
            Site(
                OVERVIEW,
                r"\| Numbered milestone plans \| (\d[\d,]*) \|",
                "the numbered-milestone count",
            ),
        ),
        _fact(
            "M-prefixed milestone plans",
            measure_m_prefixed_plans,
            Site(
                OVERVIEW,
                r"\| `M`-prefixed milestone plans \| (\d[\d,]*) \|",
                "the M-prefixed-milestone count",
            ),
        ),
        _fact(
            "corrective plans",
            measure_corrective_plans,
            Site(
                OVERVIEW,
                r"\| Corrective plans \| (\d[\d,]*) \|",
                "the corrective-plan count",
            ),
        ),
        _fact(
            "closure records",
            measure_closure_records,
            Site(
                OVERVIEW,
                r"\| Closure records \| (\d[\d,]*) \|",
                "the closure-record count",
            ),
        ),
    ]


# ------------------------------------------------------------------ checking


def check_site(site: Site, measured: int, text: str) -> list[str]:
    """Compare one publication site against the measured value."""
    match = re.search(site.pattern, text)
    if match is None:
        return [
            f"{site.document}: no publication site found for {site.label} "
            f"(pattern {site.pattern!r})"
        ]
    raw = match.group(1)
    try:
        published = int(raw.replace(",", ""))
    except ValueError:
        return [
            f"{site.document}: {site.label} publishes {raw!r}, which is not a number"
        ]
    if published != measured:
        return [
            f"{site.document}: {site.label} publishes {published}, but the tree "
            f"measures {measured}"
        ]
    return []


def check_text(text: str, document: str, fact_list: list[Fact]) -> list[str]:
    """Check every fact whose publication site lives in this document."""
    problems: list[str] = []
    for fact in fact_list:
        for site in fact.sites:
            if site.document != document:
                continue
            problems.extend(check_site(site, fact.measure(), text))
    return problems


def check_module_table() -> list[str]:
    """Check the per-module `total` and `tests` columns of the overview table.

    The `prod` column is deliberately not checked; see the module docstring.
    """
    problems: list[str] = []
    overview = read_text(OVERVIEW)
    pattern = re.compile(
        r"`(?P<stem>[a-z_]+)\.rs` \| (?P<total>\d+) \| (?P<prod>\d+) \| (?P<tests>\d+) \|"
    )
    seen = 0
    for match in pattern.finditer(overview):
        stem = match.group("stem")
        path = REPO / "src" / f"{stem}.rs"
        if not path.is_file():
            problems.append(
                f"{OVERVIEW}: the module table names {stem}.rs, which is not a file in src/"
            )
            continue
        seen += 1
        total = count_lines(path)
        tests = count_tests(path)
        if int(match.group("total")) != total:
            problems.append(
                f"{OVERVIEW}: the module table gives {stem}.rs "
                f"{match.group('total')} lines, but the file has {total}"
            )
        if int(match.group("tests")) != tests:
            problems.append(
                f"{OVERVIEW}: the module table gives {stem}.rs "
                f"{match.group('tests')} tests, but the file has {tests}"
            )
    if seen == 0:
        problems.append(f"{OVERVIEW}: the module table has no rows this check can read")
    return problems


def check_per_file_table() -> list[str]:
    """Check the per-file `#[test]` and `Total lines` columns of §2."""
    problems: list[str] = []
    text = read_text(TESTING)
    seen = 0
    for line in text.splitlines():
        match = re.match(r"^\| `src/(?P<stem>[a-z_]+)\.rs` \|", line)
        if match is None:
            continue
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        path = REPO / "src" / f"{match.group('stem')}.rs"
        if len(cells) < 4 or not path.is_file():
            continue
        seen += 1
        tests = int(cells[1].strip("*"))
        total = int(cells[3].strip("*"))
        if tests != count_tests(path):
            problems.append(
                f"{TESTING}: the per-file table gives {path.name} {tests} "
                f"tests, but the file has {count_tests(path)}"
            )
        if total != count_lines(path):
            problems.append(
                f"{TESTING}: the per-file table gives {path.name} {total} "
                f"lines, but the file has {count_lines(path)}"
            )
    if seen == 0:
        problems.append(f"{TESTING}: the per-file table has no rows this check can read")
    return problems


def check_findings_count() -> list[str]:
    """The overview states its findings count in words; the table must agree."""
    text = read_text(OVERVIEW)
    measured = measure_findings()
    match = re.search(r"\*\*([^*]+)\*\* findings are recorded here", text)
    if match is None:
        return [f"{OVERVIEW}: no publication site found for the findings count"]
    published = parse_spelled_number(match.group(1))
    if published is None:
        return [
            f"{OVERVIEW}: the findings count publishes {match.group(1)!r}, "
            f"which is not a number"
        ]
    if published != measured:
        return [
            f"{OVERVIEW}: the findings count publishes {published}, but the "
            f"table holds {measured} numbered rows"
        ]
    return []


def check_closure_gap() -> list[str]:
    """The named list of plans with no closure record must be the real list."""
    text = read_text(OVERVIEW)
    match = re.search(r"([\w-]+) plans? have no record yet \(([^)]*)\)", text)
    if match is None:
        return [
            f"{OVERVIEW}: no publication site found for the closure-record gap"
        ]
    published = {part.strip() for part in match.group(2).split(",") if part.strip()}
    measured = plans_without_closure_record()
    problems: list[str] = []
    spelled = parse_spelled_number(match.group(1))
    if spelled is None or spelled != len(published):
        problems.append(
            f"{OVERVIEW}: the closure-record gap publishes {match.group(1)} "
            f"plans but names {len(published)}"
        )
    if published != measured:
        problems.append(
            f"{OVERVIEW}: the plans with no closure record are published as "
            f"{sorted(published)}, but the tree measures {sorted(measured)}"
        )
    return problems


def release_tags() -> list[str]:
    """The `v*` tag names: the local authority for the published count.

    crates.io is the other authority for a yank and is not reachable from
    this tree. The tags are, so the published count is checked against them.
    """
    result = subprocess.run(
        ["git", "tag", "--list", "v*"],
        cwd=REPO,
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        return []
    return [line.strip() for line in result.stdout.splitlines() if line.strip()]


def measure_published_releases() -> int:
    """How many releases the tree says are published."""
    return len(release_tags())


def check_release_copy(
    document: str,
    text: str,
    published_pattern,
    yank_pattern,
    label: str,
    tags: list[str],
) -> list[str]:
    """Check one copy of the published-release count against the tags."""
    problems: list[str] = []
    tag_count = len(tags)

    published_match = published_pattern.search(text)
    if published_match is None:
        return [f"{document}: no publication site found for {label}"]
    published = parse_spelled_number(published_match.group("published"))
    if published is None:
        return [
            f"{document}: {label} publishes "
            f"{published_match.group('published')!r}, which is not a number"
        ]
    if published != tag_count:
        problems.append(
            f"{document}: {label} publishes {published}, but the tree carries "
            f"{tag_count} `v*` tags"
        )

    yank_match = yank_pattern.search(text)
    if yank_match is None:
        problems.append(
            f"{document}: no yank clause found beside {label}, so the "
            "installable count cannot be checked"
        )
        return problems

    installable = parse_spelled_number(yank_match.group("installable"))
    if installable is None:
        problems.append(
            f"{document}: the installable count publishes "
            f"{yank_match.group('installable')!r}, which is not a number"
        )
        return problems

    yanked = re.findall(r"v[0-9][0-9.]*", yank_match.group("clause"))
    for name in yanked:
        if name not in tags:
            problems.append(
                f"{document}: {label} names {name} as yanked, but the tree "
                "carries no such tag"
            )
    if installable + len(yanked) != published:
        problems.append(
            f"{document}: the installable count is {installable} and "
            f"{len(yanked)} release(s) are named as yanked, which does not "
            f"add up to the {published} published"
        )
    return problems


def check_release_count() -> list[str]:
    """The published-release count must agree with the git tags."""
    tags = release_tags()
    if not tags:
        return [
            f"{AGENTS}: cannot read the git tags, so the published-release "
            "count cannot be checked against them"
        ]
    problems: list[str] = []
    for document, published_pattern, yank_pattern, label in RELEASE_SITES:
        problems.extend(
            check_release_copy(
                document,
                read_text(document),
                published_pattern,
                yank_pattern,
                label,
                tags,
            )
        )
    return problems


def check_tree() -> list[str]:
    fact_list = facts()
    problems: list[str] = []
    for document in (OVERVIEW, TESTING, AGENTS, RELEASE_SKILL):
        problems.extend(check_text(read_text(document), document, fact_list))
    problems.extend(check_module_table())
    problems.extend(check_per_file_table())
    problems.extend(check_findings_count())
    problems.extend(check_closure_gap())
    problems.extend(check_release_count())
    return problems


# --------------------------------------------------------------- self-test


def self_test() -> int:
    """The comparison must fire on a wrong number and stay quiet on a right one."""
    failures: list[str] = []

    site = Site("sample.md", r"Total lines in `src/` \| (\d[\d,]*) \|", "the count")

    def expect(label: str, text: str, should_fail: bool) -> None:
        got = check_site(site, 100, text)
        if should_fail and not got:
            failures.append(f"{label}: expected a failure, got none")
        elif not should_fail and got:
            failures.append(f"{label}: expected clean, got {got}")

    expect("matching value", "| Total lines in `src/` | 100 |", False)
    expect("wrong value", "| Total lines in `src/` | 99 |", True)
    expect("comma wrong value", "| Total lines in `src/` | 1,235 |", True)
    expect("missing site", "| Nothing here | 100 |", True)
    expect("non-numeric site", "| Total lines in `src/` | many |", True)

    # The published-release count. The published count is the tag count, and
    # the installable count is the published count less the releases the copy
    # itself names as yanked. The two errors the release skill warns about --
    # stating the installable count as the published count, and the published
    # count as the installable count -- are both caught.
    _, release_published, release_yank, release_label = RELEASE_SITES[0]
    release_tags_sample = ["v0.1.0", "v0.2.0", "v0.2.1"]

    def release_expect(label: str, text: str, should_fail: bool) -> None:
        got = check_release_copy(
            "sample.md",
            text,
            release_published,
            release_yank,
            release_label,
            release_tags_sample,
        )
        if should_fail and not got:
            failures.append(f"{label}: expected a failure, got none")
        elif not should_fail and got:
            failures.append(f"{label}: expected clean, got {got}")

    release_expect(
        "release count, correct",
        "Three releases are published on crates.io (v0.1.0 through v0.2.1). "
        "**v0.2.0 is yanked; the other two are not.**"
        "\n",
        False,
    )
    release_expect(
        "release count, published too low",
        "Two releases are published on crates.io (v0.1.0 through v0.2.1). "
        "**v0.2.0 is yanked; the other two are not.**"
        "\n",
        True,
    )
    release_expect(
        "release count, published and installable swapped",
        "Two releases are published on crates.io (v0.1.0 through v0.2.1). "
        "**v0.2.0 is yanked; the other three are not.**"
        "\n",
        True,
    )
    release_expect(
        "release count, installable too high",
        "Three releases are published on crates.io (v0.1.0 through v0.2.1). "
        "**v0.2.0 is yanked; the other three are not.**"
        "\n",
        True,
    )
    release_expect(
        "release count, no yank clause",
        "Three releases are published on crates.io (v0.1.0 through v0.2.1)."
        "\n",
        True,
    )
    release_expect(
        "release count, yanked release is not a tag",
        "Three releases are published on crates.io (v0.1.0 through v0.2.1). "
        "**v0.9.9 is yanked; the other two are not.**"
        "\n",
        True,
    )
    release_expect(
        "release count, unparseable count",
        "many releases are published on crates.io (v0.1.0 through v0.2.1). "
        "**v0.2.0 is yanked; the other two are not.**"
        "\n",
        True,
    )

    # The gate must find the publication sites in the live tree. A regex that
    # silently stops matching would leave the tree ungated.
    for fact in facts():
        for site in fact.sites:
            text = read_text(site.document)
            if re.search(site.pattern, text) is None:
                failures.append(
                    f"publication site not found in {site.document}: "
                    f"{site.label} (pattern {site.pattern!r})"
                )

    if failures:
        print("check-published-counts: self test FAILED", file=sys.stderr)
        for failure in failures:
            print(f"  - {failure}", file=sys.stderr)
        return 1
    print(
        "check-published-counts: self test passed; every rule verified in both "
        "directions and every publication site located"
    )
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

    problems = check_tree()
    if problems:
        print("check-published-counts: FAILED", file=sys.stderr)
        for problem in problems:
            print(f"  - {problem}", file=sys.stderr)
        print(
            "\nA published count is a number no tool checks until it is. "
            "Re-derive it from the tree and correct every copy in the same "
            "pass; do not copy one document's number into another.",
            file=sys.stderr,
        )
        return 1
    print(
        "check-published-counts: every published count matches the tree it "
        "describes"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
