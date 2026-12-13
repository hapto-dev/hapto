#!/usr/bin/env python3
"""THIRD-PARTY-NOTICES names the crates that each shipped build carries.

Reads THIRD-PARTY-NOTICES, and with `cargo tree --locked` the crates that each
build in BUILDS carries on the targets that CI builds for. Only normal
dependencies count, because a build script or a procedural macro runs while
building and ships in nothing. Hapto's own crates are left out.

The file is in parts. The first part, which has no title, is a plugin's, and
each later part starts with a title between two lines of `=`. Each entry starts
with a title between two lines of `-` that names its crates and their versions,
such as "tokio (Tokio Contributors), version 1.54.1". A title with a name that
holds a capital, a space or a dot names a work that is not a crate, such as the
VST 3 SDK, and is skipped. A part names a crate when one of its titles names it
or its text quotes the name in backticks.

The check fails when:
- a build carries a crate whose licence offers no choice, or a crate that some
  entry's title names, and no part that covers the build names it;
- an entry's title names a crate at a version that no build carries;
- the file has no title that names a crate, a part in BUILDS is missing, or
  `cargo tree` lists nothing for a build.

A crate offered under a choice of licences, such as "MIT OR Apache-2.0", is
required only once a title names it. The file names the objc2 project's crates,
which offer Zlib, Apache 2.0 or MIT, but not the crates offered under MIT or
Apache 2.0, which are most of the tree.

Usage: python3 scripts/check-notices.py
"""

import json
import re
import subprocess
import sys
from pathlib import Path

NOTICES = Path("THIRD-PARTY-NOTICES")

PART_RULE = "=" * 79
ENTRY_RULE = "-" * 79

# The parts' titles. The plugin's part has none.
PLUGIN = ""
APP = "A standalone app built with hapto-standalone"
APP_LINUX = "A standalone app on Linux"
APP_PIPEWIRE = "A standalone app on Linux with the pipewire feature"
APP_MACOS = "A standalone app on macOS"

WINDOWS = ["x86_64-pc-windows-msvc"]
LINUX = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"]
MACOS = ["aarch64-apple-darwin", "x86_64-apple-darwin"]

# Each shipped build: what it is, the parts that cover it, its targets and the
# arguments that select it. The example gain has a page and both exporters, so
# its trees hold every other example's. An app also carries its plugin.
BUILDS = [
    ("a plugin", [PLUGIN], WINDOWS + LINUX + MACOS, ["-p", "hapto-example-gain"]),
    ("a plugin for the JUCE adapter", [PLUGIN], WINDOWS + LINUX + MACOS,
     ["-p", "hapto-example-eq", "--no-default-features", "--features", "cabi"]),
    ("the page's helper", [PLUGIN], LINUX, ["-p", "hapto-webview", "--features", "helper"]),
    ("an app on Windows", [PLUGIN, APP], WINDOWS, ["-p", "hapto-example-gain", "--features", "standalone"]),
    ("an app on Linux", [PLUGIN, APP, APP_LINUX], LINUX,
     ["-p", "hapto-example-gain", "--features", "standalone"]),
    ("an app on Linux with PipeWire", [PLUGIN, APP, APP_LINUX, APP_PIPEWIRE], LINUX,
     ["-p", "hapto-example-gain", "--features", "standalone,hapto-standalone/pipewire"]),
    ("an app on macOS", [PLUGIN, APP, APP_MACOS], MACOS,
     ["-p", "hapto-example-gain", "--features", "standalone"]),
]

CRATE = re.compile(r"[a-z0-9][a-z0-9_-]*")
QUOTED = re.compile(r"`([a-z0-9][a-z0-9_-]*)`")
VERSION = re.compile(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?")


class CheckError(Exception):
    pass


def between(lines: list[str], start: int, rule: str) -> int:
    """The index of the rule that closes the title opened at `start`."""
    try:
        return lines.index(rule, start + 1)
    except ValueError:
        raise CheckError(f"{NOTICES}:{start + 1}: a title is not closed by a second rule") from None


def parts(text: str) -> dict[str, str]:
    """The file's parts by title, the plugin's under the empty title."""
    found: dict[str, str] = {}
    title, body = PLUGIN, []
    lines = text.splitlines()
    index = 0
    while index < len(lines):
        if lines[index] == PART_RULE:
            end = between(lines, index, PART_RULE)
            found[title] = "\n".join(body)
            title, body = " ".join(lines[index + 1:end]).strip(), []
            if title in found:
                raise CheckError(f"{NOTICES}: the part {title!r} appears twice")
            index = end + 1
            continue
        body.append(lines[index])
        index += 1
    found[title] = "\n".join(body)
    return found


def titles(body: str) -> list[str]:
    """The titles of a part's entries, each joined into one line."""
    lines = body.splitlines()
    found = []
    index = 0
    while index < len(lines):
        if lines[index] == ENTRY_RULE:
            end = between(lines, index, ENTRY_RULE)
            found.append(" ".join(lines[index + 1:end]))
            index = end + 1
        else:
            index += 1
    return found


def title_crates(title: str) -> list[tuple[str, str]]:
    """The crates and versions that an entry's title names, or none for a work
    that is not a crate."""
    names_text, paren, _ = title.partition(" (")
    if not paren:
        raise CheckError(f"{NOTICES}: the title {title!r} names no author in brackets")
    names = re.split(r", | and ", names_text)
    if not all(CRATE.fullmatch(name) for name in names):
        return []
    versions = VERSION.findall(title.rpartition(")")[2])
    if len(versions) == 1:
        versions *= len(names)
    if len(versions) != len(names):
        raise CheckError(f"{NOTICES}: the title {title!r} names {len(names)} crates and {len(versions)} versions")
    return list(zip(names, versions))


def no_choice(licence: str) -> bool:
    """Whether a licence expression offers no choice of licences. A crate that
    names no licence counts, so that its notice is read by hand."""
    return " OR " not in licence and "/" not in licence


def problems(text: str, trees: dict[str, set[tuple[str, str, str]]]) -> list[str]:
    """Every way the file fails to name what the builds carry. `trees` holds
    the crates (name, version, licence) of each build in BUILDS, by label."""
    by_part = parts(text)
    for _, covering, _, _ in BUILDS:
        for title in covering:
            if title not in by_part:
                raise CheckError(f"{NOTICES}: no part is titled {title!r}")
    titled = {part: [crate for title in titles(body) for crate in title_crates(title)]
              for part, body in by_part.items()}
    listed = {name for crates in titled.values() for name, _ in crates}
    if not listed:
        raise CheckError(f"{NOTICES}: no entry's title names a crate")
    named = {part: {name for name, _ in titled[part]} | set(QUOTED.findall(body))
             for part, body in by_part.items()}
    unnamed: dict[tuple[str, str, str], list[str]] = {}
    for label, covering, _, _ in BUILDS:
        crates = trees[label]
        if not crates:
            raise CheckError(f"cargo tree lists no crate for {label}")
        covered = set().union(*(named[part] for part in covering))
        for crate in crates:
            name, _, licence = crate
            if (no_choice(licence) or name in listed) and name not in covered:
                unnamed.setdefault(crate, []).append(label)
    found = [f"{name} {version} ({licence or 'no licence named'}) is carried by {', '.join(labels)}, "
             f"and no part that covers {'it' if len(labels) == 1 else 'them'} names it"
             for (name, version, licence), labels in sorted(unnamed.items())]
    carried = {(name, version) for crates in trees.values() for name, version, _ in crates}
    for part, crates in titled.items():
        for name, version in crates:
            if (name, version) not in carried:
                found.append(f"the part {part or 'for a plugin'!r} names {name} {version}, which no build carries")
    return found


def workspace_crates() -> set[str]:
    out = subprocess.run(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
        check=True, capture_output=True, text=True,
    ).stdout
    return {package["name"] for package in json.loads(out)["packages"]}


def tree(targets: list[str], arguments: list[str], own: set[str]) -> set[tuple[str, str, str]]:
    """The crates that a build carries on the targets, with their licences."""
    command = ["cargo", "tree", "--locked", "--edges", "normal,no-proc-macro", "--prefix", "none",
               "--format", "{p}|{l}", *arguments]
    for target in targets:
        command += ["--target", target]
    out = subprocess.run(command, check=True, capture_output=True, text=True).stdout
    crates = set()
    for line in out.splitlines():
        package, bar, licence = line.strip().partition("|")
        if not bar:
            continue
        name, version = package.split()[:2]
        if name not in own:
            crates.add((name, version.removeprefix("v"), licence.removesuffix("(*)").strip()))
    return crates


def main() -> int:
    try:
        own = workspace_crates()
        trees = {label: tree(targets, arguments, own) for label, _, targets, arguments in BUILDS}
        found = problems(NOTICES.read_text(encoding="utf-8"), trees)
    except CheckError as error:
        print(error, file=sys.stderr)
        return 1
    for problem in found:
        print(problem, file=sys.stderr)
    if found:
        print(f"\n{len(found)} problem(s): name each crate in the part for the build that carries it, "
              f"at the version it is carried at.", file=sys.stderr)
        return 1
    print(f"{NOTICES} names what {len(BUILDS)} builds carry")
    return 0


if __name__ == "__main__":
    sys.exit(main())
