#!/usr/bin/env bash
# Copy the board-bringup source changes into the deliverable repository.
set -e
SRC="$HOME/starry-esp32s31/StarryOS"
DST=/mnt/e/Study/Study/Code/Rust/OPEN_SOURCE_OS_TRAINING_CAMP/starryos-esp32s31-port/stage2-riscv32/patches/board-bringup
rm -rf "$DST"
mkdir -p "$DST"/{axcpu/src/riscv,axruntime/src,axdriver/src,axfs-ng/src/fs/ext4,kernel/src/mm/aspace/backend,kernel/src/task,starryos/src}

cp "$SRC/patches/axcpu/src/trap.rs"                 "$DST/axcpu/src/trap.rs"
cp "$SRC/patches/axcpu/src/riscv/trap.rs"           "$DST/axcpu/src/riscv/trap.rs"
cp "$SRC/patches/axcpu/src/riscv/uspace.rs"         "$DST/axcpu/src/riscv/uspace.rs"
cp "$SRC/patches/axruntime/src/lib.rs"              "$DST/axruntime/src/lib.rs"
cp "$SRC/patches/axdriver/Cargo.toml"               "$DST/axdriver/Cargo.toml"
cp "$SRC/patches/axdriver/src/drivers.rs"           "$DST/axdriver/src/drivers.rs"
cp "$SRC/patches/axfs-ng/src/fs/ext4/inode.rs"      "$DST/axfs-ng/src/fs/ext4/inode.rs"
cp "$SRC/kernel/src/mm/mod.rs"                      "$DST/kernel/src/mm/mod.rs"
cp "$SRC/kernel/src/mm/loader.rs"                   "$DST/kernel/src/mm/loader.rs"
cp "$SRC/kernel/src/mm/aspace/backend/cow.rs"       "$DST/kernel/src/mm/aspace/backend/cow.rs"
cp "$SRC/kernel/src/task/user.rs"                   "$DST/kernel/src/task/user.rs"
cp "$SRC/kernel/Cargo.toml"                         "$DST/kernel/Cargo.toml"
cp "$SRC/Cargo.toml"                                "$DST/starryos/Cargo.toml"
cp "$SRC/src/main.rs"                               "$DST/starryos/src/main.rs"
cp "$SRC/src/init-board.sh"                         "$DST/starryos/src/init-board.sh"
# Keep the platform package in sync (it lives in the repo too).
cp "$SRC/patches/axplat-esp32s31/src/boot.rs"       /mnt/e/Study/Study/Code/Rust/OPEN_SOURCE_OS_TRAINING_CAMP/starryos-esp32s31-port/stage2-riscv32/patches/axplat-esp32s31/src/boot.rs
cp "$SRC/patches/axplat-esp32s31/src/init.rs"       /mnt/e/Study/Study/Code/Rust/OPEN_SOURCE_OS_TRAINING_CAMP/starryos-esp32s31-port/stage2-riscv32/patches/axplat-esp32s31/src/init.rs
cp "$SRC/patches/axplat-esp32s31/src/irq.rs"        /mnt/e/Study/Study/Code/Rust/OPEN_SOURCE_OS_TRAINING_CAMP/starryos-esp32s31-port/stage2-riscv32/patches/axplat-esp32s31/src/irq.rs
cp "$SRC/patches/axplat-esp32s31/src/mem.rs"        /mnt/e/Study/Study/Code/Rust/OPEN_SOURCE_OS_TRAINING_CAMP/starryos-esp32s31-port/stage2-riscv32/patches/axplat-esp32s31/src/mem.rs
cp "$SRC/patches/axplat-esp32s31/axconfig.toml"     /mnt/e/Study/Study/Code/Rust/OPEN_SOURCE_OS_TRAINING_CAMP/starryos-esp32s31-port/stage2-riscv32/patches/axplat-esp32s31/axconfig.toml
echo "copied to $DST"
find "$DST" -type f | sort
