#!/usr/bin/env bash
# Build a minimal static riscv32 program and place it as /bin/sh to smoke-test
# the user-space syscall path without busybox.
set -e
source "$HOME/.cargo/env" 2>/dev/null || export PATH="$HOME/.cargo/bin:$PATH"
source "$HOME/starry-esp32s31/starry-env.sh"
TC="$HOME/starry-esp32s31/toolchains/riscv32-linux-musl-cross/bin"

cat > /tmp/hello.c <<'EOF'
#include <unistd.h>
#include <string.h>
int main(void) {
    const char *msg = "hello from riscv32 user space\n";
    write(1, msg, strlen(msg));
    return 0;
}
EOF

"$TC/riscv32-linux-musl-gcc" -static -no-pie -O2 -o /tmp/hello /tmp/hello.c
file /tmp/hello

ROOT="$HOME/starry-esp32s31/rootfs32"
rm -f "$ROOT/bin/sh"
cp /tmp/hello "$ROOT/bin/sh"
chmod 755 "$ROOT/bin/sh"

IMG="$HOME/starry-esp32s31/StarryOS/rootfs-riscv32.img"
rm -f "$IMG"
dd if=/dev/zero of="$IMG" bs=1M count=64 status=none
mke2fs -q -t ext4 -F -O ^64bit,^metadata_csum,^has_journal -d "$ROOT" "$IMG"
echo "rootfs rebuilt with hello as /bin/sh"
