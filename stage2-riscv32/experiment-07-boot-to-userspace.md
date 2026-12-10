# 实验 07：riscv32 内核跑通到用户态

> 日期：2026-12-10
> 目标：在 QEMU riscv32 上把 StarryOS 启动到用户态，为 ESP32-S31 上板做最后一段验证。
> 结果：**内核完整初始化并成功执行用户程序**；busybox shell 受限于 QEMU 6.2 的指令集支持，正在用 QEMU 11 复核。

## 一、syscall 兼容层落地

按 experiment-06 的设计改完 `kernel/src/syscall/mod.rs`，25 个 E0599 + 1 个 E0308 全部清零。

### 关键决策：用 musl 的实际行为决定映射

用 riscv32 musl 交叉工具链编译探针，反汇编确认了真实 syscall 编号（而不是猜）：

| 用户态 API | 实际 syscall |
|---|---|
| stat / lstat / fstat | `statx` (291) |
| waitpid | `waitid` (95) |
| clock_gettime | `clock_gettime64` (403) |
| mmap | `mmap2` (222) |
| lseek | `_llseek` (62) |
| fcntl | `fcntl64` (25) |
| futex | `futex_time64` (422) |

**musl riscv32 完全不走 `fstat`/`newfstatat`/`wait4`/`gettimeofday`**，所以 crate 的 riscv32 表里没有这些变体不是 bug，是 32 位 ABI 的真实形态。这也让 D 批的疑问一次性解决。

### 结构体 ABI（板子上实测 musl 布局）

编译探针到板子的 Linux 上运行，拿到用户态真实布局：

```
stat=128  atim=72  size=48  ino=8  mode=16  nlink=20
timespec=16  nsec=8
rusage=152  utime=0  stime=16
statfs=88  blocks=8  bfree=16  namelen=56
siginfo=128
```

- `linux_raw_sys` 的 riscv32 `timespec` 是 time32（8 字节），**不能直接用**。所有 time64 syscall 的处理函数改用 `__kernel_timespec`（16 字节，与 64 位一致），64 位架构上零成本。
- `statfs64` 是 64 位块计数结构，单独实现 `sys_statfs64`/`sys_fstatfs64`。
- `waitid` 是新实现的：复用 wait4 的等待逻辑，按 musl 的 siginfo 布局填写 `si_signo/si_code/si_pid/si_status`。

### 32 位参数拆分

`_llseek`、`truncate64`、`ftruncate64`、`mmap2`、`fadvise64_64`、`pread64/pwrite64/preadv/pwritev`、`fallocate` 在 riscv32 上都把 64 位值拆成两个寄存器。新增 `join_i64(lo, hi)` 辅助函数，各 dispatch arm 按架构分支。

## 二、新增 riscv32 平台包

`patches/axplat-riscv32-qemu-virt`，从 riscv64-qemu-virt 移植：

- **Sv32 启动页表**：1024 个 4 MiB 大页
- **两段式地址映射**：RAM 在物理 0x8000_0000（恒等映射），低端 MMIO 放到 `0xC000_0000` 以上的 1 GiB 窗口；PCI 32 位 MMIO（0x4000_0000–0x8000_0000）恒等映射
- **内核地址空间** `[0x4000_0000, 0xFFFF_F000)`，用户空间相应缩到 1 GiB
- 定时器用 `time::read64()`（rv32 上由 read_composite_csr 拼高低 32 位）
- 串口/PLIC/RTC 一律通过 `phys_to_virt` 取地址，避免早期/后期映射不一致

## 三、启动过程中踩到的坑

按出现顺序：

1. **lwext4 的 C 代码用 ilp32d 编译**（工具链默认），与 Rust `riscv32imac` 的软浮点 ABI 冲突。
   → 补丁 `lwext4_rust/c/lwext4/toolchain/musl-generic.cmake` 增加 riscv32 分支：`-march=rv32imac -mabi=ilp32`。
2. **`AddrRange` 溢出**：内核地址空间取 2 GiB，`start+size` 恰好溢出 u32。
   → 改为 `kernel-aspace-size = 0x7fff_f000`，后来又整体下移到 0x4000_0000 起。
3. **MMIO 映射与访问地址不一致**：控制台用 `PADDR + PHYS_VIRT_OFFSET`，但 32 位下 MMIO 走了移位窗口。
   → 平台层统一用 `phys_to_virt`；启动页表同时建立移位窗口，保证切换前后地址一致。
4. **`sscratch` 未清零**：trap 入口把非零 `sscratch` 当作"来自用户态"，固件残留值导致递归缺页。
   → `axcpu::init::init_trap` 里 `csrw sscratch, zero`。
5. **FP 上下文切换在 `sstatus.FS = Off` 下执行**：rv32 OpenSBI 没有替 S 模式打开 FPU。
   → 初始化时 `set_fs(Initial)`。
6. **RV32 没有 `fmv.d.x`**：清零 FP 寄存器的宏是 RV64 指令。
   → 按架构定义 `CLEAR_ONE_FP`：rv64 用 `fmv.d.x`，rv32 用 `fmv.w.x`。
7. **用户栈 16 字节对齐**：`kernel-elf-parser` 的栈布局按 8 字节指针硬编码，32 位下算错。
   → 按实际字节数计算 padding（注意 argv/envp 的 NULL 终止符是 8 字节）。
8. **PCI ECAM 未映射**：axdriver 已经用 `phys_to_virt`，但 ECAM 不在 mmio-ranges 里。
   → 加回 ECAM（128 总线，128 MiB），避免 4 GiB 边界溢出。

## 四、当前结果

QEMU riscv32 + 自建 OpenSBI 1.5 + ext4 rootfs：

```
arch = riscv32
platform = riscv32-qemu-virt
target = riscv32imac-unknown-none-elf

Initialize virtual memory management...
Initialize platform devices...
Initialize scheduling...
Initialize device drivers...
  found a block device of size 65536KB
  filesystem type: "ext4"
Initialize pseudofs...
Enter user space: ip=0x100e6, sp=0x3ffffeb0
hello from riscv32 user space
```

**内核侧全部打通**：Sv32、内存管理、virtio-blk、ext4、pseudofs、ELF 加载、用户态 syscall（write/exit）。

## 五、用户态的两个问题

### 1. musl.cc 工具链的静态程序没有 PT_TLS

用该工具链编译的 busybox 和最小 malloc 测试都会在 `malloc` 时失败：

```
brk(0) -> 0x20000000
brk(0x20002000)
mmap(0x20000000, 0x1000, PROT_NONE, MAP_FIXED|ANON)   # TLS 保护区
mmap(0, 0, PROT_READ|PROT_WRITE, ANON)                # EINVAL
malloc failed
```

`readelf -l` 确认这些二进制**没有 PT_TLS 段**，musl 的 TLS 尺寸被算成 0，初始化走不下去（Linux 上同样会失败）。这是工具链构建的问题，不是内核问题——不依赖 malloc/TLS 的最小 hello 程序运行正常。

### 2. 板子的用户态需要 Zba/Zbb/Zbs

改用 ESP32-S31 板子上自带的 BusyBox 1.38 + musl（rv32imac 软浮点、动态 PIE）后，动态链接器能正常加载，但第一条 `sh2add`（Zba 扩展）在 QEMU 6.2 上触发 SIGILL——Ubuntu 22.04 的 QEMU 6.2 默认 CPU 没有位操作扩展。

→ 正在用本地 QEMU 11.1.4 源码构建 `qemu-system-riscv32`，QEMU 11 的默认 rv32 CPU 支持 Zba/Zbb/Zbs。

## 六、产物与复现

新增脚本（`stage2-riscv32/tools/`）：

| 脚本 | 作用 |
|---|---|
| `build32_make.sh` | `make ARCH=riscv32 MEM=128M LOG=info build` |
| `run32.sh` | 启动 QEMU（OpenSBI + virtio-blk rootfs） |
| `build_opensbi32.sh` | 用 riscv32 musl 工具链构建 OpenSBI 1.5 fw_dynamic |
| `build_rootfs32_board.sh` | 用板子自带 busybox + musl 组装 ext4 rootfs |
| `build_qemu32.sh` | 构建 QEMU 11 的 riscv32 版本 |
| `probe_abi.sh` / `analyze_sysno.py` | ABI 探针与 Sysno 对比 |

新增/更新的补丁 crate：

- `axplat-riscv32-qemu-virt`（新平台包）
- `lwext4_rust`（riscv32 的 C 编译选项）
- `kernel-elf-parser`（32 位用户栈对齐）
- `axcpu`（sscratch、FS、rv32 FP 清零）
- `axhal`（defplat 接入 riscv32 平台）

## 七、下一步

1. QEMU 11 构建完成后，用板子的 busybox 跑进 shell。
2. 写 ESP32-S31 平台包（CLIC、UART、mtimer、PSRAM 两段内存、XIP）。
3. 复用 annoyedmilk 的启动链，把内核塞进 4 MB 分区。
4. 体积优化：LTO、opt-level=z、panic=abort、关掉无关 feature。
