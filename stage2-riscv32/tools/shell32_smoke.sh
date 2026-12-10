#!/usr/bin/env bash
# Feed a few commands to the StarryOS riscv32 shell over the serial console.
set -o pipefail
BASE="$HOME/starry-esp32s31"
LOGD="$BASE/logs"
mkdir -p "$LOGD"
QEMU="$HOME/qemu-build/qemu-11.1.4/build-riscv32/qemu-system-riscv32"
[ -x "$QEMU" ] || QEMU="qemu-system-riscv32"
cd "$BASE/StarryOS" || exit 1

{
    sleep 1
    printf 'ls /\n'
    sleep 1
    printf 'echo STARLY-OK\n'
    sleep 1
    printf 'uname -a\n'
    sleep 2
} | timeout 14 "$QEMU" \
    -machine virt -m 128M -nographic \
    -bios "$BASE/opensbi/build/platform/generic/firmware/fw_dynamic.bin" \
    -kernel StarryOS_riscv32-qemu-virt.elf \
    -drive file=rootfs-riscv32.img,if=none,format=raw,id=x0 \
    -device virtio-blk-pci,drive=x0 > "$LOGD/shell.log" 2>&1

echo "=== shell markers ==="
grep -e "Welcome" -e "STARLY-OK" -e "StarryOS" -e "~ #" "$LOGD/shell.log" | tail -20
echo "=== console tail ==="
tail -20 "$LOGD/shell.log"
