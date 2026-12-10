#!/usr/bin/env bash
# Boot and log every trap, then show the last faults with their PCs.
set -o pipefail
BASE="$HOME/starry-esp32s31"
LOGD="$BASE/logs"
mkdir -p "$LOGD"
QEMU="$HOME/qemu-build/qemu-11.1.4/build-riscv32/qemu-system-riscv32"
cd "$BASE/StarryOS" || exit 1
timeout "${1:-8}" "$QEMU" \
    -machine virt -m 128M -nographic \
    -bios "$BASE/opensbi/build/platform/generic/firmware/fw_dynamic.bin" \
    -kernel StarryOS_riscv32-qemu-virt.elf \
    -drive file=rootfs-riscv32.img,if=none,format=raw,id=x0 \
    -device virtio-blk-pci,drive=x0 \
    -d int -D "$LOGD/int.log" > "$LOGD/run-trace.log" 2>&1
echo "=== last traps ==="
tail -14 "$LOGD/int.log"
