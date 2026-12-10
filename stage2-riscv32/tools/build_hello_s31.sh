#!/usr/bin/env bash
# Build a tiny static riscv32 ELF that only uses write/exit, to test the user
# space entry path on the board without busybox or the dynamic loader.
set -e
TC="$HOME/starry-esp32s31/toolchains/riscv32-linux-musl-cross/bin"
SRC=/mnt/e/Study/Study/Code/Rust/OPEN_SOURCE_OS_TRAINING_CAMP/starryos-esp32s31-port/stage2-riscv32/tools
OUT="$HOME/starry-esp32s31/hello_s31"
mkdir -p "$OUT"

cat > "$OUT/hello.ld" <<'EOF'
ENTRY(_start)
PHDRS
{
    text PT_LOAD FILEHDR PHDRS FLAGS(5);
}
SECTIONS
{
    . = 0x10054;
    .text : { *(.text) *(.text.*) *(.rodata) *(.rodata.*) } :text
}
EOF

"$TC/riscv32-linux-musl-as" -march=rv32imac -mabi=ilp32 -o "$OUT/hello.o" "$SRC/hello_s31.S"
# FILEHDR/PHDRS make the first LOAD start at file offset 0 (vaddr 0x10000),
# with the code at 0x11000. The StarryOS ELF parser requires the program
# header table to be covered by a LOAD segment.
"$TC/riscv32-linux-musl-ld" -m elf32lriscv --no-relax -T "$OUT/hello.ld" -o "$OUT/hello" "$OUT/hello.o"
# Pad to a full 4 KiB page: the StarryOS COW file backend reads whole pages,
# and the tiny ext4 image uses 1 KiB blocks, so a short file can make the
# final page read run past EOF.
truncate -s 4096 "$OUT/hello"
"$TC/riscv32-linux-musl-readelf" -h -l "$OUT/hello" | head -30
ls -l "$OUT/hello"
