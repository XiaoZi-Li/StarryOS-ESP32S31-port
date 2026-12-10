#!/usr/bin/env bash
# Assemble an ext4 rootfs from the ESP32-S31 board's own rv32imac userland
# (BusyBox 1.38 + musl libc). This matches the real target ABI (soft-float).
set -e
BASE="$HOME/starry-esp32s31"
ROOT="$BASE/rootfs32"
UL="$BASE/board-userland"

if [ ! -x "$UL/busybox" ] || [ ! -f "$UL/libc.so" ]; then
    echo "missing $UL/busybox or libc.so" >&2
    exit 1
fi

rm -rf "$ROOT"
mkdir -p "$ROOT"/{bin,sbin,etc,proc,sys,dev,tmp,root,lib,usr/bin,usr/sbin}
cp "$UL/busybox" "$ROOT/bin/busybox"
cp "$UL/libc.so" "$ROOT/lib/libc.so"
chmod 755 "$ROOT/bin/busybox" "$ROOT/lib/libc.so"
ln -sf libc.so "$ROOT/lib/ld-musl-riscv32-sf.so.1"

for app in sh ls cat echo env mount umount mkdir rmdir rm cp mv ps kill sleep dmesg uname id pwd test true false grep sed awk cut head tail wc ln chmod chown df du date hostname login su more less vi; do
    ln -sf busybox "$ROOT/bin/$app"
done
for app in init poweroff reboot halt; do
    ln -sf ../bin/busybox "$ROOT/sbin/$app"
done

IMG="$BASE/StarryOS/rootfs-riscv32.img"
rm -f "$IMG"
dd if=/dev/zero of="$IMG" bs=1M count=64 status=none
mke2fs -q -t ext4 -F -O ^64bit,^metadata_csum,^has_journal -d "$ROOT" "$IMG"
echo "== rootfs (board userland) =="
ls -lh "$IMG"
