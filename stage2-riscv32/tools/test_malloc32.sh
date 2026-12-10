#!/usr/bin/env bash
# Check whether malloc works in the musl.cc riscv32 userland under StarryOS.
set -e
source "$HOME/.cargo/env" 2>/dev/null || export PATH="$HOME/.cargo/bin:$PATH"
source "$HOME/starry-esp32s31/starry-env.sh"
TC="$HOME/starry-esp32s31/toolchains/riscv32-linux-musl-cross/bin"

cat > /tmp/malloctest.c <<'EOF'
#include <unistd.h>
#include <stdlib.h>
#include <string.h>
static void puts_(const char *s) { write(1, s, strlen(s)); }
int main(void) {
    void *p = malloc(1234);
    if (!p) { puts_("malloc failed\n"); return 1; }
    memset(p, 0x5a, 1234);
    free(p);
    puts_("malloc ok\n");
    return 0;
}
EOF

"$TC/riscv32-linux-musl-gcc" -static -no-pie -O2 -o /tmp/malloctest /tmp/malloctest.c
ROOT="$HOME/starry-esp32s31/rootfs32"
rm -rf "$ROOT"
mkdir -p "$ROOT"/{bin,lib,proc,sys,dev,tmp,root}
cp /tmp/malloctest "$ROOT/bin/sh"
chmod 755 "$ROOT/bin/sh"
IMG="$HOME/starry-esp32s31/StarryOS/rootfs-riscv32.img"
rm -f "$IMG"
dd if=/dev/zero of="$IMG" bs=1M count=64 status=none
mke2fs -q -t ext4 -F -O ^64bit,^metadata_csum,^has_journal -d "$ROOT" "$IMG"
echo done
