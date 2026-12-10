# 实验 01：riscv32 首次编译，收集错误清单

> 日期：2026-12-10
> 目的：绕过 make，直接用 cargo 以 riscv32 为目标编译 StarryOS，把第一批真实错误收集下来，作为后续工作的地图。
> 结果：编译失败，共 7 类错误。完整日志见 `~/starry-esp32s31/riscv32-build-20261210.log`（34 处 error）。

## 方法

```bash
source ~/starry-esp32s31/starry-env.sh
cd ~/starry-esp32s31/StarryOS
rustup target add riscv32imafc-unknown-none-elf --toolchain nightly-2026-02-25

# 注意：default features 为空，必须带 qemu feature 才会真正编译内核
cargo build --release --target riscv32imafc-unknown-none-elf --features qemu
```

第一次不带 `--features qemu` 时 0.75 秒就"成功"了，但没有产出 `starryos` 二进制——因为 `Cargo.toml` 里 `default = []`，不启用任何平台代码。带上 `qemu` 后才进入真正的编译。

## 错误清单

| # | crate | 错误 | 位置 | 性质 |
|---|---|---|---|---|
| 1 | axfs_devfs 0.1.2 | `unresolved import core::sync::atomic::AtomicU64` | `src/urandom.rs:2` | 64 位原子假设 |
| 2 | axfs-ng-vfs 0.1.1 | 同上 `AtomicU64` | `src/mount.rs:8` | 64 位原子假设 |
| 3 | axcpu 0.3.0-preview.8 | `no variant Sv39 found for enum Mode` | `src/riscv/asm.rs:75` | 页表模式写死 Sv39 |
| 4 | page_table_multiarch 0.6.1 | rustc ICE（resolver 阶段 panic） | 库本身 | 编译器 bug 触发 |
| 5 | axdriver_virtio 0.1.4-preview.3 | rustc ICE（同 resolver 阶段） | 库本身 | 编译器 bug 触发 |
| 6 | lwext4_rust 0.2.0 | CMake 找不到 `riscv32-linux-musl-cc` | build.rs | 缺 riscv32 C 工具链 |
| 7 | rustc 本身 | `resolver_for_lowering_raw` panic ×2 | nightly-2026-02-25 | 编译器 bug |

## 逐项分析

### 1 / 2：AtomicU64 不存在

`riscv32imafc-unknown-none-elf` 没有 64 位原子操作。芯片虽然有 A 扩展，但 RV32 的 64 位原子（Amo64）需要 Zacas 扩展，S31 没有；Rust 的标准库也不给这个 target 提供 `AtomicU64`。

两个方向：

- 换成 `AtomicU32`：`axfs_devfs` 的 urandom 和 `axfs-ng-vfs` 的 mount 计数器是否真的需要 64 位，要看代码。计数溢出风险低的话直接降位。
- 用 `portable-atomic` crate：它能在没有硬件 64 位原子的平台上用锁模拟 `AtomicU64`，代价是性能。StarryOS 生态里可能已经有人在用。

### 3：axcpu 的 Sv39 写死

`src/riscv/asm.rs:75` 直接用了 `satp::Mode::Sv39`，编译器已经提示可以改成 `Sv32`。需要按 `target_pointer_width` 条件编译：

```rust
#[cfg(target_pointer_width = "64")]
let mode = satp::Mode::Sv39;
#[cfg(target_pointer_width = "32")]
let mode = satp::Mode::Sv32;
```

另外 satp 寄存器的位宽、PPN 字段宽度（Sv32 是 22 位，Sv39 是 44 位）在 `riscv` crate 里可能也有假设，要一起看。

### 4 / 5 / 7：rustc ICE

`nightly-2026-02-25`（rustc 1.95.0-nightly）在对 `page_table_multiarch` 和 `axdriver_virtio` 做名称解析（`resolver_for_lowering_raw`）时 panic。项目三时期用 `RUSTFLAGS="-A warnings"` 绕过过一个渲染警告的 ICE，但这次是解析阶段的另一个 bug，已经设了该参数仍然触发。

处理顺序：

1. 先试更新的 nightly（本机已装 `nightly-2026-11-13`），看 ICE 是否消失。如果消失，把 `rust-toolchain.toml` 的版本上调，代价是要确认 riscv64 基线在新工具链下还能编。
2. 如果新版还有，用 `cargo build -v` 单独定位触发 ICE 的那一行源码，做最小复现，再决定是绕代码还是等上游修。

**注意：ICE 不解决，后面所有错误都收集不全**，所以这是第一优先级。

### 6：lwext4 缺 riscv32 C 工具链

`lwext4_rust` 用 CMake 编译 ext4 的 C 代码，工具链文件写死 `riscv32-linux-musl-cc`。两条路：

- 装 riscv32 的 musl 交叉工具链（和现有的 riscv64-linux-musl-cross 对应）
- 先不编 ext4：把 `qemu` feature 里跟 ext4 相关的部分关掉，等核心跑通再回来

阶段二早期不需要 ext4（先用 initramfs 或内存根文件系统），建议先关掉，减少变量。

## 结论

第一批错误验证了之前的技术判断，而且比预想的好一点：`page_table_multiarch` 本身有 `bits32.rs`，是按 `target_pointer_width` 选实现的，不是完全没有 32 位支持；真正的硬改造在 `axcpu` 的 satp/页表模式、以及两个 crate 的 `AtomicU64`。

所有出问题的 crate 都是 crates.io 的第三方依赖，不在 StarryOS 仓库内。要改它们，需要定一个依赖修补策略：用 `[patch.crates-io]` 指向本地 fork，还是等上游。这是下一步要先决策的事。

## 下一步

1. 用 `nightly-2026-11-13` 重跑，确认 ICE 是否消失（P0，不解这个没法继续）
2. 定外部 crate 的修补方式（本地 vendor + `[patch.crates-io]`）
3. 改 `axcpu` 的 Sv39 → 按位宽选 Sv32
4. 改两个 crate 的 `AtomicU64`
5. 关掉 ext4，减少变量
6. 重新收集错误，直到进入 `axplat` / `axruntime` 的层次
