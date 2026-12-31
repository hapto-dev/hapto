#!/usr/bin/env python3
"""Checks that an x64 PC refuses to load the Arm modules of a VST3 bundle.

Some hosts, such as those built with JUCE, load every module in a bundle,
whatever its folder. So each Arm module has to be one that Windows refuses on an
x64 PC with ERROR_BAD_EXE_FORMAT (193). It loads an Arm64EC module there, whose
header names x64, and the host crashes, though not with every version of the
linker. That is why a run of a host doesn't show whether a bundle is safe.

The check loads each module in a process of its own, because a module that
crashes takes its process with it. It fails when:
- an x64 PC loads a module outside x86_64-win, or crashes on it, or refuses it
  with another error;
- the module in x86_64-win doesn't load;
- a bundle has no module in x86_64-win, or none outside it;
- this isn't an x64 PC with Windows.

Usage: python scripts/check-arm-modules.py BUNDLE...
"""

import platform
import subprocess
import sys
from pathlib import Path

ERROR_BAD_EXE_FORMAT = 193
X64 = "x86_64-win"

# Prints 0 once the module has loaded, else Windows' error.
LOAD = """
import ctypes, sys
try:
    ctypes.WinDLL(sys.argv[1])
except OSError as error:
    print(error.winerror)
else:
    print(0)
"""


def load(module: Path) -> str:
    """Returns what a load of `module` printed, or nothing when it crashed."""
    run = subprocess.run(
        [sys.executable, "-c", LOAD, str(module.resolve())],
        capture_output=True,
        text=True,
        check=False,
    )
    return run.stdout.strip()


def problems(loads: dict[str, str]) -> list[str]:
    """Returns what is wrong with a bundle, from what a load of the module in
    each of its folders printed."""
    found = []
    if X64 not in loads:
        found.append(f"no module in {X64}")
    if not set(loads) - {X64}:
        found.append("no Arm module")
    for folder, printed in sorted(loads.items()):
        wanted = "0" if folder == X64 else str(ERROR_BAD_EXE_FORMAT)
        if printed != wanted:
            got = {"0": "loaded", "": "crashed"}.get(printed, f"gave error {printed}")
            found.append(f"{folder} {got}, and not {wanted}")
    return found


def main(bundles: list[str]) -> int:
    if not bundles:
        print("usage: python scripts/check-arm-modules.py BUNDLE...", file=sys.stderr)
        return 2
    if (sys.platform, platform.machine()) != ("win32", "AMD64"):
        print("this check needs an x64 PC with Windows", file=sys.stderr)
        return 2
    failed = False
    for bundle in map(Path, bundles):
        modules = sorted(bundle.glob("Contents/*-win/*.vst3"))
        loads = {module.parent.name: load(module) for module in modules}
        found = problems(loads)
        failed = failed or bool(found)
        print(f"{bundle.name}: {'; '.join(found) or 'ok, ' + ', '.join(loads)}")
    return int(failed)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
