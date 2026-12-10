#!/usr/bin/env bash
# Rebuild the riscv32 kernel, boot it in QEMU 11 with the board rootfs, and
# print the interesting lines. Logs persist under $HOME/starry-esp32s31/logs.
set -o pipefail
BASE="$HOME/starry-esp32s31"
LOGD="$BASE/logs"
mkdir -p "$LOGD"
source "$HOME/.cargo/env" 2>/dev/null || export PATH="$HOME/.cargo/bin:$PATH"
source "$BASE/starry-env.sh"
export RUSTUP_TOOLCHAIN=nightly-2026-06-01

cd "$BASE/StarryOS" || exit 1
make ARCH=riscv32 MEM=128M LOG="${LOG:-info}" build > "$LOGD/build.log" 2>&1 || {
    tail -25 "$LOGD/build.log"
    exit 1
}

QEMU="$HOME/qemu-build/qemu-11.1.4/build-riscv32/qemu-system-riscv32"
[ -x "$QEMU" ] || QEMU="qemu-system-riscv32"

timeout "${1:-12}" "$QEMU" \
    -machine virt -m 128M -nographic \
    -bios "$BASE/opensbi/build/platform/generic/firmware/fw_dynamic.bin" \
    -kernel StarryOS_riscv32-qemu-virt.elf \
    -drive file=rootfs-riscv32.img,if=none,format=raw,id=x0 \
    -device virtio-blk-pci,drive=x0 > "$LOGD/run.log" 2>&1

echo "=== markers ==="
grep -e auxv -e segfault -e "Enter user" -e Welcome -e "sh:" "$LOGD/run.log" || true
echo "=== tail ==="
tail -25 "$LOGD/run.log"
