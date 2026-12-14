#!/usr/bin/env python3
"""Measure each compiler on the benchmark schema.

Usage: generation.py

Runs every compiler several times and prints, as a Markdown table, the median time of one run
(process startup included) and the size of the modules it generated.

Frit is the release build in `target/`, which `generate.sh` makes. It leaves a file alone
when its contents are already right, so each of its runs is in an empty directory, where it
has to write everything as the other compilers do.
"""

import pathlib
import shutil
import statistics
import subprocess
import tempfile
import time

RUNS = 20
BENCH = pathlib.Path(__file__).resolve().parent.parent
COMPILERS = [
    ("Zap", "zap", ["zap", "zap.zap"]),
    ("Blink", "blink", ["blink", "blink", "--yes", "--quiet"]),
    ("BlinkBlox", "blinkblox", ["blinkblox", "blinkblox", "--yes", "--quiet"]),
]


FRIT = BENCH.parent / "target" / "release" / "frit"
FRIT_INPUTS = ["frit.toml", "schemas/frit.frit", "schemas/frit.lock"]


def lines(path):
    with open(path, encoding="utf-8") as file:
        return sum(1 for _ in file)


def frit_row():
    seconds = []
    sizes = {}
    for _ in range(RUNS):
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            for name in FRIT_INPUTS:
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy(BENCH / name, root / name)
            started = time.perf_counter()
            subprocess.run([FRIT, "build"], cwd=root, check=True)
            seconds.append(time.perf_counter() - started)

            generated = root / "generated" / "frit"
            for side in ("server", "client"):
                # A side needs its own modules and the shared ones.
                modules = [*generated.glob(f"{side}/**/*.luau"), *generated.glob("shared/**/*.luau")]
                sizes[side] = (
                    f"{sum(lines(path) for path in modules)} lines, "
                    f"{sum(path.stat().st_size for path in modules)} bytes, "
                    f"{len(modules)} files"
                )
    cells = [f"{statistics.median(seconds) * 1e3:.0f}", sizes["server"], sizes["client"]]
    return "| Frit | " + " | ".join(cells) + " |"


def main():
    print("| | Time to generate, ms | Server module | Client module |")
    print("| --- | --- | --- | --- |")
    for name, folder, command in COMPILERS:
        output = BENCH / "generated" / folder
        output.mkdir(parents=True, exist_ok=True)

        seconds = []
        for _ in range(RUNS):
            started = time.perf_counter()
            subprocess.run(
                command,
                cwd=BENCH / "schemas",
                check=True,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            seconds.append(time.perf_counter() - started)

        cells = [f"{statistics.median(seconds) * 1e3:.0f}"]
        for module in ("Server.luau", "Client.luau"):
            path = output / module
            cells.append(f"{lines(path)} lines, {path.stat().st_size} bytes")
        print(f"| {name} | " + " | ".join(cells) + " |")
    print(frit_row())


if __name__ == "__main__":
    main()
