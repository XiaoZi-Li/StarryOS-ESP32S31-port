#!/usr/bin/env bash
# Boot the riscv32 StarryOS kernel in QEMU with the virtio-blk rootfs.
set -o pipefail
cd "$HOME/starry-esp32s31/StarryOS" || exit 1
timeout "${1:-20}" qemu-system-riscv32 \
    -machine virt -m 128M -nographic \
    -bios "$HOME/starry-esp32s31/opensbi/build/platform/generic/firmware/fw_dynamic.bin" \
    -kernel StarryOS_riscv32-qemu-virt.elf \
    -drive file=rootfs-riscv32.img,if=none,format=raw,id=x0 \
    -device virtio-blk-pci,drive=x0 2>&1 | tee /tmp/run32.log
