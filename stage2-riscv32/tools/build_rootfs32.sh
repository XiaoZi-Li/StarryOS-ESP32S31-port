#!/usr/bin/env bash
# Build a static riscv32 busybox and a small ext4 rootfs image for StarryOS.
set -e
source "$HOME/.cargo/env" 2>/dev/null || export PATH="$HOME/.cargo/bin:$PATH"
source "$HOME/starry-esp32s31/starry-env.sh"

BASE="$HOME/starry-esp32s31"
SRC="$BASE/busybox-1.36.1"

if [ ! -d "$SRC" ]; then
    cd "$BASE"
    curl -fL -o busybox-1.36.1.tar.bz2 https://busybox.net/downloads/busybox-1.36.1.tar.bz2
    tar xf busybox-1.36.1.tar.bz2
fi

cd "$SRC"
make distclean >/dev/null 2>&1 || true
make defconfig >/dev/null
sed -i 's/^# CONFIG_STATIC is not set/CONFIG_STATIC=y/' .config
grep -q '^CONFIG_STATIC=y' .config || echo 'CONFIG_STATIC=y' >> .config
# The 'tc' applet pulls in kernel headers that the musl sysroot may lack.
sed -i 's/^CONFIG_TC=y/# CONFIG_TC is not set/' .config
sed -i 's/^CONFIG_INETD=y/# CONFIG_INETD is not set/' .config
# riscv32 has no legacy time32 `settimeofday` syscall.
sed -i 's/^CONFIG_HWCLOCK=y/# CONFIG_HWCLOCK is not set/' .config
yes "" | make ARCH=riscv CROSS_COMPILE=riscv32-linux-musl- oldconfig >/dev/null
# The musl.cc riscv32 toolchain only ships an ilp32d libc/libgcc, so the
# userland is hard-float for now (QEMU has F/D). Only force a non-PIE static
# executable, which the StarryOS loader expects.
make ARCH=riscv CROSS_COMPILE=riscv32-linux-musl- \
    EXTRA_CFLAGS="-no-pie" \
    EXTRA_LDFLAGS="-no-pie" \
    -j"$(nproc)"
echo "== busybox =="
file busybox
ls -lh busybox

ROOT="$BASE/rootfs32"
rm -rf "$ROOT"
mkdir -p "$ROOT"/{bin,sbin,etc,proc,sys,dev,tmp,root,usr/bin,usr/sbin}
cp busybox "$ROOT/bin/busybox"
chmod 755 "$ROOT/bin/busybox"
for app in sh ls cat echo env mount umount mkdir rmdir rm cp mv ps kill sleep dmesg uname id pwd test true false grep sed awk cut head tail wc ln chmod chown df du date hostname login su more less vi; do
    ln -sf busybox "$ROOT/bin/$app"
done
for app in init poweroff reboot halt; do
    ln -sf ../bin/busybox "$ROOT/sbin/$app"
done
ln -sf ../bin/busybox "$ROOT/usr/bin/[" 2>/dev/null || true

IMG="$BASE/StarryOS/rootfs-riscv32.img"
rm -f "$IMG"
dd if=/dev/zero of="$IMG" bs=1M count=64 status=none
mke2fs -q -t ext4 -F -O ^64bit,^metadata_csum,^has_journal -d "$ROOT" "$IMG"
echo "== rootfs =="
ls -lh "$IMG"
