#!/usr/bin/env python3
"""Checks that THIRD-PARTY-NOTICES names, at the versions that the lockfile
gives, the crates that each shipped build carries under a licence that offers
no choice.

For each build in BUILDS, `cargo tree --locked` lists the crates that the build
carries on the build's targets. Only normal dependencies count, because a build
script or a procedural macro runs while building and ships in nothing. Hapto's
own crates are left out.

The file is in parts. The first part, which has no title, is a plugin's, and
each later part starts with a title between two lines of `=`. Each entry starts
with a title between two lines of `-`. An entry for crates names them and their
versions in its title, such as "tokio (Tokio Contributors), version 1.54.1". An
entry for a work in WORKS, which is not a crate, names each crate that its text
gives in backticks followed by a version, such as "`glib` 0.18.5". A crate in
backticks with no version after it is not named.

The check fails when:
- a build carries a crate whose licence offers no choice, or a crate that some
  entry names, and no part that covers the build names it at that version;
- a part names a crate at a version that no build that the part covers carries;
- a title has no author in brackets, names neither crates nor a work in WORKS,
  or names a different number of crates and versions;
- a part appears twice, a part that BUILDS names is missing, or the file names
  no crate;
- `cargo` fails, or `cargo tree` lists nothing for a build.

A crate offered under a choice of licences, such as "MIT OR Apache-2.0", needs
an entry only once some entry names it. The file names the crates of the objc2
project, some of which are offered under Zlib, Apache 2.0 or MIT, but not the
crates offered under MIT or Apache 2.0, which are most of the tree.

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

# The works that have entries and are not crates, as their titles name them
# before the author's bracket.
WORKS = {"VST 3 SDK", "WebView2 loader", "The gtk-rs bindings", "ICU4X", "Windows.Devices.Midi2"}

# An x86-64 PC, and an Arm PC as Arm64 and as Arm64EC. The app has no Arm64EC
# build.
WINDOWS = ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc", "arm64ec-pc-windows-msvc"]
WINDOWS_APP = ["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"]
LINUX = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"]
MACOS = ["aarch64-apple-darwin", "x86_64-apple-darwin"]
# The JUCE adapter also builds a plugin for iOS and Android.
JUCE_ONLY = ["aarch64-apple-ios", "aarch64-linux-android"]

# Each shipped build: what it is, the parts that cover it, its targets and the
# arguments that select it. The example gain has a page and both exporters, so
# its trees hold every other example's. An app also carries its plugin.
BUILDS = [
    ("a plugin", [PLUGIN], WINDOWS + LINUX + MACOS, ["-p", "hapto-example-gain"]),
    ("a plugin for the JUCE adapter", [PLUGIN], WINDOWS + LINUX + MACOS + JUCE_ONLY,
     ["-p", "hapto-example-eq", "--no-default-features", "--features", "cabi"]),
    ("the page's helper", [PLUGIN], LINUX, ["-p", "hapto-webview", "--features", "helper"]),
    ("an app on Windows", [PLUGIN, APP], WINDOWS_APP, ["-p", "hapto-example-gain", "--features", "standalone"]),
    ("an app on Linux", [PLUGIN, APP, APP_LINUX], LINUX,
     ["-p", "hapto-example-gain", "--features", "standalone"]),
    ("an app on Linux with PipeWire", [PLUGIN, APP, APP_LINUX, APP_PIPEWIRE], LINUX,
     ["-p", "hapto-example-gain", "--features", "standalone,hapto-standalone/pipewire"]),
    ("an app on macOS", [PLUGIN, APP, APP_MACOS], MACOS,
     ["-p", "hapto-example-gain", "--features", "standalone"]),
]

CRATE = r"[a-z0-9][a-z0-9_-]*"
# A version as cargo prints it, with any pre-release and build metadata, but
# without a full stop that ends a sentence.
VERSION = r"\d+\.\d+\.\d+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?"
CRATE_NAME = re.compile(CRATE)
VERSIONS = re.compile(VERSION)
QUOTED = re.compile(rf"`({CRATE})`\s+({VERSION})")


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


def entries(body: str) -> list[tuple[str, str]]:
    """A part's entries, each as its title joined into one line and its text."""
    lines = body.splitlines()
    found: list[tuple[str, list[str]]] = []
    index = 0
    while index < len(lines):
        if lines[index] == ENTRY_RULE:
            end = between(lines, index, ENTRY_RULE)
            found.append((" ".join(lines[index + 1:end]), []))
            index = end + 1
        else:
            if found:
                found[-1][1].append(lines[index])
            index += 1
    return [(title, "\n".join(text)) for title, text in found]


def entry_crates(title: str, text: str) -> list[tuple[str, str]]:
    """The crates and versions that an entry names, from its title, or from its
    text for a work in WORKS."""
    names_text, paren, _ = title.partition(" (")
    if not paren:
        raise CheckError(f"{NOTICES}: the title {title!r} names no author in brackets")
    if names_text in WORKS:
        return QUOTED.findall(text)
    names = re.split(r", | and ", names_text)
    if not all(CRATE_NAME.fullmatch(name) for name in names):
        raise CheckError(f"{NOTICES}: the title {title!r} names neither crates nor a work in WORKS")
    versions = VERSIONS.findall(title.rpartition(")")[2])
    if len(versions) == 1:
        versions *= len(names)
    if len(versions) != len(names):
        raise CheckError(f"{NOTICES}: the title {title!r} names {len(names)} crates and {len(versions)} versions")
    return list(zip(names, versions))


def no_choice(licence: str) -> bool:
    """Whether a licence expression offers no choice of licences, which is so
    when no OR, or cargo's older `/`, joins its terms outside brackets. A crate
    that names no licence counts, so that its notice is read by hand."""
    outside, depth = "", 0
    for char in licence:
        if char == ")":
            depth -= 1
        if depth == 0:
            outside += char
        if char == "(":
            depth += 1
    if outside.strip() == "()":
        return no_choice(licence.strip()[1:-1])
    return " OR " not in outside and "/" not in outside


def part_name(title: str) -> str:
    return "the plugin's part" if title == PLUGIN else f"the part {title!r}"


def listing(labels: list[str]) -> str:
    """Labels joined as a list in a sentence, such as "a, b and c"."""
    return " and ".join([", ".join(labels[:-1]), labels[-1]] if len(labels) > 1 else labels)


def problems(text: str, trees: dict[str, set[tuple[str, str, str]]]) -> list[str]:
    """Every way the file fails to name what the builds carry. `trees` holds
    the crates (name, version, licence) of each build in BUILDS, by label."""
    by_part = parts(text)
    for _, covering, _, _ in BUILDS:
        for title in covering:
            if title not in by_part:
                raise CheckError(f"{NOTICES}: no part is titled {title!r}")
    named = {part: {crate for title, body_text in entries(body) for crate in entry_crates(title, body_text)}
             for part, body in by_part.items()}
    listed = {name for crates in named.values() for name, _ in crates}
    if not listed:
        raise CheckError(f"{NOTICES}: no entry names a crate")
    unnamed: dict[tuple[str, str, str], list[str]] = {}
    carried: dict[str, set[tuple[str, str]]] = {part: set() for part in by_part}
    for label, covering, _, _ in BUILDS:
        crates = trees[label]
        if not crates:
            raise CheckError(f"cargo tree lists no crate for {label}")
        covered = set().union(*(named[part] for part in covering))
        for crate in crates:
            name, version, licence = crate
            if (no_choice(licence) or name in listed) and (name, version) not in covered:
                unnamed.setdefault(crate, []).append(label)
        for part in covering:
            carried[part] |= {(name, version) for name, version, _ in crates}
    found = [f"{name} {version} ({licence or 'no licence named'}) is carried by {listing(labels)}, "
             f"and no part that covers {'it' if len(labels) == 1 else 'them'} names it at that version"
             for (name, version, licence), labels in sorted(unnamed.items())]
    for part, crates in named.items():
        for name, version in sorted(crates - carried[part]):
            found.append(f"{part_name(part)} names {name} {version}, which no build that it covers carries")
    return found


def cargo(arguments: list[str]) -> str:
    """What a cargo command prints, or a CheckError with its errors."""
    command = ["cargo", *arguments]
    try:
        return subprocess.run(command, check=True, capture_output=True, text=True).stdout
    except subprocess.CalledProcessError as error:
        raise CheckError(f"{' '.join(command)} failed:\n{error.stderr.strip()}") from None


def workspace_crates() -> set[str]:
    out = cargo(["metadata", "--locked", "--no-deps", "--format-version", "1"])
    return {package["name"] for package in json.loads(out)["packages"]}


def tree(targets: list[str], arguments: list[str], own: set[str]) -> set[tuple[str, str, str]]:
    """The crates that a build carries on the targets, with their licences."""
    command = ["tree", "--locked", "--edges", "normal,no-proc-macro", "--prefix", "none",
               "--format", "{p}|{l}", *arguments]
    for target in targets:
        command += ["--target", target]
    crates = set()
    for line in cargo(command).splitlines():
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
        print(f"\n{len(found)} problem(s). Name each crate above at the version that its builds carry, in a "
              f"part that covers them, and correct or remove each version that no build carries.",
              file=sys.stderr)
        return 1
    print(f"{NOTICES} passes the check for {len(BUILDS)} builds")
    return 0


if __name__ == "__main__":
    sys.exit(main())
