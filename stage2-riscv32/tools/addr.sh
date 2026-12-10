#!/usr/bin/env bash
# Locate an address in the riscv32 kernel ELF: nearest symbol + surrounding disassembly.
set -e
ELF="$HOME/starry-esp32s31/StarryOS/StarryOS_riscv32-qemu-virt.elf"
LLVM="$HOME/.rustup/toolchains/nightly-2026-06-01-x86_64-unknown-linux-gnu/lib/rustlib/x86_64-unknown-linux-gnu/bin"
ADDR="$1"
echo "== nearest symbols =="
"$LLVM/llvm-nm" -n "$ELF" | awk -v a="$ADDR" 'strtonum("0x" $1) <= strtonum("0x" a) { line=$0 } END { print line }'
echo "== disassembly =="
START=$(printf "%x" $(( $ADDR - 16 )))
END=$(printf "%x" $(( $ADDR + 32 )))
"$LLVM/llvm-objdump" -d --start-address="0x$START" --stop-address="0x$END" "$ELF"
