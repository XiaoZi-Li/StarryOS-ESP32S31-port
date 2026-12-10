#!/usr/bin/env bash
# Boot the riscv32 StarryOS kernel in QEMU with the virtio-blk rootfs.
set -o pipefail
cd "$HOME/starry-esp32s31/StarryOS" || exit 1
# Prefer the locally built QEMU 11 (supports Zba/Zbb/Zbs needed by the board
# userland); fall back to the system QEMU.
if [ -x "$HOME/qemu-build/qemu-11.1.4/build-riscv32/qemu-system-riscv32" ]; then
    QEMU="$HOME/qemu-build/qemu-11.1.4/build-riscv32/qemu-system-riscv32"
else
    QEMU="qemu-system-riscv32"
fi
timeout "${1:-20}" "$QEMU" \
    -machine virt -m 128M -nographic \
    -bios "$HOME/starry-esp32s31/opensbi/build/platform/generic/firmware/fw_dynamic.bin" \
    -kernel StarryOS_riscv32-qemu-virt.elf \
    -drive file=rootfs-riscv32.img,if=none,format=raw,id=x0 \
    -device virtio-blk-pci,drive=x0 2>&1 | tee /tmp/run32.log
