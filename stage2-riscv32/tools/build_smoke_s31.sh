#!/usr/bin/env bash
set -e
TC="$HOME/starry-work/toolchains/riscv64-linux-musl-cross/bin"
SRC=/mnt/e/Study/Study/Code/Rust/OPEN_SOURCE_OS_TRAINING_CAMP/starryos-esp32s31-port/stage2-riscv32/tools
OUT="$HOME/starry-esp32s31/smoke"
mkdir -p "$OUT"
"$TC/riscv64-linux-musl-as" -march=rv32imac -mabi=ilp32 -o "$OUT/smoke.o" "$SRC/smoke_s31.S"
"$TC/riscv64-linux-musl-ld" -m elf32lriscv -T "$SRC/smoke_s31.ld" -o "$OUT/smoke.elf" "$OUT/smoke.o"
"$TC/riscv64-linux-musl-objcopy" -O binary "$OUT/smoke.elf" "$OUT/smoke.bin"
ls -l "$OUT/smoke.bin"
xxd -l 96 "$OUT/smoke.bin"
"$TC/riscv64-linux-musl-objdump" -d "$OUT/smoke.elf" | head -20
