# 实验 02：工具链选型与 axcpu 的 Sv32 补丁

> 日期：2026-12-10
> 目的：解决实验 01 留下的 rustc ICE，并修掉第一个真实的 64 位假设（axcpu 的 satp 模式）。
> 结果：确定可用工具链为 `nightly-2026-06-01`，axcpu 补丁生效。剩余错误集中在页表层（缺 Sv32）。

## 一、工具链矩阵

用同一份代码做了四组对照（都带 `--features qemu`）：

| 工具链 | rustc | ICE | AtomicU64 | axio 兼容 | 结果 |
|---|---|---|---|---|---|
| nightly-2026-02-25（StarryOS 指定） | 1.95.0 | **有**（page_table_multiarch、axdriver_virtio） | 有 | 兼容 | 失败 |
| nightly-2025-12-12 | — | **有**（page_table_multiarch） | 有 | 兼容 | 失败 |
| **nightly-2026-06-01** | 1.98.0 | **无** | **无** | **兼容** | 只剩页表 1 个错误 |
| nightly-2026-11-13 | — | 无 | 无 | **不兼容**（axio 46 个 BorrowedBuf 错误） | 失败 |

结论：**nightly-2026-06-01 是可用窗口**——ICE 已修、axio 还是旧 BorrowedBuf API。

### ICE 的根因

不是代码问题，是 rustc 的错误渲染器 bug：在 `throw_unresolved_import_error` 渲染"未解析导入"诊断时，`annotate_snippets` 的源码片段越界（`slice index starts at 17 but ends at 15`），panic 在 `library/core/src/slice/index.rs`。项目三用的 `RUSTFLAGS="-A warnings"` 只能绕警告渲染，绕不了这个。

2026-11 的 nightly 修了这个 bug，但同时把 core 的 `BorrowedBuf` 泛型化了（`BorrowedBuf<'data, T>`），axio 0.3.0-pre.1 写的是旧接口，于是 46 个 E0107/E0658。往上（0.5.0）跨了大版本，依赖方 axfs 等都锁在 0.3，升级不现实。

## 二、axcpu 补丁

### 问题

`axcpu-0.3.0-preview.8/src/riscv/asm.rs:75`：

```rust
unsafe { satp::set(satp::Mode::Sv39, 0, root_paddr.as_usize() >> 12) };
```

`riscv` crate 在 riscv32 下不提供 `Mode::Sv39`（只有 Sv32），编译直接报 E0599。

### 修法

补丁见 [`patches/axcpu-sv32.patch`](patches/axcpu-sv32.patch)：

```rust
pub unsafe fn write_user_page_table(root_paddr: PhysAddr) {
    unsafe {
        #[cfg(target_pointer_width = "64")]
        let mode = satp::Mode::Sv39;
        #[cfg(target_pointer_width = "32")]
        let mode = satp::Mode::Sv32;
        satp::set(mode, 0, root_paddr.as_usize() >> 12)
    };
}
```

**注意**：第一次用了 `if cfg!(...)` 写法，编译仍然报错——`cfg!()` 只影响运行时常量，两个分支的类型检查都会做，riscv32 下 `Sv39` 这个变体根本不存在。必须用 `#[cfg]` 属性让未选中的分支不参与编译。

### 落地方式

axcpu 是 crates.io 依赖，不在 StarryOS 仓库里。采用**本地 vendor + `[patch.crates-io]`**：

```toml
# StarryOS/Cargo.toml 末尾
[patch.crates-io]
axcpu = { path = "patches/axcpu" }
```

`patches/axcpu/` 是从 cargo registry 复制的 axcpu 源码，只改了 asm.rs 一处。这个方式对后续所有需要改的第三方 crate 都适用。

## 三、当前剩余错误

只剩 page_table_multiarch 一个（在 nightly-2026-06-01 下）：

```
error[E0432]: unresolved imports `crate::PageTable64`, `crate::PageTable64Cursor`
 --> page_table_multiarch-0.6.1/src/arch/riscv.rs:6:13
```

原因链：

1. `page_table_multiarch` 的 `lib.rs` 按 `target_pointer_width` 导出：64 位导出 `PageTable64`，32 位导出 `PageTable32`
2. 但 `src/arch/riscv.rs` 写死 `use crate::{PageTable64, ...}`，32 位下这个符号不存在
3. `arch/riscv.rs` 只定义了 `Sv39MetaData` 和 `Sv48MetaData`，没有 `Sv32MetaData`
4. 它的依赖 `page_table_entry-0.6.1` 也只有 `Rv64PTE`，没有 `Rv32PTE`

所以要补三样东西：

| 要补的 | 位置 | 内容 |
|---|---|---|
| `Rv32PTE` | page_table_entry | 32 位 PTE：PPN 22 位，flags 低 10 位（V/R/W/X/U/G/A/D/RSW），物理地址 34 位 |
| `Sv32MetaData` | page_table_multiarch/arch/riscv.rs | LEVELS=2，VA_MAX_BITS=32，PA_MAX_BITS=34 |
| 按位宽的别名 | page_table_multiarch/arch/riscv.rs | 32 位时 `PageTable32`/`PageTable32Cursor` + `Sv32PageTable` |

好消息是 `page_table_multiarch` 的 `bits32.rs` 已经存在，两级页表遍历逻辑是现成的（p1_index/p2_index），只差 RISC-V 的元数据和 PTE。

## 四、下一步

1. 复制 `page_table_entry` 和 `page_table_multiarch` 到 `patches/`，补上 Rv32PTE 和 Sv32MetaData
2. 把 `rust-toolchain.toml` 改成 `nightly-2026-06-01`（或者先不改，用 `cargo +nightly-2026-06-01` 验证）
3. 重新编译，收集下一层错误（预计进入 axplat/axruntime）
4. **回归验证**：换工具链后 riscv64 基线必须还能编能跑，这一步不能省

## 五、结论

riscv32 的第一层改造比预想的顺：真正需要动的只有 satp 模式（已解决）和页表层（待做）。原子操作、ICE 这些是工具链问题，选对版本就消失了，不需要改代码。
