#!/usr/bin/env bash
# Assemble the loader payload: kernel padded to 2 MiB + 2 MiB ext4 rootfs,
# then emit the size/CRC32 manifest for the stock s31-linux-loader.
set -e

BASE="$HOME/starry-esp32s31"
KERNEL="$BASE/StarryOS/StarryOS_esp32s31.bin"
ROOTFS="$BASE/rootfs-board.ext4"
OUT="$BASE/StarryOS_esp32s31_payload.bin"
PAD=$((0x200000))      # must match axconfig rootfs-paddr - 0x50000000
SIZE=$((PAD + 0x1ff000))

cp "$KERNEL" "$OUT"
truncate -s "$PAD" "$OUT"
cat "$ROOTFS" >> "$OUT"
truncate -s "$SIZE" "$OUT"

python3 /mnt/e/Study/Study/Code/Rust/OPEN_SOURCE_OS_TRAINING_CAMP/starryos-esp32s31-port/stage2-riscv32/tools/s31_manifest.py "$OUT" "$OUT.manifest"
ls -l "$OUT" "$OUT.manifest"
