#!/usr/bin/env bash
# Build the small ext4 rootfs that is appended to the StarryOS board payload.
#
# The image is exactly ROOTFS_SIZE bytes so the kernel can use a fixed RAM
# disk region (see rootfs-paddr/rootfs-size in axconfig.toml).
set -e

BASE="$HOME/starry-esp32s31"
ROOT="$BASE/rootfs-board"
IMG="$BASE/rootfs-board.ext4"
USERLAND="$BASE/board-userland"
SIZE=$((0x1ff000))     # 2044 KiB, must match axconfig.toml
BLOCKS=$((SIZE / 1024))

rm -rf "$ROOT"
mkdir -p "$ROOT"/{bin,lib,etc,root,tmp,dev,proc,sys,run}
cp "$USERLAND/busybox" "$ROOT/bin/busybox"
chmod 755 "$ROOT/bin/busybox"
# musl's libc.so is also the dynamic linker. Keep the same layout as the
# working QEMU rootfs: a real libc.so plus the ld-musl-* symlink.
cp "$USERLAND/libc.so" "$ROOT/lib/libc.so"
chmod 755 "$ROOT/lib/libc.so"
ln -sf libc.so "$ROOT/lib/ld-musl-riscv32-sf.so.1"

# Static write/exit test binary, handy for isolating fork/exec from the
# dynamic loader.
if [ -f "$BASE/hello_s31/hello" ]; then
    cp "$BASE/hello_s31/hello" "$ROOT/hello"
    chmod 755 "$ROOT/hello"
fi

# BusyBox dispatches on argv[0], so create the usual applet links.
for applet in \
    sh ash ls cat cp mv rm mkdir rmdir ln chmod chown touch stat \
    dd df du free ps kill killall sleep date uname uptime dmesg \
    mount umount mknod sync reboot poweroff halt clear stty tty \
    echo printf test [ true false env pwd id whoami grep sed awk \
    cut head tail wc sort uniq find xargs tar gzip gunzip hexdump od \
    vi top ping ifconfig ip route netstat nc wget mdev chroot su login; do
    ln -sf busybox "$ROOT/bin/$applet"
done

# For bring-up tests: replace /bin/sh with a standalone ELF (e.g. the tiny
# write/exit hello) to isolate user space from the dynamic loader.
if [ -n "${SH_OVERRIDE:-}" ]; then
    rm -f "$ROOT/bin/sh"
    cp "$SH_OVERRIDE" "$ROOT/bin/sh"
    chmod 755 "$ROOT/bin/sh"
fi

cat > "$ROOT/etc/passwd" <<'EOF'
root:x:0:0:root:/root:/bin/sh
EOF
cat > "$ROOT/etc/group" <<'EOF'
root:x:0:
EOF
cat > "$ROOT/etc/hostname" <<'EOF'
starry-s31
EOF
cat > "$ROOT/etc/fstab" <<'EOF'
# filesystems are mounted by StarryOS
EOF
cat > "$ROOT/root/.profile" <<'EOF'
export HOME=/root
export PATH=/bin:/sbin:/usr/bin:/usr/sbin
EOF

rm -f "$IMG"
truncate -s "$SIZE" "$IMG"
# Keep the feature set within what lwext4 supports and save space: no journal,
# no checksums, no 64-bit block numbers, no flex_bg, no htree. A tiny inode
# table is enough for the handful of files above.
# ext2 keeps the on-disk inode layout simple (no extents / extra_isize);
# lwext4 mounts it through the same ext4 driver.
mke2fs -q -F -t ext2 -b 1024 -I 128 -N 256 -O ^resize_inode \
    -d "$ROOT" "$IMG" "$BLOCKS"

echo "rootfs image: $IMG"
ls -l "$IMG"
dumpe2fs -h "$IMG" 2>/dev/null | grep -E 'Block count|Block size|Inode count|Filesystem features'
e2fsck -fn "$IMG" >/dev/null && echo "e2fsck: clean"
