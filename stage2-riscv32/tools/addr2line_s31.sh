#!/usr/bin/env bash
cd "$HOME/starry-esp32s31/StarryOS" || exit 1
ADDR2LINE="$HOME/starry-work/toolchains/riscv64-linux-musl-cross/bin/riscv64-linux-musl-addr2line"
for a in 0x5000e782 0x50075502 0x5000e756 0x5000e75c 0x5000e76c 0x5000e780; do
    echo "== $a =="
    "$ADDR2LINE" -f -e StarryOS_esp32s31.elf "$a"
done
