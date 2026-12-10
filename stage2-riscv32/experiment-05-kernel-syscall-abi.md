# 实验 05：内核主体第一轮，syscall ABI 差异浮出水面

> 日期：2026-12-10
> 目的：清 `starry-kernel` 的 31 个错误。
> 结果：31 → 26。机械性错误修完，剩下的 25 个全是同一个根因：**riscv32 的 syscall 名称和 riscv64 不同**。

## 一、已修复

### config 的 riscv32 分支

`kernel/src/config/mod.rs` 原来只认 riscv64 / loongarch64 / x86_64 / aarch64，加了 riscv32 分支，并新建 `kernel/src/config/riscv32.rs`。

地址布局和 riscv64 的差别很大（riscv64 的用户空间到 0x3f_ffff_f000，32 位放不下）：

| 常量 | riscv64 | riscv32（新） |
|---|---|---|
| USER_SPACE_BASE | 0x1000 | 0x1000 |
| USER_SPACE_SIZE | 0x3f_ffff_f000 | **0x7fff_f000** |
| USER_STACK_TOP | 0x4_0000_0000 | **0x8000_0000** |
| USER_HEAP_BASE | 0x4000_0000 | 0x4000_0000 |
| USER_INTERP_BASE | 0x400_0000 | 0x400_0000 |
| SIGNAL_TRAMPOLINE | 0x6000_1000 | 0x6000_1000 |

核心思路：4 GiB 虚拟空间里，用户态占低 2 GiB（0x0–0x8000_0000），内核占高 2 GiB。

### eventfd 的 64 位计数器

`kernel/src/file/event.rs` 的 `count: AtomicU64` 是 eventfd 的语义要求（Linux eventfd 就是 64 位计数）。不能降成 32 位，改用 `portable-atomic` 的 `AtomicU64`（在无硬件 64 位原子的平台上用锁模拟）：

- `kernel/Cargo.toml` 加 `portable-atomic = "1"`
- `event.rs` 改为 `use portable_atomic::AtomicU64;`

### msg.rs 的类型

`msqid_ds` 的字段是 `__kernel_size_t`，riscv32 下是 u32、riscv64 下是 u64。把写死的 `as u64` 改成 `as __kernel_size_t`，两边都对。

## 二、关键发现：32 位 syscall 表的名字不同

剩下 25 个错误全部是同一类：

```
error[E0599]: no variant named `renameat` found for enum `Sysno`
error[E0599]: no variant named `fcntl` found for enum `Sysno`
error[E0599]: no variant named `mmap` found for enum `Sysno`
...
```

对比 `syscalls-0.8.1` 的两个架构表，**编号相同，名字不同**：

| 编号 | riscv64 的名字 | riscv32 的名字 |
|---|---|---|
| 25 | `fcntl` | `fcntl64` |
| 43 | `statfs` | `statfs64` |
| 45 | `truncate` | `truncate64` |
| 46 | `ftruncate` | `ftruncate64` |
| 62 | `lseek` | `llseek` |
| 222 | `mmap` | `mmap2` |
| 88 | `utimensat` | `utimensat_time64`（412） |
| 38 | `renameat` | 表里没有，只有 `renameat2`（276） |

这不是 crate 的 bug，是 Linux 32 位 ABI 的真实差异：32 位程序用 64 位文件偏移和大文件变体（`*64`），时间结构用 `time64` 版本。这些变体的**参数布局也不同**（64 位 offset 拆成两个 32 位寄存器传）。

所以不能简单重命名，要在 syscall 分发层做真正的 32 位适配。

## 三、下一步：syscall 兼容层

25 个变体分三类，处理方式不同：

1. **纯重命名**（参数布局一致）：如 `fcntl64` 对 `fcntl`。可以在分发宏里按架构映射。
2. **参数布局不同**（64 位值拆两个寄存器）：如 `truncate64`、`lseek`（llseek）、`mmap2`、`sendfile`。需要写 32 位的参数拼装逻辑。
3. **语义不同**：`utimensat_time64` 用 64 位 timespec，`renameat` 缺失需要用 `renameat2` 实现。

建议顺序：

1. 先看 `kernel/src/syscall/mod.rs` 的分发宏怎么写的，评估能否按架构加别名
2. 纯重命名的先映射，让错误数降下来
3. 参数布局不同的单独写适配函数，这是真正的工作量
4. `renameat` 用 `renameat2`（flags=0）实现

## 四、当前状态

- 第三方依赖：全部编过
- starry-kernel：26 个错误，全部是 syscall 表差异（25 个 E0599）+ 1 个 E0308
- 补丁存档：`patches/kernel-riscv32-round1.patch`（238 行）
- 平台层（axplat-riscv32-qemu-virt）还没开始
