#!/usr/bin/env python3
"""Compare Sysno variants referenced by the kernel against the riscv32 enum."""
import pathlib
import re
import sys

HOME = pathlib.Path.home()
TABLE = HOME / ".cargo/registry/src/mirrors.ustc.edu.cn-38d0e5eb5da2abae/syscalls-0.8.1/src/arch/riscv32.rs"
SRC = HOME / "starry-esp32s31/StarryOS/kernel/src"


def parse_table(path):
    names = {}
    for line in path.read_text().splitlines():
        m = re.match(r"\s*(\w+)\s*=\s*(\d+),\s*$", line)
        if m:
            names[m.group(1)] = int(m.group(2))
    return names


def main():
    table = parse_table(TABLE)
    print(f"riscv32 enum variants: {len(table)}")
    missing = {}
    for rs in SRC.rglob("*.rs"):
        text = rs.read_text(errors="replace")
        for m in re.finditer(r"Sysno::(\w+)", text):
            name = m.group(1)
            if name not in table:
                missing.setdefault(name, set()).add(str(rs.relative_to(SRC)))
    if not missing:
        print("all referenced Sysno variants exist for riscv32")
        return 0
    print(f"\nmissing variants: {len(missing)}")
    for name in sorted(missing):
        print(f"  {name:28s} <- {', '.join(sorted(missing[name]))}")
    return 1


if __name__ == "__main__":
    sys.exit(main())
