#!/usr/bin/env python3
"""Prove the product installer wrappers are a projection of the Eggpack contract.

Eggpack owns the published target matrix, asset names, and checksum sidecars
(`release/eggpack/distribution.toml`). The product-owned wrappers in
`packaging/` own latest/exact version selection, integrity and identity
verification, destination scope, and the Cargo fallback policy. The danger is
that a wrapper quietly becomes a *second* release schema that can disagree
with the contract.

This check extracts the host-to-target mapping each wrapper actually
implements and compares it to the contract:

  * every contracted triple must be reachable from some recognized host;
  * the wrapper must not reference a triple the contract does not publish;
  * the asset name each wrapper builds must be derived from the product and the
    target, in that order;
  * the hosts the wrapper routes to the Cargo fallback must be hosts the
    contract deliberately omits, and must be documented as such;
  * both wrappers must be present, the POSIX one executable, and neither may
    escalate privilege or bypass TLS verification.

The M010A plan's companion `scripts/check-release-contract.py` owns the
producer/workflow/package invariants; this file owns the wrapper invariants
that only exist once M010B lands the wrappers.

Usage:
    python3 scripts/check-installer-contract.py
    python3 scripts/check-installer-contract.py --self-test

The self-test is not optional. A green run of this file is a statement about
the current tree; it is not a statement that the file can still detect the
defect classes above. C022 exists because this was the only contract checker in
the repository whose green was never demonstrated in the failing direction --
and this repository has closed milestones on tests that passed for the wrong
reason often enough that "the tree happens to pass" is not evidence.
"""
from __future__ import annotations

import argparse
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

# Hosts the wrappers recognize but for which no prebuilt binary is published.
# These are the only families allowed to fall back to Cargo, and the README must
# say so. Keep in sync with the contract's own documented omission.
CARGO_ONLY_FAMILIES = {"armv7"}


def contracted(root: Path) -> tuple[str, dict[str, str], dict[str, str]]:
    with (root / "release/eggpack/distribution.toml").open("rb") as handle:
        contract = tomllib.load(handle)
    product = contract["product"]["id"]
    assets: dict[str, str] = {}
    install_names: dict[str, str] = {}
    for entry in contract["targets"]:
        triple = entry["triple"]
        assets[triple] = (
            entry["asset"]["asset"].replace("{product}", product).replace("{target}", triple)
        )
        install_names[triple] = entry["asset"]["install"].replace("{product}", product)
    return product, assets, install_names


def posix_mapping(text: str) -> tuple[set[str], set[str]]:
    """Return (published triples, Cargo-only families) from install.sh."""
    # `case "$os_family:$arch_family" in` ... `esac`, mapping each key to either a
    # contracted triple or the empty string meaning "no prebuilt binary".
    block = re.search(
        r'case "\$os_family:\$arch_family" in(.*?)\n\s*esac', text, re.DOTALL
    )
    if block is None:
        return set(), set()
    published: set[str] = set()
    fallback: set[str] = set()
    for line in block.group(1).splitlines():
        match = re.match(r"\s*([a-z0-9]+):([a-z0-9]+)\)\s*TARGET=\"([^\"]*)\"", line)
        if match is None:
            continue
        _, _, target = match.groups()
        if target:
            published.add(target)
        else:
            fallback.add(match.group(2))
    return published, fallback


def powershell_mapping(text: str) -> set[str]:
    """Return the triples install.ps1 can select."""
    return set(re.findall(r"\$target\s*=\s*'([a-z0-9_]+(?:-[a-z0-9_]+)+)'", text))


def git_recorded_mode(root: Path) -> str:
    """The exec bit git recorded for the POSIX wrapper, if this is a checkout.

    A Windows checkout has no exec bit, so ask git for the recorded mode and
    fall back to the filesystem. The recorded mode is the durable fact: a
    `curl | sh` install does not depend on it, but every other consumer does.
    """
    try:
        git_mode = subprocess.run(
            [
                "git",
                "ls-files",
                "-s",
                "--",
                str((root / "packaging/install.sh").relative_to(root)),
            ],
            capture_output=True,
            text=True,
            check=False,
            cwd=str(root),
        ).stdout.split()
    except OSError:
        return ""
    return git_mode[0] if git_mode else ""


def _blank_span(chars: list[str], start: int, end: int) -> None:
    """Blank a source span while preserving its newlines."""
    for index in range(start, min(end, len(chars))):
        if chars[index] != "\n":
            chars[index] = " "


def _strip_posix(text: str) -> str:
    """Blank POSIX comments and heredoc bodies outside quoted strings."""
    out = list(text)
    size = len(text)
    index = 0
    quote: str | None = None
    escaped = False
    arithmetic_depth = 0
    pending_heredocs: list[tuple[str, bool]] = []
    while index < size:
        char = text[index]
        if quote is not None:
            if escaped:
                escaped = False
            elif char == "\\" and quote == '"':
                escaped = True
            elif char == quote:
                quote = None
            index += 1
            continue
        if char == "\\":
            index += 2
            continue
        if char in ("'", '"'):
            quote = char
            index += 1
            continue
        if char == "#" and (
            index == 0 or text[index - 1].isspace() or text[index - 1] in "(;|&"
        ):
            end = text.find("\n", index)
            if end == -1:
                end = size
            _blank_span(out, index, end)
            index = end
            continue
        if char == "$" and text.startswith("$((", index):
            arithmetic_depth += 1
            index += 3
            continue
        if (
            arithmetic_depth > 0
            and char == ")"
            and index + 1 < size
            and text[index + 1] == ")"
        ):
            arithmetic_depth -= 1
            index += 2
            continue
        if arithmetic_depth == 0 and char == "<" and text.startswith("<<", index):
            if text.startswith("<<<", index):
                index += 3
                continue
            cursor = index + 2
            strip_tabs = False
            if cursor < size and text[cursor] == "-":
                strip_tabs = True
                cursor += 1
            while cursor < size and text[cursor] in " \t":
                cursor += 1
            delimiter: list[str] = []
            while cursor < size and text[cursor] not in " \t\r\n;|&<>()":
                current = text[cursor]
                if current in ("'", '"'):
                    marker = current
                    cursor += 1
                    while cursor < size and text[cursor] != marker:
                        if marker == '"' and text[cursor] == "\\" and cursor + 1 < size:
                            delimiter.append(text[cursor + 1])
                            cursor += 2
                            continue
                        delimiter.append(text[cursor])
                        cursor += 1
                    if cursor < size:
                        cursor += 1
                elif current == "\\" and cursor + 1 < size:
                    delimiter.append(text[cursor + 1])
                    cursor += 2
                else:
                    delimiter.append(current)
                    cursor += 1
            if delimiter:
                pending_heredocs.append(("".join(delimiter), strip_tabs))
            index = cursor
            continue
        if char == "\n" and pending_heredocs:
            index += 1
            for delimiter, strip_tabs in pending_heredocs:
                while index < size:
                    line_end = text.find("\n", index)
                    if line_end == -1:
                        line_end = size
                    line = text[index:line_end]
                    candidate = line[:-1] if line.endswith("\r") else line
                    comparison = candidate.lstrip("\t") if strip_tabs else candidate
                    _blank_span(out, index, line_end)
                    index = line_end + 1 if line_end < size else size
                    if comparison == delimiter:
                        break
            pending_heredocs = []
            continue
        index += 1
    return "".join(out)


def _strip_powershell(text: str) -> str:
    """Blank PowerShell comments and here-string bodies outside quoted strings."""
    out = list(text)
    size = len(text)
    index = 0
    quote: str | None = None
    while index < size:
        char = text[index]
        if quote is not None:
            if quote == "'":
                if char == "'":
                    if index + 1 < size and text[index + 1] == "'":
                        index += 2
                        continue
                    quote = None
                index += 1
                continue
            if char == "`":
                index += 2
                continue
            if char == '"':
                if index + 1 < size and text[index + 1] == '"':
                    index += 2
                    continue
                quote = None
            index += 1
            continue
        if char == "`":
            index += 2
            continue
        if char == "<" and index + 1 < size and text[index + 1] == "#":
            depth = 1
            cursor = index + 2
            while cursor < size and depth > 0:
                if text.startswith("<#", cursor):
                    depth += 1
                    cursor += 2
                elif text.startswith("#>", cursor):
                    depth -= 1
                    cursor += 2
                else:
                    cursor += 1
            _blank_span(out, index, cursor)
            index = cursor
            continue
        if char == "#":
            end = text.find("\n", index)
            if end == -1:
                end = size
            _blank_span(out, index, end)
            index = end
            continue
        if char == "@" and index + 1 < size and text[index + 1] in ("'", '"'):
            marker = text[index + 1]
            cursor = index + 2
            while cursor < size and text[cursor] in " \t":
                cursor += 1
            if cursor < size and text[cursor] in "\r\n":
                if text[cursor] == "\r" and cursor + 1 < size and text[cursor + 1] == "\n":
                    body = cursor + 2
                else:
                    body = cursor + 1
                closing = marker + "@"
                scan = body
                closing_end: int | None = None
                while scan <= size:
                    line_end = text.find("\n", scan)
                    if line_end == -1:
                        line_end = size
                    line = text[scan:line_end]
                    offset = line.find(closing)
                    if offset != -1 and line[:offset].strip() == "":
                        closing_end = scan + offset + len(closing)
                        break
                    if line_end == size:
                        break
                    scan = line_end + 1
                if closing_end is not None:
                    _blank_span(out, index, closing_end)
                    index = closing_end
                    continue
            index += 1
            continue
        if char in ("'", '"'):
            quote = char
            index += 1
            continue
        index += 1
    return "".join(out)


def without_comments(text: str, language: str) -> str:
    """Blank comments outside quoted strings for the requested language."""
    if language == "posix":
        return _strip_posix(text)
    if language == "powershell":
        return _strip_powershell(text)
    raise ValueError(f"unsupported language: {language}")


def _code_only_posix(text: str) -> str:
    """Blank POSIX string literals while keeping command substitutions."""
    out = list(text)
    size = len(text)

    def scan_code(start: int, stop: str | None = None, depth: int = 0) -> int:
        index = start
        while index < size:
            char = text[index]
            if stop == ")" and char == ")" and depth == 0:
                return index
            if stop == "`" and char == "`":
                return index
            if char == "\\":
                if index + 1 < size:
                    _blank_span(out, index, index + 2)
                    index += 2
                else:
                    index += 1
                continue
            if char == "'":
                end = index + 1
                while end < size and text[end] != "'":
                    end += 1
                end = min(end + 1, size)
                _blank_span(out, index, end)
                index = end
                continue
            if char == '"':
                index = scan_double_quoted(index)
                continue
            if char == "`":
                _blank_span(out, index, index + 1)
                close = scan_code(index + 1, "`")
                if close < size:
                    _blank_span(out, close, close + 1)
                    index = close + 1
                else:
                    index = size
                continue
            if char == "$" and index + 1 < size and text[index + 1] == "(":
                index = scan_substitution(index)
                continue
            if stop == ")" and char == "(":
                depth += 1
                index += 1
                continue
            if stop == ")" and char == ")":
                depth -= 1
                index += 1
                continue
            index += 1
        return index

    def scan_double_quoted(quote_index: int) -> int:
        _blank_span(out, quote_index, quote_index + 1)
        index = quote_index + 1
        while index < size:
            char = text[index]
            if char == "\\":
                if index + 1 < size:
                    _blank_span(out, index, index + 2)
                    index += 2
                else:
                    index += 1
                continue
            if char == '"':
                _blank_span(out, index, index + 1)
                return index + 1
            if char == "`":
                _blank_span(out, index, index + 1)
                close = scan_code(index + 1, "`")
                if close < size:
                    _blank_span(out, close, close + 1)
                    index = close + 1
                else:
                    index = size
                continue
            if char == "$" and index + 1 < size and text[index + 1] == "(":
                index = scan_substitution(index)
                continue
            _blank_span(out, index, index + 1)
            index += 1
        return index

    def scan_substitution(dollar_index: int) -> int:
        close = scan_code(dollar_index + 2, ")", 0)
        if close < size:
            return close + 1
        return size

    scan_code(0)
    return "".join(out)


def _code_only_powershell(text: str) -> str:
    """Blank PowerShell string literals while keeping `$(...)` subexpressions."""
    out = list(text)
    size = len(text)

    def skip_single(quote_index: int) -> int:
        end = quote_index + 1
        while end < size:
            if text[end] == "'":
                if end + 1 < size and text[end + 1] == "'":
                    end += 2
                    continue
                return end + 1
            end += 1
        return end

    def scan_code(start: int, stop_at_close: bool = False) -> int:
        index = start
        depth = 0
        while index < size:
            char = text[index]
            if stop_at_close and char == ")" and depth == 0:
                return index
            if char == "`":
                if index + 1 < size:
                    _blank_span(out, index, index + 2)
                    index += 2
                else:
                    index += 1
                continue
            if char == "'":
                end = skip_single(index)
                _blank_span(out, index, end)
                index = end
                continue
            if char == '"':
                index = scan_double_quoted(index)
                continue
            if char == "$" and index + 1 < size and text[index + 1] == "(":
                index = scan_substitution(index)
                continue
            if char == "(":
                depth += 1
                index += 1
                continue
            if char == ")":
                if depth > 0:
                    depth -= 1
                index += 1
                continue
            index += 1
        return index

    def scan_double_quoted(quote_index: int) -> int:
        _blank_span(out, quote_index, quote_index + 1)
        index = quote_index + 1
        while index < size:
            char = text[index]
            if char == "`":
                if index + 1 < size:
                    _blank_span(out, index, index + 2)
                    index += 2
                else:
                    index += 1
                continue
            if char == '"':
                if index + 1 < size and text[index + 1] == '"':
                    _blank_span(out, index, index + 2)
                    index += 2
                    continue
                _blank_span(out, index, index + 1)
                return index + 1
            if char == "$" and index + 1 < size and text[index + 1] == "(":
                index = scan_substitution(index)
                continue
            _blank_span(out, index, index + 1)
            index += 1
        return index

    def scan_substitution(dollar_index: int) -> int:
        close = scan_code(dollar_index + 2, True)
        if close < size:
            return close + 1
        return size

    scan_code(0)
    return "".join(out)


def code_only(text: str, language: str) -> str:
    """Blank quoted literals while preserving executable substitutions."""
    if language == "posix":
        return _code_only_posix(text)
    if language == "powershell":
        return _code_only_powershell(text)
    raise ValueError(f"unsupported language: {language}")


def check(root: Path, recorded_mode: str) -> list[str]:
    """Every invariant this checker owns, as attributable diagnostics.

    Takes a root and the recorded exec bit rather than reading the repository,
    so the self-test can run it against an isolated fixture. `recorded_mode` is
    a parameter for the same reason: the durable fact about the exec bit is what
    git recorded, and a self-test that could only exercise it by mutating the
    host filesystem could not also exercise the Windows-checkout branch.
    """
    install_sh = root / "packaging" / "install.sh"
    install_ps1 = root / "packaging" / "install.ps1"
    readme_path = root / "README.md"

    errors: list[str] = []

    def fail(message: str) -> None:
        errors.append(message)

    product, assets, install_names = contracted(root)
    if not install_sh.is_file():
        return ["packaging/install.sh is missing"]
    if not install_ps1.is_file():
        return ["packaging/install.ps1 is missing"]
    if recorded_mode and recorded_mode != "100755":
        fail(f"packaging/install.sh is recorded in git as mode {recorded_mode}, expected 100755")
    if not recorded_mode and not install_sh.stat().st_mode & 0o111:
        fail("packaging/install.sh is not executable")

    posix = install_sh.read_text(encoding="utf-8")
    powershell = install_ps1.read_text(encoding="utf-8")
    posix_code = without_comments(posix, "posix")
    powershell_code = without_comments(powershell, "powershell")

    posix_published, posix_fallback = posix_mapping(posix_code)
    if not posix_published:
        fail("could not extract a host-to-target mapping from packaging/install.sh")
    ps_published = powershell_mapping(powershell_code)
    if not ps_published:
        fail("could not extract a target mapping from packaging/install.ps1")

    missing = sorted(set(assets) - posix_published)
    if missing:
        fail(f"packaging/install.sh cannot reach contracted targets: {missing}")
    extra = sorted(posix_published - set(assets))
    if extra:
        fail(f"packaging/install.sh references targets the contract does not publish: {extra}")

    # install.ps1 is the Windows wrapper, so it must reach exactly the
    # contract's Windows targets and claim nothing else.
    windows_targets = {triple for triple in assets if triple.endswith("-pc-windows-msvc")}
    if not windows_targets:
        fail("the contract publishes no Windows target for packaging/install.ps1 to install")
    if ps_published != windows_targets:
        fail(
            "packaging/install.ps1 target set is not the contract's Windows set "
            f"(expected {sorted(windows_targets)}, found {sorted(ps_published)})"
        )
    for triple in sorted(set(assets) - windows_targets):
        if triple in powershell:
            fail(f"packaging/install.ps1 names non-Windows contracted target {triple}")

    # The asset name each wrapper builds must match the contract expansion.
    for label, text in (
        ("packaging/install.sh", posix_code),
        ("packaging/install.ps1", powershell_code),
    ):
        # The asset is always `<product>-<target>` with an optional `.exe`.
        if not re.search(r"[Pp]roduct\}?-\$?[Tt]arget|\$PRODUCT-\$TARGET", text):
            fail(f"{label} does not build the asset name from the product and target")
    for triple in sorted(assets):
        if triple not in posix_code:
            fail(f"packaging/install.sh does not name contracted target {triple}")
    for triple in sorted(windows_targets):
        if triple not in powershell_code:
            fail(f"packaging/install.ps1 does not name contracted target {triple}")
    if "$asset.sha256" not in posix_code and not re.search(
        r'(?m)^\s*(?:export\s+)?SIDECAR=(?!"")\S', posix_code
    ):
        fail("packaging/install.sh does not require a checksum sidecar")
    if "algorithm sha256" not in powershell_code.lower():
        fail("packaging/install.ps1 does not require a SHA-256 sidecar")
    for core_only in ("IsWindows", "IsLinux", "IsMacOS"):
        if re.search(
            r"(?i)\$\{?" + re.escape(core_only) + r"\b\}?", powershell_code
        ):
            fail(
                "packaging/install.ps1 uses the PowerShell Core-only automatic variable "
                f"${core_only}"
            )

    # Install names must be derived from the contract so `cargo cleanme` keeps
    # working. The base name appears as a product variable and the Windows
    # suffix is appended conditionally, so check the derivation rather than a
    # literal per-target string.
    base_install = install_names[next(iter(install_names))].removesuffix(".exe")
    for label, text in (
        ("packaging/install.sh", posix_code),
        ("packaging/install.ps1", powershell_code),
    ):
        if base_install not in text:
            fail(f"{label} does not derive the contracted install name {base_install!r}")
        if ".exe" not in text:
            fail(f"{label} never applies the contracted Windows .exe install suffix")

    # Cargo fallback is allowed only for contract-omitted hosts.
    unexpected = sorted(posix_fallback - CARGO_ONLY_FAMILIES)
    if unexpected:
        fail(f"packaging/install.sh routes non-contracted families to Cargo: {unexpected}")
    readme = readme_path.read_text(encoding="utf-8") if readme_path.is_file() else ""
    for family in sorted(CARGO_ONLY_FAMILIES):
        if family not in readme:
            fail(f"README does not document the Cargo-only {family} family")

    # Invariants the wrappers must not weaken. Comments are stripped first: the
    # wrappers *document* that they never escalate, and a prose mention of sudo
    # must not read as an invocation of it. Literal quoted text is neutralized
    # separately, but executable substitutions inside quotes stay visible.
    for label, language, text in (
        ("packaging/install.sh", "posix", posix_code),
        ("packaging/install.ps1", "powershell", powershell_code),
    ):
        body = code_only(text, language)
        for label_match, pattern in (
            ("sudo", r"(^|[;&|(\s])sudo\s"),
            ("su", r"(^|[;&|(\s])su\s"),
            ("doas", r"(^|[;&|(\s])doas\s"),
        ):
            if re.search(pattern, body):
                fail(f"{label} invokes {label_match}; privilege escalation must be the user's choice")
        if re.search(r"Start-Process[^\n]*-Verb\s+RunAs", body):
            fail(f"{label} elevates through Start-Process -Verb RunAs")
        for marker in ("--no-check-certificate", "--insecure", "SkipCertificateCheck", "verify=False"):
            if marker in text:
                fail(f"{label} contains a TLS-bypass marker: {marker}")

    # The downloaded bytes must have been served over HTTPS, not merely
    # requested over it. HttpClient follows redirects, so a redirect to
    # http:// would pass a pre-flight check on the original URL unless the
    # final RequestMessage URI is re-checked (install.sh uses curl's
    # --proto-redir for the same guarantee).
    if "RequestMessage.RequestUri" not in powershell_code:
        fail(
            "packaging/install.ps1 does not check the post-redirect URI; "
            "HttpClient follows redirects, so an HTTPS-to-HTTP downgrade is not caught"
        )

    # Placement must stage beside the destination and rename over it only
    # after verification. A cross-directory temp or a direct copy can truncate
    # or delete a working binary when the install is interrupted or fails.
    # Comments were stripped once above: a commented-out command performs
    # nothing and must not satisfy (or trip) these checks.
    if re.search(r'mv\s+-f\s+"\$TMP_DIR/\.place"\s+"\$DEST"', posix_code):
        fail("packaging/install.sh moves a temp file from outside the destination directory")
    if 'mktemp "$INSTALL_DIR/' not in posix_code:
        fail("packaging/install.sh does not create its placement temp inside the install directory")
    if not re.search(r'mv\s+-f\s+"\$[A-Za-z_][A-Za-z0-9_]*"\s+"\$DEST"', posix_code):
        fail("packaging/install.sh does not rename a staged file into the destination")
    if re.search(
        r"Copy-Item[^\n]*-LiteralPath\s+\$source\s+-Destination\s+\$destination",
        powershell_code,
    ):
        fail("packaging/install.ps1 copies directly over the destination")
    if "Join-Path $Directory" not in powershell_code:
        fail("packaging/install.ps1 does not create its placement temp inside the install directory")
    if (
        "[System.IO.File]::Move" not in powershell_code
        or "[System.IO.File]::Replace" not in powershell_code
    ):
        fail("packaging/install.ps1 does not replace the destination by rename")

    # Unreachable-here guard: the product id is read from the contract, so a
    # contract that stopped naming the product would silently check nothing.
    if not product:
        fail("the contract names no product id, so the wrappers cannot be compared to it")

    return errors


# --------------------------------------------------------------- self-test

# A coherent, deliberately tiny fixture: one POSIX target and one Windows one.
# Kept independent of the repository's live contract on purpose -- a self-test
# fixture copied from the tree it is supposed to test cannot fail for a reason
# its author did not anticipate, and it would need editing on every legitimate
# contract change.
FIXTURE_CONTRACT = """schema_version = 1

[product]
id = "cargo-cleanme"
display_name = "cargo-cleanme"

[[targets]]
triple = "x86_64-unknown-linux-gnu"
aliases = ["linux-x64"]

[targets.asset]
kind = "direct"
asset = "{product}-{target}"
install = "{product}"

[targets.checksum]
sidecar = "{asset}.sha256"

[[targets]]
triple = "x86_64-pc-windows-msvc"
aliases = ["windows-x64"]

[targets.asset]
kind = "direct"
asset = "{product}-{target}.exe"
install = "{product}.exe"

[targets.checksum]
sidecar = "{asset}.sha256"
"""

FIXTURE_POSIX = """#!/bin/sh
# cargo-cleanme fixture wrapper, used only by the checker's self-test.
set -eu

PRODUCT="cargo-cleanme"
REPO="dbowm91/cargo-cleanme"
BASE_URL="https://github.com/$REPO/releases/download"
ASSET=""
SIDECAR=""

os_family=linux
arch_family=x64

case "$os_family:$arch_family" in
linux:x64) TARGET="x86_64-unknown-linux-gnu" ;;
windows:x64) TARGET="x86_64-pc-windows-msvc" ;;
linux:armv7) TARGET="" ;; # recognized, no prebuilt binary
*) TARGET="" ;;
esac

if [ -n "$TARGET" ]; then
\tASSET="$PRODUCT-$TARGET"
\tif [ "$os_family" = "windows" ]; then
\t\tASSET="$ASSET.exe"
\tfi
\tSIDECAR="$ASSET.sha256"
\tinfo "$BASE_URL/$ASSET $SIDECAR"
fi

INSTALL_DIR="/tmp/bin"
DEST="$INSTALL_DIR/cargo-cleanme"
place_verified_binary() {
\t_place_temp=$(mktemp "$INSTALL_DIR/.$BINARY_NAME.XXXXXX")
\tmv -f "$_place_temp" "$DEST"
}
"""

FIXTURE_POWERSHELL = """# cargo-cleanme fixture wrapper, used only by the checker's self-test.
$Product = 'cargo-cleanme'
$Repo = 'dbowm91/cargo-cleanme'
$BaseUrl = "https://github.com/$Repo/releases/download"
$target = ''

if ($env:PROCESSOR_ARCHITECTURE -eq 'AMD64') {
    $target = 'x86_64-pc-windows-msvc'
}

if (-not $cargoFallbackHost) {
    $asset = "$Product-$target.exe"
    $sidecar = "$asset.sha256"
    Write-Note "$BaseUrl/$asset $sidecar"
    Get-FileHash -Algorithm sha256 $sidecar
    $response = $client.GetAsync($BaseUrl).GetAwaiter().GetResult()
    if ($response.RequestMessage.RequestUri -notmatch '^https://') {
        Write-Note "redirected"
    }
}

$Directory = '/tmp/bin'
$destination = Join-Path $Directory $binaryName
$stagePath = Join-Path $Directory $binaryName
[System.IO.File]::Move($stagePath, $destination)
[System.IO.File]::Replace($stagePath, $destination, $null)
"""

FIXTURE_README = """# cargo-cleanme (fixture)

Installation targets a prebuilt binary on every contracted host. The `armv7`
family is recognized but has no published binary, so it falls back to Cargo.
"""


def write_fixture(root: Path) -> None:
    (root / "release/eggpack").mkdir(parents=True)
    (root / "packaging").mkdir(parents=True)
    (root / "release/eggpack/distribution.toml").write_text(FIXTURE_CONTRACT, encoding="utf-8")
    posix = root / "packaging/install.sh"
    posix.write_text(FIXTURE_POSIX, encoding="utf-8")
    posix.chmod(0o755)
    (root / "packaging/install.ps1").write_text(FIXTURE_POWERSHELL, encoding="utf-8")
    (root / "README.md").write_text(FIXTURE_README, encoding="utf-8")


def self_test() -> int:
    """Prove this checker rejects each defect class it claims to guard.

    Each case is a fresh fixture tree, because these mutations are mutually
    exclusive: a checker that rejected every tree for the same unrelated reason
    would pass all eight cases while testing one defect class.
    """
    failures: list[str] = []

    def expect(label: str, mutate, diagnostic: str) -> None:
        """Require `mutate` to change the fixture AND be rejected for `diagnostic`."""
        with tempfile.TemporaryDirectory(prefix="installer-contract-selftest-") as raw:
            root = Path(raw)
            write_fixture(root)
            before = snapshot(root)
            mutate(root)
            if snapshot(root) == before:
                failures.append(f"{label}: the mutation was a no-op")
                print(f"  FAIL {label}: the mutation did not change the fixture")
                return
            problems = check(root, "")
            if not problems:
                failures.append(f"{label}: the checker accepted a broken fixture")
                print(f"  FAIL {label}: accepted a fixture with a known defect")
                return
            # Attributable, not merely non-empty: a parse error or a missing
            # file would make the checker "reject" for a reason unrelated to
            # the invariant the case is about.
            attributable = [p for p in problems if diagnostic in p]
            if not attributable:
                failures.append(f"{label}: rejected, but not for {diagnostic!r}: {problems}")
                print(f"  FAIL {label}: rejected for the wrong reason: {problems}")
                return
            print(f"  ok   {label}")

    def expect_ok(label: str, mutate) -> None:
        """Require `mutate` to change the fixture and still be accepted."""
        with tempfile.TemporaryDirectory(prefix="installer-contract-selftest-") as raw:
            root = Path(raw)
            write_fixture(root)
            before = snapshot(root)
            mutate(root)
            if snapshot(root) == before:
                failures.append(f"{label}: the mutation was a no-op")
                print(f"  FAIL {label}: the mutation did not change the fixture")
                return
            problems = check(root, "")
            if problems:
                failures.append(f"{label}: rejected a valid fixture: {problems}")
                print(f"  FAIL {label}: rejected a valid fixture: {problems}")
                return
            print(f"  ok   {label}")

    def snapshot(root: Path) -> dict[str, str]:
        # Mode bits belong in the snapshot, not just the bytes: the exec-bit
        # cases mutate nothing else, so a content-only snapshot would report
        # them as no-ops.
        return {
            str(path.relative_to(root)): f"{path.stat().st_mode & 0o777:o}:{path.read_bytes().hex()}"
            for path in sorted(root.rglob("*"))
            if path.is_file()
        }

    def edit(name: str, old: str, new: str):
        def apply(root: Path) -> None:
            path = root / name
            text = path.read_text(encoding="utf-8")
            if old not in text:
                raise AssertionError(f"self-test fixture no longer contains {old!r} in {name}")
            path.write_text(text.replace(old, new, 1), encoding="utf-8")

        return apply

    def remove(name: str):
        def apply(root: Path) -> None:
            (root / name).unlink()

        return apply

    def append(name: str, addition: str):
        def apply(root: Path) -> None:
            path = root / name
            path.write_text(path.read_text(encoding="utf-8") + addition, encoding="utf-8")

        return apply

    # Positive control first: a coherent fixture the checker accepts. Without
    # it, "every case is rejected" would be equally consistent with a checker
    # that rejects everything.
    with tempfile.TemporaryDirectory(prefix="installer-contract-selftest-") as raw:
        control_root = Path(raw)
        write_fixture(control_root)
        problems = check(control_root, "")
        if problems:
            failures.append(f"the coherent fixture was rejected: {problems}")
            print(f"  FAIL the coherent fixture is rejected: {problems}")
        else:
            print("  ok   the coherent fixture is accepted")

    expect(
        "a missing contracted POSIX mapping is rejected",
        edit("packaging/install.sh", 'linux:x64) TARGET="x86_64-unknown-linux-gnu" ;;\n', ""),
        "cannot reach contracted targets",
    )
    expect(
        "an extra POSIX mapping is rejected",
        edit(
            "packaging/install.sh",
            'linux:x64) TARGET="x86_64-unknown-linux-gnu" ;;',
            'linux:x64) TARGET="x86_64-unknown-linux-musl" ;;',
        ),
        "references targets the contract does not publish",
    )
    expect(
        "a PowerShell target-set drift is rejected",
        edit("packaging/install.ps1", "'x86_64-pc-windows-msvc'", "'aarch64-pc-windows-msvc'"),
        "target set is not the contract's Windows set",
    )
    expect(
        "a reversed asset-name expansion is rejected",
        edit("packaging/install.sh", 'ASSET="$PRODUCT-$TARGET"', 'ASSET="$TARGET-$PRODUCT"'),
        "does not build the asset name from the product and target",
    )
    expect(
        "an unexpected Cargo-only fallback family is rejected",
        edit("packaging/install.sh", 'linux:armv7) TARGET="" ;;', 'linux:s390x) TARGET="" ;;'),
        "routes non-contracted families to Cargo",
    )
    expect(
        "an undocumented Cargo-only family is rejected",
        edit("README.md", "The `armv7`\nfamily", "The\nfamily"),
        "does not document the Cargo-only armv7 family",
    )
    expect(
        "a missing POSIX installer is rejected",
        remove("packaging/install.sh"),
        "packaging/install.sh is missing",
    )
    expect(
        "a missing PowerShell installer is rejected",
        remove("packaging/install.ps1"),
        "packaging/install.ps1 is missing",
    )
    expect(
        "a non-executable POSIX installer is rejected",
        lambda root: (root / "packaging/install.sh").chmod(0o644),
        "is not executable",
    )
    expect(
        "a cross-directory POSIX placement is rejected",
        edit(
            "packaging/install.sh",
            'mktemp "$INSTALL_DIR/.$BINARY_NAME.XXXXXX"',
            'mv -f "$TMP_DIR/.place" "$DEST"',
        ),
        "moves a temp file from outside the destination directory",
    )
    expect(
        "a POSIX placement temp outside the install directory is rejected",
        edit(
            "packaging/install.sh",
            'mktemp "$INSTALL_DIR/.$BINARY_NAME.XXXXXX"',
            'mktemp "$TMP_DIR/.place.XXXXXX"',
        ),
        "does not create its placement temp inside the install directory",
    )
    expect(
        "a commented-out POSIX placement temp is rejected",
        edit(
            "packaging/install.sh",
            'mktemp "$INSTALL_DIR/.$BINARY_NAME.XXXXXX"',
            '# mktemp "$INSTALL_DIR/.$BINARY_NAME.XXXXXX"',
        ),
        "does not create its placement temp inside the install directory",
    )
    expect(
        "a commented-out POSIX rename into the destination is rejected",
        edit(
            "packaging/install.sh",
            'mv -f "$_place_temp" "$DEST"',
            '# mv -f "$_place_temp" "$DEST"',
        ),
        "does not rename a staged file into the destination",
    )
    expect(
        "a commented-out POSIX sidecar assignment is rejected",
        edit(
            "packaging/install.sh",
            'SIDECAR="$ASSET.sha256"',
            '# SIDECAR="$ASSET.sha256"',
        ),
        "does not require a checksum sidecar",
    )
    expect(
        "a commented-out PowerShell SHA-256 check is rejected",
        edit(
            "packaging/install.ps1",
            "Get-FileHash -Algorithm sha256 $sidecar",
            "# Get-FileHash -Algorithm sha256 $sidecar",
        ),
        "does not require a SHA-256 sidecar",
    )
    expect(
        "a PowerShell block comment hiding the SHA-256 check is rejected",
        edit(
            "packaging/install.ps1",
            "Get-FileHash -Algorithm sha256 $sidecar",
            "<#\nGet-FileHash -Algorithm sha256 $sidecar\n#>",
        ),
        "does not require a SHA-256 sidecar",
    )
    expect(
        "a PowerShell here-string hiding the SHA-256 check is rejected",
        edit(
            "packaging/install.ps1",
            "Get-FileHash -Algorithm sha256 $sidecar",
            '$doc = @"\nGet-FileHash -Algorithm sha256 $sidecar\n"@',
        ),
        "does not require a SHA-256 sidecar",
    )
    expect(
        "a PowerShell Core-only IsWindows check is rejected",
        lambda root: (root / "packaging/install.ps1").write_text(
            (root / "packaging/install.ps1").read_text(encoding="utf-8")
            + "\nif (-not $IsWindows) { exit 1 }\n",
            encoding="utf-8",
        ),
        "Core-only automatic variable $IsWindows",
    )
    expect(
        "a lower-case PowerShell Core-only IsWindows check is rejected",
        lambda root: (root / "packaging/install.ps1").write_text(
            (root / "packaging/install.ps1").read_text(encoding="utf-8")
            + "\nif (-not $iswindows) { exit 1 }\n",
            encoding="utf-8",
        ),
        "Core-only automatic variable $IsWindows",
    )
    expect(
        "a braced PowerShell Core-only IsWindows check is rejected",
        lambda root: (root / "packaging/install.ps1").write_text(
            (root / "packaging/install.ps1").read_text(encoding="utf-8")
            + "\nif (-not ${IsWindows}) { exit 1 }\n",
            encoding="utf-8",
        ),
        "Core-only automatic variable $IsWindows",
    )
    expect(
        "a lower-case braced PowerShell Core-only IsWindows check is rejected",
        lambda root: (root / "packaging/install.ps1").write_text(
            (root / "packaging/install.ps1").read_text(encoding="utf-8")
            + "\nif (-not ${iswindows}) { exit 1 }\n",
            encoding="utf-8",
        ),
        "Core-only automatic variable $IsWindows",
    )
    expect(
        "a POSIX heredoc hiding the sidecar assignment is rejected",
        edit(
            "packaging/install.sh",
            'SIDECAR="$ASSET.sha256"',
            "cat <<'EOF'\nSIDECAR=\"$ASSET.sha256\"\nEOF",
        ),
        "does not require a checksum sidecar",
    )
    expect(
        "a direct PowerShell copy over the destination is rejected",
        lambda root: (root / "packaging/install.ps1").write_text(
            (root / "packaging/install.ps1").read_text(encoding="utf-8")
            + "\nCopy-Item -LiteralPath $source -Destination $destination -Force\n",
            encoding="utf-8",
        ),
        "copies directly over the destination",
    )
    expect(
        "a PowerShell move without atomic replace is rejected",
        edit(
            "packaging/install.ps1",
            "[System.IO.File]::Replace($stagePath, $destination, $null)",
            "",
        ),
        "does not replace the destination by rename",
    )
    expect_ok(
        "double-quoted prose mentioning sudo is accepted",
        append("packaging/install.sh", '\nNOTE="no sudo here"\n'),
    )
    expect_ok(
        "PowerShell double-quoted prose mentioning sudo is accepted",
        append("packaging/install.ps1", '\nWrite-Note "no sudo here"\n'),
    )
    expect_ok(
        "PowerShell single-quoted prose mentioning sudo is accepted",
        append("packaging/install.ps1", "\n$note = 'no sudo here'\n"),
    )
    expect_ok(
        "a commented escalation mention is accepted",
        append("packaging/install.sh", "\n# this wrapper never invokes sudo, su, or doas\n"),
    )
    expect(
        "a POSIX command substitution calling sudo is rejected",
        append("packaging/install.sh", '\nRESULT="$(sudo true)"\n'),
        "invokes sudo",
    )
    expect(
        "a PowerShell subexpression elevating with Start-Process is rejected",
        append(
            "packaging/install.ps1",
            '\n$result = "$(Start-Process -Verb RunAs pwsh)"\n',
        ),
        "elevates through Start-Process -Verb RunAs",
    )
    expect(
        "a quoted POSIX TLS bypass marker is rejected",
        append("packaging/install.sh", '\nCURL_FLAGS="--insecure"\n'),
        "TLS-bypass marker: --insecure",
    )
    expect(
        "a quoted PowerShell TLS bypass marker is rejected",
        append("packaging/install.ps1", '\n$flags = "SkipCertificateCheck"\n'),
        "TLS-bypass marker: SkipCertificateCheck",
    )
    expect(
        "a PowerShell installer without post-redirect HTTPS validation is rejected",
        edit(
            "packaging/install.ps1",
            "if ($response.RequestMessage.RequestUri -notmatch '^https://') {",
            "if ($false) {",
        ),
        "does not check the post-redirect URI",
    )

    # The durable exec-bit fact is what git recorded, so that branch is proven
    # directly rather than through a mutation the host filesystem has to allow.
    with tempfile.TemporaryDirectory(prefix="installer-contract-selftest-") as raw:
        root = Path(raw)
        write_fixture(root)
        problems = check(root, "100644")
        expected = "packaging/install.sh is recorded in git as mode 100644, expected 100755"
        if any(p == expected for p in problems):
            print("  ok   a non-executable recorded mode is rejected")
        else:
            failures.append(f"the recorded-mode branch did not reject: {problems}")
            print(f"  FAIL the recorded-mode branch did not reject: {problems}")

    # A removal that takes the whole POSIX wrapper must not be reported as a
    # set of unrelated mapping complaints: the fixture is unusable and the
    # checker says so.
    with tempfile.TemporaryDirectory(prefix="installer-contract-selftest-") as raw:
        root = Path(raw)
        write_fixture(root)
        (root / "packaging/install.sh").unlink()
        problems = check(root, "")
        if problems == ["packaging/install.sh is missing"]:
            print("  ok   a missing wrapper is reported as itself, not as mapping drift")
        else:
            failures.append(f"a missing wrapper produced unrelated diagnostics: {problems}")
            print(f"  FAIL a missing wrapper produced unrelated diagnostics: {problems}")

    if failures:
        print(f"check-installer-contract: self test FAILED ({len(failures)} case(s))", file=sys.stderr)
        for failure in failures:
            print(f"  - {failure}", file=sys.stderr)
        return 1
    print(
        "check-installer-contract: self test passed; the wrappers are a projection "
        "of the contract in the failing direction too"
    )
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="prove the checker rejects each defect class it guards, then exit",
    )
    args = parser.parse_args()

    if args.self_test:
        return self_test()

    errors = check(ROOT, git_recorded_mode(ROOT))
    if errors:
        for error in errors:
            print(f"check-installer-contract: {error}", file=sys.stderr)
        return 1
    _, assets, _ = contracted(ROOT)
    print(
        f"check-installer-contract: {len(assets)} contracted targets reachable "
        f"from the wrapper mappings, {len(CARGO_ONLY_FAMILIES)} Cargo-only "
        f"families, install names match"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())