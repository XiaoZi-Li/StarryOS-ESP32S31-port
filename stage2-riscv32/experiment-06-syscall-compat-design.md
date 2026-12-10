# 实验 06：syscall 兼容层设计

> 日期：2026-12-10
> 背景：`kernel/src/syscall/mod.rs` 的 `handle_syscall` 是一个巨大的 `match sysno`，直接匹配 riscv64 的 `Sysno` 变体名。riscv32 的表编号相同但名字不同，25 个变体匹配不上。
> 结论：需要按架构做变体映射，分三批实施。

## 一、精确映射表

用脚本解析 `syscalls-0.8.1` 的两个架构表得出（编号相同，名字不同）：

### A 批：纯改名，参数语义一致

| riscv64 名字 | 编号 | riscv32 名字 | 备注 |
|---|---|---|---|
| `fcntl` | 25 | `fcntl64` | 命令字相同，结构体可能不同 |
| `truncate` | 45 | `truncate64` | 长度是 64 位 |
| `ftruncate` | 46 | `ftruncate64` | 同上 |
| `statfs` | 43 | `statfs64` | 结构体字段位宽 |
| `fstatfs` | 44 | `fstatfs64` | 同上 |
| `sendfile` | 71 | `sendfile64` | offset 指针是 64 位 |
| `fadvise64` | 223 | `fadvise64_64` | offset/len 都是 64 位 |

### B 批：参数布局不同，要写适配

| riscv64 名字 | 编号 | riscv32 名字 | 差异 |
|---|---|---|---|
| `lseek` | 62 | `llseek` | **返回值拆两个寄存器**，offset 由两个参数传高位和低位 |
| `mmap` | 222 | `mmap2` | offset 的单位是 **4 KB**，不是字节 |
| `truncate`/`ftruncate` | 45/46 | `truncate64`/`ftruncate64` | 64 位长度拆两个参数 |
| `sendfile` | 71 | `sendfile64` | 64 位 offset 指针 |
| `fadvise64` | 223 | `fadvise64_64` | offset 和 len 都是 64 位拆参数 |

### C 批：time64 系列，结构体从 32 位时间变成 64 位

| riscv64 名字 | 编号 | riscv32 名字 | 编号 |
|---|---|---|---|
| `utimensat` | 88 | `utimensat_time64` | 412 |
| `pselect6` | 72 | `pselect6_time64` | 413 |
| `ppoll` | 73 | `ppoll_time64` | 414 |
| `clock_nanosleep` | 115 | `clock_nanosleep_time64` | 407 |
| `rt_sigtimedwait` | 137 | `rt_sigtimedwait_time64` | 421 |
| `futex` | 98 | `futex_time64` | 422 |
| `clock_gettime` | 113 | `clock_gettime64` | 403 |
| `clock_getres` | 114 | `clock_getres_time64` | 406 |
| `timer_gettime` | 108 | `timer_gettime64` | 408 |
| `timer_settime` | 110 | `timer_settime64` | 409 |

这些变体的 `timespec` 是 64 位时间字段（`__kernel_timespec`），内核里的处理函数如果按 64 位结构写，可以直接复用。

### D 批：riscv32 表里找不到对应变体，要单独确认

- `renameat`（38）：riscv32 表里没有，只有 `renameat2`（276）。可以用 `sys_renameat2(..., flags=0)` 实现。
- `fstat`（80）、`fstatat`（79）、`wait4`（260）、`nanosleep`（101）、`gettimeofday`（169）：在 riscv32 表里的命名和预期不同，需要用 Python 脚本把整个表打印出来逐个确认，不能猜。

## 二、实施方式

在 `handle_syscall` 的 match 里按架构分支。以 `fcntl` 为例：

```rust
#[cfg(not(target_arch = "riscv32"))]
Sysno::fcntl => sys_fcntl(uctx.arg0() as _, uctx.arg1() as _, uctx.arg2() as _),
#[cfg(target_arch = "riscv32")]
Sysno::fcntl64 => sys_fcntl(uctx.arg0() as _, uctx.arg1() as _, uctx.arg2() as _),
```

`renameat` 现有代码已经有 `#[cfg(not(target_arch = "riscv64"))]`，说明 riscv64 也没有这个变体。riscv32 下要么改成 `renameat2` 加 flags=0，要么把这个 cfg 再收窄。

### 参数布局不同的写法

以 `llseek` 为例，riscv32 的 ABI 是：

```
_llseek(fd, offset_high, offset_low, result_ptr, whence)
```

不是 `(fd, offset, whence)`。需要单独写一个 `sys_llseek_32` 把高低位拼成 `i64`，再把结果写回用户指针。

`mmap2` 的 offset 要乘以 4096 再传给内核。

## 三、实施顺序

1. **先做 A 批**（7 个纯改名），错误数从 25 降到 18，验证映射模板可行
2. **再做 C 批**（10 个 time64），结构体对齐即可，错误降到 8
3. **B 批**（5 个参数布局），每个单独写适配函数
4. **D 批**（5 个待查），先打印完整表确认名字，再处理

## 四、风险

- **time64 结构体**：`__kernel_timespec` 在 32 位下是 16 字节（两个 i64），如果内核处理函数里还在用 32 位的 `timespec`（8 字节），会读错数据。要确认 `sys_clock_gettime` 等函数的参数类型。
- **mmap2 的 offset 单位**：如果忘记乘 4096，映射地址会错位 4 GB，表现为用户程序崩溃。
- **llseek 的返回值**：32 位下 offset 通过用户指针返回，不是寄存器返回值。
- **不能只让编译过**：这些 syscall 是 busybox 启动的必经之路（fstat、mmap、clock_gettime），编译过但语义错，运行时会以各种诡异方式失败。

## 五、下一步

1. 用 Python 把 riscv32 表的 D 批名字确认
2. 按 A → C → B → D 的顺序改 `kernel/src/syscall/mod.rs`
3. 每批编译一次，记录错误数变化
4. 全部通过后接 `make ARCH=riscv32`
