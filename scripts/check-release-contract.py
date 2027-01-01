#!/usr/bin/env python3
"""Keep every cargo-cleanme release surface aligned with the Eggpack contract.

Eggpack is producer authority since M010A: the canonical target set, asset
names, install names, and checksum sidecars come from
`release/eggpack/distribution.toml`, the reusable workflow shape is derived
from the other Eggpack inputs, and the checked-in release workflow is generated
from that configuration (drift-guarded by CI running `eggpack ci check` at the
pinned tool revision).

This script therefore *compares* product surfaces against the Eggpack
configuration instead of duplicating producer facts, and retains only
cargo-cleanme-owned invariants:

  * every contracted target is reachable through the product wrappers, the
    generated workflow, the packaging payload, and the README support matrix;
  * the wrapper target mapping is a mechanical projection of the contract, not
    an independent schema;
  * the packaging payload actually ships the wrappers the release requires;
  * the package metadata the contract implies is present in `Cargo.toml`;
  * nothing advertises a prebuilt target, ABI floor, or update path that the
    contract and plan boundaries do not actually establish.
"""
from __future__ import annotations

import json
import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
EGG = ROOT / "release/eggpack"

WORKFLOW = ROOT / ".github/workflows/release-binaries.yml"
README = ROOT / "README.md"
CHANGELOG = ROOT / "CHANGELOG.md"
CARGO_TOML = ROOT / "Cargo.toml"
RELEASE_CHECK = ROOT / "scripts/release-check.sh"

# Hosts cargo-cleanme recognizes but does not publish prebuilt binaries for.
# They stay Cargo-fallback-only. Adding a prebuilt target here without adding
# it to the contract would be a false support claim.
CARGO_ONLY_TARGETS = ("armv7-unknown-linux-gnueabihf",)

errors: list[str] = []

# An exact Rust *release* is a full `major.minor.patch`. `stable`, `beta`,
# `nightly`, and a bare `major.minor` are all floating: each resolves to a
# different compiler over time, so rebuilding one tag can produce different
# bytes. A required target that floats makes the whole release irreproducible,
# which is the gap M010D recorded and C014 closes.
EXACT_RUST = re.compile(r"\d+\.\d+\.\d+")

# Rust channel names that look like a version to a careless reader but are not
# one. Listed for the error message, not for matching.
FLOATING_EXAMPLES = ("stable", "beta", "nightly", "1.99", "1.99.0-beta.1")


def version_tuple(value: str) -> tuple[int, ...]:
    return tuple(int(part) for part in value.split("."))


def check_release_toolchains(pack: dict, workflow: str, msrv: str | None) -> list[str]:
    """Every required target must be built by one exact, recorded Rust release.

    Three separate things are checked, because any one of them can be true
    while the release is still irreproducible:

    1. each target pins a full `major.minor.patch`, not a channel;
    2. they all pin the *same* one, so a release has a single producer fact to
       record and re-verify;
    3. the rendered workflow actually uses it, so editing `pack.toml` without
       regenerating the workflow cannot leave a floating `+stable` in the build
       command.
    """
    problems: list[str] = []
    pinned: dict[str, str] = {}

    for entry in pack.get("targets", []):
        triple = str(entry.get("target", "<unnamed>"))
        support = str(entry.get("support", "required"))
        rust = (entry.get("toolchain") or {}).get("rust")
        if not isinstance(rust, str) or not rust.strip():
            problems.append(f"target {triple} declares no rust toolchain in pack.toml")
            continue
        if not EXACT_RUST.fullmatch(rust):
            problems.append(
                f"target {triple} pins rust = {rust!r}, which is not an exact "
                f"release. A rebuild of the same tag must use one recorded "
                f"compiler; use a full major.minor.patch (not "
                f"{', '.join(FLOATING_EXAMPLES[:3])} or a bare major.minor)"
            )
            continue
        if support == "required":
            pinned[triple] = rust
            if msrv and version_tuple(rust) < version_tuple(msrv):
                problems.append(
                    f"target {triple} builds with rust {rust}, which is older "
                    f"than the declared MSRV {msrv}"
                )

    distinct = sorted(set(pinned.values()))
    if len(distinct) > 1:
        problems.append(
            "required targets pin different Rust releases ("
            + ", ".join(f"{triple}={rust}" for triple, rust in sorted(pinned.items()))
            + "); one release must have one producer toolchain"
        )
    if not pinned:
        problems.append("no required target declares a verified rust toolchain")
        return problems

    release_rust = distinct[0]
    actions = _rust_toolchain_actions(workflow)
    if not actions:
        problems.append(
            f"generated workflow has no dtolnay/rust-toolchain step; it does "
            f"not set up the pinned rust {release_rust} from pack.toml"
        )
    for number, action, toolchain in actions:
        if toolchain is None:
            problems.append(
                f"line {number} uses {action} without a toolchain input; "
                f"expected the pinned rust {release_rust} from pack.toml"
            )
        elif not toolchain:
            problems.append(
                f"line {number} uses {action} with an empty toolchain input; "
                f"expected the pinned rust {release_rust} from pack.toml"
            )
        elif toolchain == "stable":
            problems.append(
                f"line {number} uses {action} with floating `stable`; "
                f"expected the pinned rust {release_rust} from pack.toml"
            )
        elif toolchain != release_rust:
            problems.append(
                f"line {number} uses {action} with toolchain {toolchain!r}; "
                f"expected the pinned rust {release_rust} from pack.toml"
            )
    floating = re.compile(r"\+(?:'stable'|\"stable\"|stable)(?![A-Za-z0-9_])")
    for number, command in _run_commands(workflow):
        match = floating.search(command)
        if match is not None:
            problems.append(
                f"line {number} runs a floating `{match.group(0)}` toolchain; "
                f"expected the pinned rust {release_rust} from pack.toml"
            )
    return problems


def load_toml(path: Path) -> dict:
    with path.open("rb") as handle:
        return tomllib.load(handle)


def fail(message: str) -> None:
    errors.append(message)


def _yaml_indent(line: str) -> int:
    return len(line) - len(line.lstrip(" "))


def _strip_yaml_comment(line: str) -> tuple[str, str]:
    """Split a YAML line into code and trailing `#` comment outside quotes."""
    quote: str | None = None
    index = 0
    while index < len(line):
        char = line[index]
        if quote == '"':
            if char == "\\":
                index += 2
                continue
            if char == '"':
                quote = None
        elif quote == "'":
            if char == "'":
                if index + 1 < len(line) and line[index + 1] == "'":
                    index += 2
                    continue
                quote = None
        else:
            if char in ("'", '"'):
                quote = char
            elif char == "#" and (index == 0 or line[index - 1].isspace()):
                return line[:index].rstrip(), line[index:].strip()
        index += 1
    return line.rstrip(), ""


def _yaml_scalar(text: str) -> str:
    value = text.strip()
    if len(value) >= 2 and value[0] == '"' and value[-1] == '"':
        inner = value[1:-1]
        out: list[str] = []
        index = 0
        escapes = {"n": "\n", "t": "\t", "r": "\r", '"': '"', "\\": "\\", "/": "/"}
        while index < len(inner):
            char = inner[index]
            if char == "\\" and index + 1 < len(inner):
                out.append(escapes.get(inner[index + 1], inner[index + 1]))
                index += 2
                continue
            out.append(char)
            index += 1
        return "".join(out)
    if len(value) >= 2 and value[0] == "'" and value[-1] == "'":
        return value[1:-1].replace("''", "'")
    return value


def _split_flow_items(inner: str) -> list[str] | None:
    items: list[str] = []
    depth = 0
    quote: str | None = None
    start = 0
    index = 0
    while index < len(inner):
        char = inner[index]
        if quote == '"':
            if char == "\\":
                index += 2
                continue
            if char == '"':
                quote = None
        elif quote == "'":
            if char == "'":
                if index + 1 < len(inner) and inner[index + 1] == "'":
                    index += 2
                    continue
                quote = None
        else:
            if char in ("'", '"'):
                quote = char
            elif char in "{[":
                depth += 1
            elif char in "}]":
                depth -= 1
                if depth < 0:
                    return None
            elif char == "," and depth == 0:
                items.append(inner[start:index])
                start = index + 1
        index += 1
    if quote is not None or depth != 0:
        return None
    items.append(inner[start:])
    return items


def _split_flow_key_value(part: str) -> tuple[str, str] | None:
    depth = 0
    quote: str | None = None
    index = 0
    while index < len(part):
        char = part[index]
        if quote == '"':
            if char == "\\":
                index += 2
                continue
            if char == '"':
                quote = None
        elif quote == "'":
            if char == "'":
                if index + 1 < len(part) and part[index + 1] == "'":
                    index += 2
                    continue
                quote = None
        else:
            if char in ("'", '"'):
                quote = char
            elif char in "{[":
                depth += 1
            elif char in "}]":
                depth -= 1
            elif char == ":" and depth == 0:
                return part[:index].strip(), part[index + 1 :].strip()
        index += 1
    return None


def _parse_flow_value(text: str):
    value = text.strip()
    if value.startswith("{"):
        return _parse_flow_map(value)
    if value.startswith("["):
        if not value.endswith("]"):
            return None
        inner = value[1:-1].strip()
        if not inner:
            return []
        items = _split_flow_items(inner)
        if items is None:
            return None
        parsed: list = []
        for item in items:
            decoded = _parse_flow_value(item)
            if decoded is None:
                return None
            parsed.append(decoded)
        return parsed
    return _yaml_scalar(value)


def _parse_flow_map(text: str) -> dict | None:
    value = text.strip()
    if not (value.startswith("{") and value.endswith("}")):
        return None
    inner = value[1:-1].strip()
    if not inner:
        return {}
    items = _split_flow_items(inner)
    if items is None:
        return None
    result: dict = {}
    for item in items:
        if not item.strip():
            continue
        split = _split_flow_key_value(item)
        if split is None:
            return None
        key_text, raw_value = split
        key = _yaml_scalar(key_text)
        parsed = _parse_flow_value(raw_value)
        if parsed is None:
            return None
        result[key] = parsed
    return result


def _split_block_key_value(body: str) -> tuple[str, str] | None:
    quote: str | None = None
    index = 0
    while index < len(body):
        char = body[index]
        if quote == '"':
            if char == "\\":
                index += 2
                continue
            if char == '"':
                quote = None
        elif quote == "'":
            if char == "'":
                if index + 1 < len(body) and body[index + 1] == "'":
                    index += 2
                    continue
                quote = None
        else:
            if char in ("'", '"'):
                quote = char
            elif char == ":" and (index + 1 == len(body) or body[index + 1].isspace()):
                return body[:index].strip(), body[index + 1 :].strip()
        index += 1
    return None


def _parse_entry(raw: str, number: int) -> dict | None:
    code, comment = _strip_yaml_comment(raw)
    if not code.strip():
        return None
    indent = _yaml_indent(code)
    body = code[indent:]
    sequence = False
    if body == "-" or body.startswith("- "):
        sequence = True
        after = body[1:]
        spaces = len(after) - len(after.lstrip(" "))
        body = after.lstrip(" ")
        item_indent = indent + 1 + spaces
        if not body:
            return {
                "number": number,
                "raw": raw,
                "code": code,
                "comment": comment,
                "indent": indent,
                "item_indent": item_indent,
                "sequence": True,
                "key": None,
                "value": "",
                "flow": None,
            }
    else:
        item_indent = indent
    if body.startswith("{"):
        return {
            "number": number,
            "raw": raw,
            "code": code,
            "comment": comment,
            "indent": indent,
            "item_indent": item_indent,
            "sequence": sequence,
            "key": None,
            "value": body,
            "flow": body,
        }
    split = _split_block_key_value(body)
    if split is None:
        return {
            "number": number,
            "raw": raw,
            "code": code,
            "comment": comment,
            "indent": indent,
            "item_indent": item_indent,
            "sequence": sequence,
            "key": None,
            "value": body,
            "flow": None,
        }
    key_raw, value = split
    return {
        "number": number,
        "raw": raw,
        "code": code,
        "comment": comment,
        "indent": indent,
        "item_indent": item_indent,
        "sequence": sequence,
        "key": _yaml_scalar(key_raw),
        "value": value,
        "flow": None,
    }


def _flow_state(text: str) -> tuple[int, str | None]:
    """Net `{`/`[` depth and open quote after scanning `text`."""
    depth = 0
    quote: str | None = None
    index = 0
    while index < len(text):
        char = text[index]
        if quote == '"':
            if char == "\\":
                index += 2
                continue
            if char == '"':
                quote = None
        elif quote == "'":
            if char == "'":
                if index + 1 < len(text) and text[index + 1] == "'":
                    index += 2
                    continue
                quote = None
        else:
            if char in ("'", '"'):
                quote = char
            elif char in "{[":
                depth += 1
            elif char in "}]":
                depth -= 1
        index += 1
    return depth, quote


def _entry_starts_flow(entry: dict) -> bool:
    if entry["flow"] is not None:
        return entry["flow"].lstrip().startswith(("{", "["))
    return entry["value"].lstrip().startswith(("{", "["))


def _structure_entries(workflow: str) -> list[dict]:
    entries: list[dict] = []
    lines = workflow.splitlines()
    block_indent: int | None = None
    index = 0
    while index < len(lines):
        raw = lines[index]
        number = index + 1
        index += 1
        if block_indent is not None:
            if raw.strip() == "" or _yaml_indent(raw) > block_indent:
                continue
            block_indent = None
        entry = _parse_entry(raw, number)
        if entry is None:
            continue
        if _entry_starts_flow(entry):
            code = entry["code"]
            depth, quote = _flow_state(code)
            while (depth > 0 or quote is not None) and index < len(lines):
                continuation = lines[index]
                index += 1
                next_code, _ = _strip_yaml_comment(continuation)
                code = f"{code} {next_code.strip()}"
                depth, quote = _flow_state(code)
            folded = _parse_entry(code, number)
            if folded is not None:
                entry = folded
        entries.append(entry)
        if entry["key"] is not None and re.fullmatch(r"[|>][0-9+-]*", entry["value"]):
            block_indent = entry["item_indent"]
    return entries


def _mapping_indent(entry: dict) -> int:
    if entry["sequence"] and entry["key"] is not None:
        return entry["item_indent"]
    return entry["indent"]


def _root_indent(entries: list[dict]) -> int:
    indents = [e["indent"] for e in entries if e["key"] is not None and not e["sequence"]]
    return min(indents) if indents else 0


def _permissions_from_flow_map(flow: dict) -> dict:
    scopes = {
        str(key).lower(): str(value).strip().lower()
        for key, value in flow.items()
        if isinstance(value, str)
    }
    return {"all": None, "scopes": scopes, "present": True, "raw": repr(flow)}


def _permissions_from_text(text: str) -> dict:
    value = text.strip()
    if value.startswith("{"):
        flow = _parse_flow_map(value)
        if flow is not None:
            return _permissions_from_flow_map(flow)
        return {
            "all": "write" if "write" in value.lower() else None,
            "scopes": {},
            "present": True,
            "raw": value,
        }
    scalar = _yaml_scalar(value).lower()
    if scalar == "read-all":
        return {"all": "read", "scopes": {}, "present": True, "raw": ""}
    if scalar == "write-all":
        return {"all": "write", "scopes": {}, "present": True, "raw": ""}
    if scalar in ("", "{}", "null", "~"):
        return {"all": None, "scopes": {}, "present": True, "raw": ""}
    return {
        "all": "write" if "write" in scalar else "read",
        "scopes": {},
        "present": True,
        "raw": scalar,
    }


def _permissions_from_entries(entries: list[dict], index: int) -> dict:
    entry = entries[index]
    if entry["value"].strip():
        return _permissions_from_text(entry["value"])
    base = entry["indent"]
    children: list[dict] = []
    for child in entries[index + 1 :]:
        if child["indent"] <= base:
            break
        children.append(child)
    if not children:
        return {"all": None, "scopes": {}, "present": True, "raw": ""}
    child_indent = min(item["indent"] for item in children)
    scopes: dict[str, str] = {}
    raw_parts: list[str] = []
    for child in children:
        if child["indent"] != child_indent:
            continue
        raw_parts.append(child["code"])
        if child["key"] is not None:
            scopes[child["key"].lower()] = _yaml_scalar(child["value"]).strip().lower()
        elif child["flow"] is not None:
            flow = _parse_flow_map(child["flow"])
            if flow is not None:
                scopes.update(_permissions_from_flow_map(flow)["scopes"])
    return {
        "all": None,
        "scopes": scopes,
        "present": True,
        "raw": " ".join(raw_parts),
    }


def _permissions_has_write(permissions: dict | None) -> bool:
    if permissions is None:
        return False
    if permissions.get("all") == "write":
        return True
    if any("write" in str(value).lower() for value in permissions.get("scopes", {}).values()):
        return True
    return "write" in permissions.get("raw", "").lower()


def _permissions_states_contents(permissions: dict | None) -> bool:
    if permissions is None:
        return False
    if permissions.get("all") in ("read", "write"):
        return True
    return "contents" in permissions.get("scopes", {})


def top_level_permissions(workflow: str) -> dict | None:
    """The parsed workflow-wide `permissions:` block, or None when absent."""
    entries = _structure_entries(workflow)
    root = _root_indent(entries)
    for index, entry in enumerate(entries):
        if (
            entry["indent"] == root
            and not entry["sequence"]
            and entry["key"] == "permissions"
        ):
            return _permissions_from_entries(entries, index)
    return None


def _jobs(entries: list[dict]) -> dict[str, list[dict]]:
    root = _root_indent(entries)
    jobs_index: int | None = None
    for index, entry in enumerate(entries):
        if entry["indent"] == root and not entry["sequence"] and entry["key"] == "jobs":
            jobs_index = index
            break
    if jobs_index is None:
        return {}
    job_entries: list[dict] = []
    for entry in entries[jobs_index + 1 :]:
        if entry["indent"] <= root:
            break
        job_entries.append(entry)
    headers = [
        entry
        for entry in job_entries
        if entry["key"] is not None and not entry["sequence"]
    ]
    if not headers:
        return {}
    job_indent = min(entry["indent"] for entry in headers)
    jobs: dict[str, list[dict]] = {}
    current: str | None = None
    buffer: list[dict] = []
    for entry in job_entries:
        if (
            entry["indent"] == job_indent
            and not entry["sequence"]
            and entry["key"] is not None
        ):
            if current is not None:
                jobs[current] = buffer
            current = entry["key"]
            buffer = [entry]
        elif current is not None:
            buffer.append(entry)
    if current is not None:
        jobs[current] = buffer
    return jobs


def _job_permissions(job_entries: list[dict]) -> dict | None:
    if not job_entries:
        return None
    header = job_entries[0]
    value = header["value"].strip()
    if value.startswith("{"):
        flow = _parse_flow_map(value)
        if flow is not None and "permissions" in flow:
            permissions_value = flow["permissions"]
            if isinstance(permissions_value, dict):
                return _permissions_from_flow_map(permissions_value)
            return _permissions_from_text(str(permissions_value))
        return None
    properties = [
        entry
        for entry in job_entries[1:]
        if entry["key"] is not None and not entry["sequence"]
    ]
    if not properties:
        return None
    property_indent = min(entry["indent"] for entry in properties)
    for index, entry in enumerate(job_entries):
        if index == 0:
            continue
        if (
            entry["indent"] == property_indent
            and not entry["sequence"]
            and entry["key"] == "permissions"
        ):
            return _permissions_from_entries(job_entries, index)
    return None


def job_blocks(workflow: str) -> dict[str, str]:
    """Split a workflow into `job id -> raw job text`."""
    entries = _structure_entries(workflow)
    jobs = _jobs(entries)
    if not jobs:
        return {}
    lines = workflow.splitlines()
    starts = sorted((job_entries[0]["number"], job) for job, job_entries in jobs.items())
    blocks: dict[str, str] = {}
    for index, (line_number, job) in enumerate(starts):
        end = starts[index + 1][0] - 1 if index + 1 < len(starts) else len(lines)
        blocks[job] = "\n".join(lines[line_number - 1 : end])
    return blocks


def job_level_write_jobs(workflow: str) -> list[str]:
    """Job ids whose job-level `permissions:` block requests a write scope."""
    entries = _structure_entries(workflow)
    writers: list[str] = []
    for job, job_entries in _jobs(entries).items():
        if _permissions_has_write(_job_permissions(job_entries)):
            writers.append(job)
    return writers


def _action_scope(entries: list[dict], index: int) -> tuple[int, list[dict]]:
    uses_entry = entries[index]
    map_indent = _mapping_indent(uses_entry)
    start = index
    dash_indent = uses_entry["indent"] if uses_entry["sequence"] else None
    if not uses_entry["sequence"]:
        cursor = index - 1
        while cursor >= 0:
            previous = entries[cursor]
            if previous["sequence"]:
                if previous["item_indent"] == map_indent and previous["indent"] < map_indent:
                    start = cursor
                    dash_indent = previous["indent"]
                break
            if previous["indent"] >= map_indent:
                start = cursor
                cursor -= 1
                continue
            break
    end = index + 1
    cursor = index + 1
    while cursor < len(entries):
        following = entries[cursor]
        if dash_indent is not None and following["sequence"] and following["indent"] <= dash_indent:
            break
        if following["indent"] < map_indent:
            break
        end = cursor + 1
        cursor += 1
    return map_indent, entries[start:end]


def _action_toolchain_input(entries: list[dict], index: int) -> str | None:
    map_indent, window = _action_scope(entries, index)
    for position, entry in enumerate(window):
        if _mapping_indent(entry) != map_indent or entry["key"] != "with":
            continue
        value = entry["value"].strip()
        if value.startswith("{"):
            flow = _parse_flow_map(value)
            if flow is not None and isinstance(flow.get("toolchain"), str):
                return flow["toolchain"].strip()
            continue
        if value:
            continue
        children: list[dict] = []
        for child in window[position + 1 :]:
            if child["indent"] <= map_indent:
                break
            children.append(child)
        child_keys = [
            child
            for child in children
            if child["key"] is not None and not child["sequence"]
        ]
        if not child_keys:
            continue
        child_indent = min(child["indent"] for child in child_keys)
        for child in child_keys:
            if child["indent"] == child_indent and child["key"] == "toolchain":
                return _yaml_scalar(child["value"]).strip()
    return None


def _is_rust_toolchain_action(uses_value: str) -> str | None:
    action = uses_value.strip().split("@", 1)[0].strip()
    if action == "dtolnay/rust-toolchain" or action.startswith("dtolnay/rust-toolchain/"):
        return action
    return None


def _rust_toolchain_actions(workflow: str) -> list[tuple[int, str, str | None]]:
    """Every dtolnay rust-toolchain step and its declared toolchain input."""
    entries = _structure_entries(workflow)
    actions: list[tuple[int, str, str | None]] = []
    for index, entry in enumerate(entries):
        if entry.get("flow") is not None:
            flow = _parse_flow_map(entry["flow"])
            if flow is None:
                continue
            uses_value = flow.get("uses")
            if not isinstance(uses_value, str):
                continue
            action = _is_rust_toolchain_action(uses_value)
            if action is None:
                continue
            toolchain: str | None = None
            with_value = flow.get("with")
            if isinstance(with_value, dict):
                candidate = with_value.get("toolchain")
                if isinstance(candidate, str):
                    toolchain = candidate.strip()
            actions.append((entry["number"], action, toolchain))
            continue
        if entry["key"] != "uses":
            continue
        action = _is_rust_toolchain_action(_yaml_scalar(entry["value"]))
        if action is None:
            continue
        actions.append((entry["number"], action, _action_toolchain_input(entries, index)))
    return actions


def _run_commands(workflow: str) -> list[tuple[int, str]]:
    """Comment-stripped `run:` scripts with the line each entry starts on."""
    entries = _structure_entries(workflow)
    lines = workflow.splitlines()
    commands: list[tuple[int, str]] = []
    for entry in entries:
        if entry.get("flow") is not None:
            flow = _parse_flow_map(entry["flow"])
            if flow is not None and isinstance(flow.get("run"), str):
                commands.append((entry["number"], flow["run"]))
            continue
        if entry["key"] != "run":
            continue
        value = entry["value"].strip()
        if re.fullmatch(r"[|>][0-9+-]*", value):
            body: list[str] = []
            cursor = entry["number"]
            block_indent = entry["item_indent"]
            while cursor < len(lines):
                raw = lines[cursor]
                if raw.strip() == "" or _yaml_indent(raw) > block_indent:
                    body.append(raw)
                    cursor += 1
                    continue
                break
            commands.append(
                (
                    entry["number"],
                    "\n".join(
                        line for line in body if not line.lstrip().startswith("#")
                    ),
                )
            )
        else:
            commands.append((entry["number"], _yaml_scalar(entry["value"])))
    return commands


def check_workflow_action_pinning(
    workflow: str,
    *,
    require_version_comments: bool = True,
    allow_write: bool = False,
    allow_job_write: bool = False,
) -> list[str]:
    """Every action must be SHA-pinned, under an explicit top-level token scope.

    A floating tag can be moved to new code without a repository change, so the
    workflow would run different bytes than the tree records. A missing
    workflow-level permissions block leaves the default token scope implicit.

    Product-owned workflows carry a version comment beside each pin so a
    reviewer can see which release a SHA belongs to. The Eggpack-generated
    `release-binaries.yml` is exempt from that comment rule because hand edits
    fail `eggpack ci check`. `validate-staged-release.yml` deliberately holds
    `contents: write` (GitHub serves draft releases only to identities with
    push access), so its call passes `allow_write=True`; every other workflow is
    read-only at the top level. A read-only workflow may not grant job-level
    write scope either; the generated release workflow is the documented
    exception because `check_workflow_cannot_publish` constrains its staging
    writer, so its call passes `allow_job_write=True`.

    Every `dtolnay/rust-toolchain` step must also set a non-empty `toolchain:`
    input. The action's input is singular and required, so a step without it
    fails every job at runtime rather than installing a default toolchain.
    """
    problems: list[str] = []
    entries = _structure_entries(workflow)
    top = top_level_permissions(workflow)
    if top is None:
        problems.append("workflow declares no top-level permissions block")
    elif allow_write:
        if not _permissions_states_contents(top):
            problems.append("top-level permissions do not state a `contents:` scope")
    elif _permissions_has_write(top):
        problems.append("workflow grants top-level write permissions")
    if not allow_write and not allow_job_write:
        for job in job_level_write_jobs(workflow):
            problems.append(
                f"job {job} grants job-level write permissions in a read-only workflow"
            )

    def comment_has_text(comment: str) -> bool:
        return bool(comment.lstrip("#").strip())

    def validate_uses(
        action_text: str,
        entry: dict,
        toolchain: str | None,
        comment: str,
    ) -> None:
        value = action_text.strip()
        match = re.fullmatch(r"([^@\s\"']+)@([^@\s\"']+)", value)
        if match is None:
            problems.append(f"line {entry['number']} has an unparseable uses entry")
            return
        action, ref = match.groups()
        if not re.fullmatch(r"[0-9a-f]{40}", ref):
            problems.append(
                f"{action} is not pinned to a full 40-hex commit SHA (ref {ref!r})"
            )
        if require_version_comments and not comment_has_text(comment):
            problems.append(f"{action}@{ref} has no version comment")
        if action == "dtolnay/rust-toolchain" or action.startswith("dtolnay/rust-toolchain/"):
            if not toolchain:
                problems.append(f"{action}@{ref} has no toolchain input")

    for index, entry in enumerate(entries):
        if entry.get("flow") is not None:
            flow = _parse_flow_map(entry["flow"])
            if flow is None:
                if "uses" in entry["flow"]:
                    problems.append(f"line {entry['number']} has an unparseable uses entry")
                continue
            if "uses" not in flow:
                continue
            uses_value = flow.get("uses")
            if not isinstance(uses_value, str):
                problems.append(f"line {entry['number']} has an unparseable uses entry")
                continue
            toolchain = None
            with_value = flow.get("with")
            if isinstance(with_value, dict):
                candidate = with_value.get("toolchain")
                if isinstance(candidate, str) and candidate.strip():
                    toolchain = candidate.strip()
            validate_uses(uses_value, entry, toolchain, entry.get("comment", ""))
            continue
        if entry["key"] != "uses":
            continue
        action_value = _yaml_scalar(entry["value"]).strip()
        toolchain = _action_toolchain_input(entries, index)
        validate_uses(action_value, entry, toolchain, entry.get("comment", ""))
    return problems


def check_workflow_cannot_publish(workflow: str) -> list[str]:
    """The candidate-build workflow may stage a draft and must not publish.

    Staging a GitHub **draft** is a write, so the staging job legitimately holds
    `contents: write`; requiring the whole workflow to be read-only would be
    wrong, and the rule below is narrower than "no write scope" on purpose.
    What must be impossible is publishing: promoting the draft to a public
    release. So:

    1. the workflow-wide default stays read-only, so no job gets write scope by
       accident;
    2. only a job that actually stages a draft may request write scope, and it
       must be a staging job;
    3. nothing anywhere invokes a publish capability.

    Together these mean the workflow can create a draft and cannot make it
    public.
    """
    problems: list[str] = []

    top = top_level_permissions(workflow)
    if top is None:
        problems.append(
            "workflow declares no top-level permissions block; the default "
            "token scope would be implicit"
        )
    elif _permissions_has_write(top):
        problems.append(
            "workflow-wide permissions grant a write scope; the default for "
            "every job must be read-only so write scope is only ever requested "
            "deliberately by the staging job"
        )

    write_jobs = set(job_level_write_jobs(workflow))
    for job, body in job_blocks(workflow).items():
        if job not in write_jobs:
            continue
        if "_stage-github-draft" not in body:
            problems.append(
                f"job {job} requests write scope but does not stage a "
                f"GitHub draft; write scope must never be held by a job that "
                f"does not need it to stage the draft"
            )
        elif job != "stage":
            problems.append(
                f"job {job} stages a draft; draft staging is the `stage` job's "
                f"contracted role, so an unexpected writer is a drift"
            )

    for pattern, description in (
        (r"softprops/action-gh-release", "a GitHub release publishing action"),
        (r"gh\s+release\s+(create|edit|upload)", "the `gh release` client"),
        (r"--draft[= ]*false", "an explicit publish (non-draft) release request"),
        (r"^\s*(?:-\s*)?(?:run|name):.*\bpublish\b", "a step named or invoking publish"),
    ):
        if re.search(pattern, workflow, re.MULTILINE | re.IGNORECASE):
            problems.append(f"generated workflow contains {description}")
    if "_stage-github-draft" not in workflow:
        problems.append(
            "generated workflow does not stage a GitHub draft; staging the "
            "draft is the workflow's only release-side effect"
        )
    return problems


def self_test() -> int:
    """Prove the exact-toolchain rule rejects each shape it exists to reject.

    A rule that has only ever been observed to pass has not been shown to work.
    These are the regressions the rule was written for, including the one that
    actually shipped: `rust = "stable"` on every required target.
    """
    toolchain_sha = "2c7215f132e9ebf062739d9130488b56d53c060c"

    def pack_with(rust: str, second: str | None = None) -> dict:
        targets = [{"target": "a", "support": "required", "toolchain": {"rust": rust}}]
        if second is not None:
            targets.append(
                {"target": "b", "support": "required", "toolchain": {"rust": second}}
            )
        return {"targets": targets}

    def step_workflow(steps: str) -> str:
        return (
            "permissions:\n  contents: read\n"
            "jobs:\n"
            "  build:\n"
            "    steps:\n"
            + steps
        )

    def rust_step(rust: str) -> str:
        return (
            f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # v1\n"
            "        with:\n"
            f'          toolchain: "{rust}"\n'
        )

    def workflow_with(rust: str, extra_steps: str = "") -> str:
        return step_workflow(rust_step(rust) + extra_steps)

    cases: list[tuple[str, dict, str, bool]] = [
        ("floating stable is rejected", pack_with("stable"), workflow_with("1.99.0"), True),
        ("a bare major.minor is rejected", pack_with("1.99"), workflow_with("1.99.0"), True),
        ("nightly is rejected", pack_with("nightly"), workflow_with("1.99.0"), True),
        (
            "a prerelease is rejected",
            pack_with("1.99.0-beta.1"),
            workflow_with("1.99.0"),
            True,
        ),
        (
            "mismatched builders are rejected",
            pack_with("1.99.0", "1.98.1"),
            workflow_with("1.99.0"),
            True,
        ),
        (
            "a workflow still on stable is rejected even when pack.toml is pinned",
            pack_with("1.99.0"),
            workflow_with("stable"),
            True,
        ),
        (
            "a builder older than the MSRV is rejected",
            pack_with("1.80.0"),
            workflow_with("1.80.0"),
            True,
        ),
        (
            "one exact builder everywhere is accepted",
            pack_with("1.99.0", "1.99.0"),
            workflow_with("1.99.0"),
            False,
        ),
        (
            "a workflow with no rust-toolchain action is rejected",
            pack_with("1.99.0"),
            step_workflow(
                "      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4\n"
            ),
            True,
        ),
        (
            "an empty with block is not satisfied by a sibling env toolchain",
            pack_with("1.99.0"),
            step_workflow(
                f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # v1\n"
                "        with:\n"
                "        env:\n"
                '          toolchain: "1.99.0"\n'
            ),
            True,
        ),
        (
            "a comment naming the toolchain does not satisfy a missing action input",
            pack_with("1.99.0"),
            step_workflow(
                f'      - uses: dtolnay/rust-toolchain@{toolchain_sha} # toolchain: "1.99.0"\n'
            ),
            True,
        ),
        (
            "a nested non-direct with key is not the toolchain input",
            pack_with("1.99.0"),
            step_workflow(
                f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # v1\n"
                "        with:\n"
                "          settings:\n"
                '            toolchain: "1.99.0"\n'
            ),
            True,
        ),
        (
            "a mismatching action toolchain is rejected",
            pack_with("1.99.0"),
            workflow_with("1.98.1"),
            True,
        ),
        (
            "an empty action toolchain input is rejected",
            pack_with("1.99.0"),
            workflow_with(""),
            True,
        ),
        (
            "an unrelated env toolchain does not satisfy the release check",
            pack_with("1.99.0"),
            step_workflow(
                "      - run: echo setup\n"
                "        env:\n"
                '          toolchain: "1.99.0"\n'
            ),
            True,
        ),
        (
            "an unrelated env stable value does not reject a pinned action",
            pack_with("1.99.0"),
            workflow_with(
                "1.99.0",
                "      - run: echo setup\n"
                "        env:\n"
                '          toolchain: "stable"\n',
            ),
            False,
        ),
        (
            "a matching flow-map action is accepted",
            pack_with("1.99.0"),
            step_workflow(
                f'      - {{ uses: "dtolnay/rust-toolchain@{toolchain_sha}", '
                'with: { toolchain: "1.99.0" } } # v1\n'
            ),
            False,
        ),
        (
            "a floating +stable run is rejected",
            pack_with("1.99.0"),
            workflow_with(
                "1.99.0",
                "      - run: cargo +stable build --release\n",
            ),
            True,
        ),
        (
            "a floating +'stable' run is rejected",
            pack_with("1.99.0"),
            workflow_with(
                "1.99.0",
                "      - run: cargo +'stable' build --release\n",
            ),
            True,
        ),
        (
            "a commented +stable run is accepted",
            pack_with("1.99.0"),
            workflow_with(
                "1.99.0",
                "      - run: cargo +1.99.0 build --release # not +stable\n",
            ),
            False,
        ),
    ]

    failures: list[str] = []
    for name, pack, workflow, expect_problem in cases:
        problems = check_release_toolchains(pack, workflow, "1.89")
        if bool(problems) != expect_problem:
            verdict = "rejected" if problems else "accepted"
            wanted = "rejected" if expect_problem else "accepted"
            failures.append(f"{name}: expected {wanted}, got {verdict} ({problems or 'no problem'})")
            print(f"  FAIL {name}: expected {wanted}, got {verdict}")
        else:
            print(f"  ok   {name}")

    # The publish-capability rule gets the same treatment: the real shape (a
    # read-only default with one draft-staging job holding write scope) must be
    # accepted, and each way of actually publishing must be rejected.
    draft_only = (
        "permissions:\n  contents: read\n"
        "jobs:\n"
        "  build:\n"
        "    runs-on: ubuntu-latest\n"
        "    permissions:\n      contents: read\n"
        "  stage:\n"
        "    runs-on: ubuntu-latest\n"
        "    permissions:\n      contents: write\n"
        '    steps:\n      - run: "eggpack ci _stage-github-draft"\n'
    )
    publish_cases: list[tuple[str, str, bool]] = [
        ("a read-only default with one draft-staging writer is accepted", draft_only, False),
        (
            "a write-scope default is rejected",
            draft_only.replace("permissions:\n  contents: read", "permissions:\n  contents: write", 1),
            True,
        ),
        (
            "a write-scope build job that stages nothing is rejected",
            draft_only.replace(
                "  build:\n    runs-on: ubuntu-latest\n    permissions:\n      contents: read\n",
                "  build:\n    runs-on: ubuntu-latest\n    permissions:\n      contents: write\n",
            ),
            True,
        ),
        (
            "a non-contents write-scope job that stages nothing is rejected",
            draft_only.replace(
                "  build:\n    runs-on: ubuntu-latest\n    permissions:\n      contents: read\n",
                "  build:\n    runs-on: ubuntu-latest\n    permissions:\n      pull-requests: write\n",
            ),
            True,
        ),
        (
            "a release publishing action is rejected",
            draft_only + "      - uses: softprops/action-gh-release@v2\n",
            True,
        ),
        (
            "the gh release client is rejected",
            draft_only + "      - run: gh release create v0.1.2\n",
            True,
        ),
        (
            "an explicit non-draft publish is rejected",
            draft_only + "      - run: eggpack ci _stage-github-draft --draft=false\n",
            True,
        ),
        (
            "a workflow that never stages a draft is rejected",
            "permissions:\n  contents: read\njobs:\n  build:\n    runs-on: ubuntu-latest\n",
            True,
        ),
        (
            "a workflow with no top-level permissions block is rejected",
            draft_only.replace(
                "permissions:\n  contents: read\n",
                "",
                1,
            ),
            True,
        ),
        (
            "a flow-map read-only default is accepted",
            draft_only.replace(
                "permissions:\n  contents: read\n",
                "permissions: { contents: read }\n",
                1,
            ),
            False,
        ),
        (
            "an empty explicit permissions map is accepted",
            draft_only.replace(
                "permissions:\n  contents: read\n",
                "permissions: {}\n",
                1,
            ),
            False,
        ),
        (
            "read-all permissions are accepted",
            draft_only.replace(
                "permissions:\n  contents: read\n",
                "permissions: read-all\n",
                1,
            ),
            False,
        ),
        (
            "a multi-line flow top-level read-only default is accepted",
            draft_only.replace(
                "permissions:\n  contents: read\n",
                "permissions: {\n  contents: read\n}\n",
                1,
            ),
            False,
        ),
        (
            "a multi-line flow top-level write default is rejected",
            draft_only.replace(
                "permissions:\n  contents: read\n",
                "permissions: {\n  contents: write\n}\n",
                1,
            ),
            True,
        ),
        (
            "a multi-line flow job header with write permissions is rejected",
            draft_only.replace(
                "  build:\n    runs-on: ubuntu-latest\n    permissions:\n      contents: read\n",
                "  build: {\n    runs-on: ubuntu-latest,\n    permissions: { contents: write }\n  }\n",
            ),
            True,
        ),
        (
            "a multi-line flow job header with read permissions is accepted",
            draft_only.replace(
                "  build:\n    runs-on: ubuntu-latest\n    permissions:\n      contents: read\n",
                "  build: {\n    runs-on: ubuntu-latest,\n    permissions: { contents: read }\n  }\n",
            ),
            False,
        ),
    ]
    for name, workflow, expect_problem in publish_cases:
        problems = check_workflow_cannot_publish(workflow)
        if bool(problems) != expect_problem:
            verdict = "rejected" if problems else "accepted"
            wanted = "rejected" if expect_problem else "accepted"
            failures.append(f"{name}: expected {wanted}, got {verdict} ({problems or 'no problem'})")
            print(f"  FAIL {name}: expected {wanted}, got {verdict}")
        else:
            print(f"  ok   {name}")

    # The workflow-pinning rule must accept a pinned read-only workflow and
    # reject every floating/incomplete shape CI has drifted into.
    pin_base = (
        "permissions:\n  contents: read\n"
        "jobs:\n"
        "  build:\n"
        "    steps:\n"
        "      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4\n"
    )
    pin_job_write = pin_base.replace(
        "  build:\n",
        "  build:\n    permissions:\n      contents: write\n",
    )
    pin_cases: list[tuple[str, str, bool]] = [
        ("a pinned read-only workflow is accepted", pin_base, False),
        (
            "a floating action tag is rejected",
            pin_base.replace(
                "actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4",
                "actions/checkout@v4 # v4",
            ),
            True,
        ),
        (
            "a SHA pin without a version comment is rejected",
            pin_base.replace(" # v4", ""),
            True,
        ),
        (
            "missing top-level read-only permissions is rejected",
            pin_base.replace("permissions:\n  contents: read\n", ""),
            True,
        ),
        (
            "top-level write permissions is rejected",
            pin_base.replace("contents: read", "contents: write", 1),
            True,
        ),
        (
            "a job-level write permission in a read-only workflow is rejected",
            pin_job_write,
            True,
        ),
        (
            "a job-level non-contents write permission is rejected",
            pin_base.replace(
                "  build:\n",
                "  build:\n    permissions:\n      pull-requests: write\n",
            ),
            True,
        ),
        (
            "read-all top-level permissions are accepted",
            pin_base.replace(
                "permissions:\n  contents: read\n", "permissions: read-all\n", 1
            ),
            False,
        ),
        (
            "an empty explicit permissions map is accepted",
            pin_base.replace(
                "permissions:\n  contents: read\n", "permissions: {}\n", 1
            ),
            False,
        ),
        (
            "a flow-map read-only permissions block is accepted",
            pin_base.replace(
                "permissions:\n  contents: read\n",
                "permissions: { contents: read }\n",
                1,
            ),
            False,
        ),
        (
            "quoted read-only permissions keys are accepted",
            pin_base.replace(
                "permissions:\n  contents: read\n",
                'permissions:\n  "contents": "read"\n',
                1,
            ),
            False,
        ),
        (
            "trailing whitespace on permissions lines is accepted",
            pin_base.replace(
                "permissions:\n  contents: read\n",
                "permissions:   \n  contents: read   \n",
                1,
            ),
            False,
        ),
        (
            "a flow-map write permission is rejected",
            pin_base.replace(
                "permissions:\n  contents: read\n",
                "permissions: { contents: write }\n",
                1,
            ),
            True,
        ),
        (
            "a multi-line flow-map write permission is rejected",
            pin_base.replace(
                "permissions:\n  contents: read\n",
                "permissions: {\n  contents: write\n}\n",
                1,
            ),
            True,
        ),
        (
            "a multi-line flow-map read-only permissions block is accepted",
            pin_base.replace(
                "permissions:\n  contents: read\n",
                "permissions: {\n  contents: read\n}\n",
                1,
            ),
            False,
        ),
        (
            "a multi-line flow job header with write permissions is rejected",
            "permissions:\n  contents: read\n"
            "jobs:\n"
            "  build: {\n"
            "    permissions: { contents: write },\n"
            "    runs-on: ubuntu-latest\n"
            "  }\n",
            True,
        ),
        (
            "write-all permissions are rejected",
            pin_base.replace(
                "permissions:\n  contents: read\n", "permissions: write-all\n", 1
            ),
            True,
        ),
        (
            "quoted write permission keys are rejected",
            pin_base.replace(
                "permissions:\n  contents: read\n",
                'permissions:\n  "contents": "write"\n',
                1,
            ),
            True,
        ),
        (
            "a job-level flow-map write permission is rejected",
            pin_base.replace(
                "  build:\n",
                "  build:\n    permissions: { contents: write }\n",
            ),
            True,
        ),
        (
            "a job-level quoted write permission key is rejected",
            pin_base.replace(
                "  build:\n",
                '  build:\n    permissions:\n      "pull-requests": "write"\n',
            ),
            True,
        ),
        (
            "a job-level write at non-standard indentation is rejected",
            (
                "permissions:\n  contents: read\n"
                "jobs:\n"
                "  build:\n"
                "      runs-on: ubuntu-latest\n"
                "      permissions:\n"
                "          contents: write\n"
            ),
            True,
        ),
        (
            "a quoted uses key with a floating action is rejected",
            pin_base.replace(
                "      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4",
                '      - "uses": actions/checkout@v4 # v4',
            ),
            True,
        ),
        (
            "extra dash spacing on a floating action is rejected",
            pin_base.replace(
                "      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4",
                "      -  uses: actions/checkout@v4 # v4",
            ),
            True,
        ),
        (
            "a flow-map step with a floating action is rejected",
            pin_base.replace(
                "      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4",
                "      - { uses: actions/checkout@v4 } # v4",
            ),
            True,
        ),
        (
            "a single-quoted uses value is accepted",
            pin_base.replace(
                "actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4",
                "'actions/checkout@11d5960a326750d5838078e36cf38b85af677262' # v4",
            ),
            False,
        ),
        (
            "a uses line inside a block scalar is not an action",
            pin_base.replace(
                "      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4\n",
                "      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4\n"
                "      - run: |\n"
                "          uses: actions/checkout@v4\n",
            ),
            False,
        ),
    ]
    for name, workflow, expect_problem in pin_cases:
        problems = check_workflow_action_pinning(workflow)
        if bool(problems) != expect_problem:
            verdict = "rejected" if problems else "accepted"
            wanted = "rejected" if expect_problem else "accepted"
            failures.append(f"{name}: expected {wanted}, got {verdict} ({problems or 'no problem'})")
            print(f"  FAIL {name}: expected {wanted}, got {verdict}")
        else:
            print(f"  ok   {name}")

    # `dtolnay/rust-toolchain` takes one singular, required `toolchain:` input.
    # A pin without it passes the SHA check and fails every job at runtime.

    def action_workflow(step: str) -> str:
        return (
            "permissions:\n  contents: read\n"
            "jobs:\n"
            "  build:\n"
            "    steps:\n"
            + step
        )

    toolchain_cases: list[tuple[str, str, bool]] = [
        (
            "a rust-toolchain step with a toolchain input is accepted",
            action_workflow(
                f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # stable\n"
                "        with:\n"
                "          toolchain: stable\n"
            ),
            False,
        ),
        (
            "a rust-toolchain step without a toolchain input is rejected",
            action_workflow(
                f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # stable\n"
            ),
            True,
        ),
        (
            "a rust-toolchain step with an empty toolchain input is rejected",
            action_workflow(
                f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # stable\n"
                "        with:\n"
                '          toolchain: ""\n'
            ),
            True,
        ),
        (
            "a rust-toolchain step with a flow-map with input is accepted",
            action_workflow(
                f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # stable\n"
                "        with: { toolchain: stable }\n"
            ),
            False,
        ),
        (
            "a rust-toolchain step with with before uses is accepted",
            action_workflow(
                "      - name: Rust\n"
                "        with:\n"
                "          toolchain: stable\n"
                f"        uses: dtolnay/rust-toolchain@{toolchain_sha} # stable\n"
            ),
            False,
        ),
        (
            "a rust-toolchain step with a leading with key is accepted",
            action_workflow(
                "      - with:\n"
                "          toolchain: stable\n"
                f"        uses: dtolnay/rust-toolchain@{toolchain_sha} # stable\n"
            ),
            False,
        ),
        (
            "quoted with and toolchain keys are accepted",
            action_workflow(
                f'      - "uses": dtolnay/rust-toolchain@{toolchain_sha} # stable\n'
                '        "with":\n'
                '          "toolchain": "1.89.0"\n'
            ),
            False,
        ),
        (
            "a following step toolchain cannot satisfy a missing with input",
            action_workflow(
                f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # stable\n"
                "      - uses: actions/checkout@11d5960a326750d5838078e36cf38b85af677262 # v4\n"
                "        with:\n"
                "          toolchain: stable\n"
            ),
            True,
        ),
        (
            "a rust-toolchain step with a multi-line flow-map with input is accepted",
            action_workflow(
                f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # stable\n"
                "        with: {\n"
                "          toolchain: stable\n"
                "        }\n"
            ),
            False,
        ),
        (
            "an empty with block followed by a sibling env toolchain is rejected",
            action_workflow(
                f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # stable\n"
                "        with:\n"
                "        env:\n"
                "          toolchain: stable\n"
            ),
            True,
        ),
        (
            "a comment naming the toolchain cannot satisfy a missing input",
            action_workflow(
                f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # toolchain: stable\n"
            ),
            True,
        ),
        (
            "a nested non-direct toolchain key is rejected",
            action_workflow(
                f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # stable\n"
                "        with:\n"
                "          settings:\n"
                "            toolchain: stable\n"
            ),
            True,
        ),
    ]
    for name, workflow, expect_problem in toolchain_cases:
        problems = check_workflow_action_pinning(workflow)
        if bool(problems) != expect_problem:
            verdict = "rejected" if problems else "accepted"
            wanted = "rejected" if expect_problem else "accepted"
            failures.append(f"{name}: expected {wanted}, got {verdict} ({problems or 'no problem'})")
            print(f"  FAIL {name}: expected {wanted}, got {verdict}")
        else:
            print(f"  ok   {name}")
    missing_toolchain = check_workflow_action_pinning(
        action_workflow(f"      - uses: dtolnay/rust-toolchain@{toolchain_sha} # stable\n")
    )
    if any("has no toolchain input" in problem for problem in missing_toolchain):
        print("  ok   a missing toolchain input is reported by name")
    else:
        failures.append(f"the toolchain diagnostic was not attributable: {missing_toolchain}")
        print(f"  FAIL the toolchain diagnostic was not attributable: {missing_toolchain}")

    # The two real departures from the default policy: the Eggpack-generated
    # workflow carries SHA pins without comments, and the staged-release
    # validator holds `contents: write` to read a draft.
    pin_without_comment = pin_base.replace(" # v4", "")
    write_base = pin_base.replace("contents: read", "contents: write", 1)
    no_permissions = pin_base.replace("permissions:\n  contents: read\n", "")
    policy_cases: list[tuple[str, list[str], bool]] = [
        (
            "generated workflow without version comments is accepted when exempt",
            check_workflow_action_pinning(
                pin_without_comment, require_version_comments=False
            ),
            False,
        ),
        (
            "a SHA pin without a version comment is still rejected by default",
            check_workflow_action_pinning(pin_without_comment),
            True,
        ),
        (
            "write-scope workflow is accepted when write is explicitly allowed",
            check_workflow_action_pinning(write_base, allow_write=True),
            False,
        ),
        (
            "write-scope workflow still needs an explicit permissions block",
            check_workflow_action_pinning(no_permissions, allow_write=True),
            True,
        ),
        (
            "write-scope workflow is still rejected under the default read-only policy",
            check_workflow_action_pinning(write_base),
            True,
        ),
        (
            "job-level write is accepted when the generated-workflow exception is allowed",
            check_workflow_action_pinning(pin_job_write, allow_job_write=True),
            False,
        ),
        (
            "multi-line flow write scope is accepted when write is explicitly allowed",
            check_workflow_action_pinning(
                pin_base.replace(
                    "permissions:\n  contents: read\n",
                    "permissions: {\n  contents: write\n}\n",
                    1,
                ),
                allow_write=True,
            ),
            False,
        ),
    ]
    for name, problems, expect_problem in policy_cases:
        if bool(problems) != expect_problem:
            verdict = "rejected" if problems else "accepted"
            wanted = "rejected" if expect_problem else "accepted"
            failures.append(f"{name}: expected {wanted}, got {verdict} ({problems or 'no problem'})")
            print(f"  FAIL {name}: expected {wanted}, got {verdict}")
        else:
            print(f"  ok   {name}")

    if failures:
        print(
            f"check-release-contract: self test FAILED ({len(failures)} case(s))",
            file=sys.stderr,
        )
        return 1
    print(
        "check-release-contract: self test passed; the toolchain rule "
        "rejects every floating shape and the publish rule rejects every "
        "publishing capability"
    )
    return 0


def main() -> int:
    if "--self-test" in sys.argv[1:]:
        return self_test()

    contract = load_toml(EGG / "distribution.toml")
    policy = json.loads((EGG / "github-policy.json").read_text(encoding="utf-8"))
    presentation = json.loads((EGG / "installer-presentation.json").read_text(encoding="utf-8"))
    pack = (EGG / "pack.toml").read_text(encoding="utf-8")
    cargo = load_toml(CARGO_TOML)

    product = contract["product"]["id"]
    if product != cargo["package"]["name"]:
        fail(
            f"contract product {product!r} does not match the package name "
            f"{cargo['package']['name']!r}"
        )

    contracted: dict[str, str] = {}
    aliases: dict[str, list[str]] = {}
    for entry in contract["targets"]:
        triple = entry["triple"]
        asset = entry["asset"]
        if asset["kind"] != "direct":
            fail(f"target {triple} is not a direct artifact; wrappers assume direct")
        contracted[triple] = (
            asset["asset"].replace("{product}", product).replace("{target}", triple)
        )
        sidecar = entry["checksum"]["sidecar"].replace(
            "{asset}", contracted[triple]
        )
        if sidecar != f"{contracted[triple]}.sha256":
            fail(f"target {triple} does not use a .sha256 sidecar of its asset")
        aliases[triple] = list(entry.get("aliases", []))

    if not contracted:
        fail("contract declares no targets")
    if len(set(contracted.values())) != len(contracted):
        fail("contracted asset names are not unique")

    workflow = WORKFLOW.read_text(encoding="utf-8")
    readme = README.read_text(encoding="utf-8")
    changelog = CHANGELOG.read_text(encoding="utf-8")

    # 1. The generated workflow must exercise exactly the contracted matrix.
    for triple in contracted:
        if triple not in workflow:
            fail(f"generated workflow does not mention target {triple}")
    for triple in CARGO_ONLY_TARGETS:
        if triple in workflow:
            fail(f"generated workflow claims the Cargo-only target {triple}")

    # 2. Installer presentation must stay internally consistent. The
    #    presentation names the product-owned wrappers that M010B lands; this
    #    milestone only owns the declared shape, so existence and executable
    #    bits are enforced by scripts/check-installer-contract.py from M010B.
    wrappers = presentation["mode"]["product_wrappers"]
    if presentation.get("schema_version") != 1:
        fail("installer-presentation.json must declare schema_version = 1")
    if set(presentation["mode"]) != {"product_wrappers"}:
        fail("installer-presentation.json declares an unsupported mode")
    for key in (
        "posix_source",
        "powershell_source",
        "generated_posix_name",
        "generated_powershell_name",
    ):
        if not isinstance(wrappers.get(key), str) or not wrappers[key]:
            fail(f"installer-presentation.json product_wrappers.{key} is missing")
    for key in ("posix_source", "powershell_source"):
        if not wrappers[key].startswith("packaging/"):
            fail(f"installer-presentation.json {key} must stay inside packaging/")
    for key in ("generated_posix_name", "generated_powershell_name"):
        if wrappers[key] in (wrappers["posix_source"], wrappers["powershell_source"]):
            fail(f"generated exact-release installer {wrappers[key]!r} would clobber a product wrapper")

    # 3. The README support matrix must not overstate the published set.
    if "Prebuilt release targets" not in readme:
        fail("README does not document a prebuilt release target matrix")
    for triple in contracted:
        if triple not in readme:
            fail(f"README does not document contracted target {triple}")
    for triple in CARGO_ONLY_TARGETS:
        if triple not in readme:
            fail(f"README does not document the Cargo-only target {triple}")

    # 4. Package metadata that the distribution contract implies.
    if cargo["package"].get("license") != "MIT OR Apache-2.0":
        fail("Cargo.toml license expression changed; the dual-license files must match")
    for license_file in ("LICENSE-MIT", "LICENSE-APACHE"):
        if not (ROOT / license_file).is_file():
            fail(f"{license_file} is missing but the SPDX expression claims it")
    if not cargo["package"].get("readme"):
        fail("Cargo.toml does not name a README for the package")
    include = [entry.lstrip("/") for entry in cargo["package"].get("include", [])]
    if not include:
        fail("Cargo.toml has no explicit package include allowlist")
    if "config.toml" not in include:
        fail("Cargo.toml include allowlist omits the embedded config.toml template")
    if cargo["package"].get("repository") != "https://github.com/dbowm91/cargo-cleanme":
        fail("Cargo.toml repository does not match the release origin")
    # The completion/manpage generator is a maintenance tool, not product
    # surface. It lives outside the allowlist on purpose.
    include_paths = [entry.lstrip("/") for entry in cargo["package"].get("include", [])]
    if any(path.startswith("xtask") for path in include_paths):
        fail("Cargo.toml include allowlist would publish the xtask generator")
    if not (ROOT / "xtask/src/main.rs").is_file():
        fail("the completion/manpage generator source is missing")

    # 5. Staging must remain draft-only and pinned to an exact source.
    if policy["staging"]["owner"] != "dbowm91" or policy["staging"]["repository"] != "cargo-cleanme":
        fail("github-policy.json staging target does not match the release origin")
    if policy["staging"]["tag_source"] != "dispatch_input":
        fail("github-policy.json staging must bind an exact dispatch-supplied tag")
    revision = policy["eggpack_tool"].get("revision", "")
    if len(revision) != 40 or any(c not in "0123456789abcdef" for c in revision):
        fail("eggpack tool must be pinned to an exact 40-hex Git revision")
    if "release_tag" not in workflow:
        fail("generated workflow does not bind an exact release tag input")
    if "gh release" in workflow or "--clobber" in workflow or "id-token" in workflow:
        fail("generated workflow contains a publication or clobber path")

    # 6. The declared Linux ABI floor must remain a build fact here, not a
    #    published support claim. cargo-cleanme advertises the glibc floor only
    #    after M010B runtime qualification, which has not happened yet.
    if "cargo_zigbuild" not in pack:
        fail("pack.toml no longer declares the Linux cross-build strategy")
    # The floor is a *build* fact until M010B's runtime qualification exists.
    # The README may name it while explicitly declining to claim it, so the
    # invariant is "mentioning it requires an explicit non-claim nearby", not
    # "the string may never appear" - which would forbid the honest
    # explanation of why the floor is not advertised yet.
    if "glibc 2.17" in readme.lower():
        non_claims = (
            "not yet claimed",
            "not advertised",
            "no runtime evidence",
            "until a release has been qualified",
        )
        if not any(phrase in readme.lower() for phrase in non_claims):
            fail(
                "README mentions the glibc 2.17 floor without an explicit "
                "statement that it is not yet qualified"
            )

    # 7. Release surfaces that must exist before any publication.
    if not RELEASE_CHECK.is_file():
        fail("scripts/release-check.sh is missing")
    if "## [0.1.0]" not in changelog and "## 0.1.0" not in changelog:
        fail("CHANGELOG.md has no 0.1.0 entry")

    # 8. The release builder must be one exact, recorded Rust release. This is
    #    a *producer* fact and is deliberately not the MSRV: MSRV stays the
    #    `rust-version` in Cargo.toml, and the exact builder is whatever
    #    qualified the shipped bytes.
    for problem in check_release_toolchains(
        load_toml(EGG / "pack.toml"), workflow, cargo["package"].get("rust-version")
    ):
        fail(problem)

    # 9. The candidate build stages a draft and never publishes.
    for problem in check_workflow_cannot_publish(workflow):
        fail(problem)

    # 10. Every workflow action is SHA-pinned under an explicit top-level token
    #     scope. Product-owned workflows carry version comments and are
    #     read-only; the Eggpack-generated workflow is comment-exempt, and the
    #     staged-release validator is allowed its contracted write scope.
    for workflow_path in sorted((ROOT / ".github" / "workflows").glob("*.yml")):
        generated = workflow_path.name == "release-binaries.yml"
        allow_write = workflow_path.name == "validate-staged-release.yml"
        for problem in check_workflow_action_pinning(
            workflow_path.read_text(encoding="utf-8"),
            require_version_comments=not generated,
            allow_write=allow_write,
            allow_job_write=generated,
        ):
            fail(f"{workflow_path.name}: {problem}")

    if errors:
        for error in errors:
            print(f"check-release-contract: {error}", file=sys.stderr)
        return 1
    print(
        f"check-release-contract: {len(contracted)} contracted targets, "
        f"{len(contracted) * 2 + 1} release assets, wrappers aligned"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
