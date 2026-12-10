#!/usr/bin/env bash
# Build qemu-system-riscv32 (QEMU 11) for testing the board's rv32imac userland
# (which uses Zba/Zbb/Zbs instructions unsupported by Ubuntu's QEMU 6.2).
set -e
export PATH="$HOME/.local/bin:$PATH"
SRC="$HOME/qemu-build/qemu-11.1.4"
BUILD="$SRC/build-riscv32"
mkdir -p "$BUILD"
cd "$BUILD"
if [ ! -f config-host.mak ]; then
    "$SRC/configure" --prefix="$HOME/.local" \
        --target-list=riscv32-softmmu \
        --disable-gtk --disable-sdl --disable-vnc --disable-docs --disable-werror
fi
make -j"$(nproc)"
ls -lh qemu-system-riscv32
