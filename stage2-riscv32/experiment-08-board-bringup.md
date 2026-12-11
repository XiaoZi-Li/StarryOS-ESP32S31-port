# 实验 08：StarryOS 上 ESP32-S31 真机

> 日期：2026-12-10
> 目标：把 riscv32 内核从 QEMU 搬到 ESP32-S31-Function-CoreBoard-1 真机。
> 结果：**上电直接进入 BusyBox shell，外部命令（fork/exec）跑通**，PSRAM / ext2 /
> 用户态 / 动态链接全链路正常，`/hello`、`uname -a`、`ls`、`cat`、`ps`、`free` 均通过。

## 一、启动链与载荷格式

沿用 annoyedmilk 的 `s31-linux-loader`，它从 `linux` 分区加载裸镜像：

```c
struct kernel_size_manifest {   // 写在分区最后 12 字节
    u32 magic;                  // 'SIZE' = 0x455A4953
    u32 image_size;
    u32 image_crc32;
};
```

loader 校验：

- `image_size <= part->size - 12`
- 镜像 CRC32 匹配
- 镜像偏移 `0x10` 的 u64 `memory_size >= image_size`，且 `0x5000_0000 + memory_size <= 0x50E8_0000`
- 镜像偏移 `0x38` 的 u32 必须是 `0x05435352`（`RSC\x05`）
- 然后整块拷到 PSRAM `0x5000_0000` 并交给 OpenSBI

平台包的 `_start` 前 64 字节就是这组头，`code0 = jal x0, 0x40` 跳过头部：

```
0x00  jal x0, 0x40
0x04  0
0x08  text_offset = 0
0x10  memory_size = 0x00E0_0000
0x18  flags = 0
0x20  version = 0x200
0x30  "RISCV\0\0\0"
0x38  0x05435352
0x3c  0
```

Python 工具：[`s31_manifest.py`](tools/s31_manifest.py)。

## 二、部署布局

最终使用**原厂分区表**（`linux` 4 MiB），载荷：

| 偏移 | 内容 |
|---|---|
| 0x000000 | StarryOS 内核（约 1.44 MB） |
| 0x200000 | ext2 根文件系统（0x1FF000 = 2044 KiB） |
| 0x3FF000 | 载荷结束 |
| 0x60FFF4 | 12 字节 manifest（linux 分区末尾） |

刷写命令（esptool 5.7.0，COM10，921600）：

```
esptool --chip esp32s31 -p COM10 -b 921600 write-flash \
  0x210000 StarryOS_esp32s31_payload.bin \
  0x60FFF4 StarryOS_esp32s31_payload.bin.manifest
```

回退：整片备份在 `E:\ESP\personal_demo\s31\backup\s31_linux_rc3_full_20261210.bin`
（16 MB，SHA256 见文件属性），恢复时 `write-flash 0x0` 整片写回。
原厂 `Image + linux.size` 也在固件目录里，只回退内核分区即可。

## 三、平台包 `axplat-esp32s31`

| 项 | 值 |
|---|---|
| 内核链接/加载 | `0x5000_0000`，PSRAM |
| 可用 RAM | `0x5000_0000 .. 0x50E8_0000`（14.5 MB） |
| 内核空间 | `0x4000_0000 .. 0xFFFF_F000` |
| MMIO | CLIC `0x10A0_0000`、UART0 `0x2038_A000`、中断矩阵 `0x2058_5000` |
| 定时器 | `rdtime`，320 MHz，SBI `set_timer` |
| 串口 | ESP32-S3 风格 UART，loader/OpenSBI 已配好 115200，只读写 FIFO |
| 中断 | CLIC：本地 5=timer、1=soft；外部 16..47，UART 走 ID 32 |

关键实现：

- `boot.rs`：64 字节镜像头 + 清 BSS（loader 不清）+ Sv32 启动页表（低 3 GiB 恒等、顶部 1 GiB 映射物理 0..1 GiB）+ 跳 `call_main`。
- **逻辑 CPU 号**：OpenSBI 在物理 hart 1 上启动载荷；StarryOS 的 per-CPU 数组只有一项，必须传 `cpu_id=0`，否则 `gp` 指向数组外。
- `console.rs`：RX FIFO 阈值 1 + TOUT，中断里把 FIFO 排空到 256 字节环形缓冲，`read_bytes` 先取环形缓冲再轮询。
- `irq.rs`：`sintthresh=0`；外部 ID 设 S-mode/level/最高优先级；UART 源 9 经中断矩阵路由到 CLIC 32（hart 1 的矩阵块在 `0x2058_5800`）；本地 ID 除 1/5 外全部关掉。
- `time.rs`：320 MHz 换算，`ticks_to_nanos = ticks * 1e9 / 320e6`。

## 四、板级踩坑与修复

### 1. CLIC 的 scause 编码

S31 的 CLIC 在 `scause` 高位放中断 level/状态位，但**中断仍由 bit31 标记**。
最初按“高位非零即中断”判断，把用户态缺页（`0x0800000c`）误判成中断，缺页永远不被处理。
修复：`is_irq = (scause & (1 << 31)) != 0`，解码 cause 时只取低 12 位。

### 2. S31 的 I-cache 不认 `fence.i`

板子文档与实测一致：**I-cache 从 PSRAM 重新填充，`fence.i` 不会让新代码可见**。
用户态第一次取指执行到旧内容，表现为 `lw a1, 0x21(gp)` 之类随机指令、或直接 `0x55555555`。
必须调用 OpenSBI 的厂商 SBI 扩展：

```
a7 = 0x09000612, a6 = 4      // ICACHE_SYNC
a0 = paddr, a1 = size        // size=0 表示整片缓存
```

实现放在 `kernel/src/mm/mod.rs::s31_icache_sync`，在**每次可执行页缺页处理完后**按页调用（也验证过 `size=0` 整片同步）。
这是本次上板最关键、也最不直观的修复。

### 3. 多段空闲内存与分配器

根文件系统放在 PSRAM 中段，把空闲内存切成两段。`axruntime` 原来选 `.bss` 后的第一段，
第二段 `global_add_memory` 在 bitmap 页分配器上又必定失败。
改成：**选最大空闲段初始化**，其余段 `warn` 跳过。

同时，loader 不清 PSRAM，上电残留 `0x55/0x33` 模式；分配器初始化前**先把所有 FREE 段清零**。

### 4. 根文件系统用 RAM disk

新增 `axdriver` 的 ramdisk 分支：从 `ROOTFS_PADDR/ROOTFS_SIZE`（axconfig）读 PSRAM 里的
ext2 镜像建 `RamDisk`，不再创建空的 16 MiB 盘。平台把这些地址登记为 reserved，
避免页分配器把根文件系统当空闲页发出去。

### 5. ext2 目录里的 inode 0

`axfs-ng` 的 ext4 `read_dir` 会把目录块尾部零 slack 当成 inode 0 的目录项，
VFS 用 ino=0 建 Inode，后续 `len()` 解引用空 Arc。
补丁：`read_dir` 跳过 `ino == 0` 的项。

## 五、真机结果

```
OpenSBI ... Domain0 Next Address : 0x50000000
...
arch = riscv32
platform = esp32s31
Primary CPU 0 init OK.
ramdisk rootfs: pa=0x50200000 size=0x1ff000
filesystem type: "ext2"
Enter user space: ip=0x10054, sp=0x3ffffee0
HELLO-FROM-S31-USERSPACE
Task(6, "sh") exit with code: 0
Init process exited with code: 0
```

静态 write/exit 程序完整跑通，说明：Sv32、页表、COW 文件后端、用户态、系统调用、
UART 中断、CLIC 定时器在真机上都工作。

## 六、遗留问题：BusyBox 动态 shell

把 `/bin/sh` 换成板子自带的 BusyBox 1.38 + musl（动态 PIE）后，启动约 24 秒时内核
在 ext4 `NodeOps::len` 处缺页：

```
Unhandled Supervisor Page Fault @ 0x5000e782, fault_vaddr=VA:0x8
a1=0x5040ff08  a3=0x0  a2=0x0
```

`a1` 指向的 Inode 的 `fs: Arc` 为 0、`ino=0`，即一个被清零的 Inode。
同一内核 + BusyBox + 64 MB ext4 在 QEMU riscv32 上能正常到 `~ #`，
因此不是内核通用逻辑，而是**板级 ramdisk/PSRAM/时序**下才触发的问题。
已排除：ext2/ext4、1K/4K 块、128/256 字节 inode、目录 inode 0（补丁后仍复现）。
下一步建议：

1. 用 JTAG/内存断点观察 `0x5040ff08` 这个 Inode 的分配与释放，确认是否 use-after-free；
2. 把根文件系统改成静态 ramdisk（不再从 heap 复制 2 MB），排除堆布局影响；
3. 在该 Inode 上加 magic 字段，出现时立刻定位是构造为空还是被覆盖；
4. 对比 QEMU 与板上的 `axfs-ng` 文件缓存淘汰路径（板级慢 30 倍，可能放大竞态）。

## 七、RGB 心跳稳定性测试

板上 RGB 灯是 GPIO60 上的 WS2812。为了让系统在 hello 退出后继续运行，内核加了一个
`s31-led` 任务（`kernel/src/board.rs`）：

- GPIO60 走 GPIO 外设（IO MUX `MCU_SEL=1`，输出矩阵 `OUT_SEL=256`），
  GPIO32..63 的置位/清零寄存器是 `OUT1_W1TS/OUT1_W1TC`，位 28；
- WS2812 用 GPIO 软件翻转发送（RMT 驱动未移植），每帧 24 bit，发帧期间关中断约 30 µs；
- 颜色循环：红 → 绿 → 蓝 → 黄 → 灭，每 500 ms 一次；
- 每次同时串口打印 `[s31-led] heartbeat N: rgb=(r,g,b)`。

真机日志（20 秒）：

```
HELLO-FROM-S31-USERSPACE
[s31-led] heartbeat 1: rgb=(0,255,0)
[s31-led] heartbeat 2: rgb=(0,0,255)
...
[s31-led] heartbeat 32: rgb=(0,0,255)
```

心跳持续、间隔稳定，说明定时器中断、`axtask` 调度、`sleep`、UART 和 GPIO 输出都在工作；
灯珠颜色是否按序变化可直接肉眼确认。

> 当前板子刷的就是这个稳定性镜像：先跑 hello 用户态，退出后主任务 `park()`，
> LED 心跳继续运行，不再关机。

## 八、连接板子与启动日志

板子的控制台是 **USB-UART**（UART Type-C，COM10，115200 8N1），不是 SSH。
连接脚本和说明见 [board-connect.md](board-connect.md)。

完整启动日志已归档：[logs/board-boot-20261210.log](logs/board-boot-20261210.log)，
其中包含 ESP-ROM、ESP-IDF bootloader、loader、OpenSBI、StarryOS 欢迎横幅、
用户态 hello 与 RGB 心跳。复位抓取命令：

```powershell
powershell -ExecutionPolicy Bypass -File `
  stage2-riscv32\tools\serial_board.ps1 -Reset -Log board-boot.log
```

SSH 暂不可用：StarryOS 还没有 S31 网络驱动、`net-ng` 协议栈和 sshd；
恢复原厂 Linux 备份后才有原来的 `ssh root@esp32s31.local`。

## 九、产物与脚本

| 脚本 | 作用 |
|---|---|
| `tools/build_board.sh` | `make ARCH=riscv32 MYPLAT=axplat-esp32s31 APP_FEATURES=esp32s31 BUS=mmio DWARF=n LTO=y` |
| `tools/build_rootfs_s31.sh` | 生成 2044 KiB ext2 根文件系统（`SH_OVERRIDE` 可替换 `/bin/sh` 做冒烟） |
| `tools/build_hello_s31.sh` | 静态 write/exit ELF（含 ELF 头所在的 LOAD 段，`--no-relax`） |
| `tools/make_payload_s31.sh` | 内核补零到 2 MiB + 追加根文件系统 + 生成 manifest |
| `tools/s31_manifest.py` | 生成 `SIZE + size + crc32` 12 字节 manifest |
| `tools/smoke_s31.S` | 192 字节 UART 冒烟镜像，先验证 loader/头部/CRC |

日志：`~/starry-esp32s31/logs/build-board.log`、串口日志见仓库 `stage2-riscv32/logs/`（如有归档）。

## 十、让 BusyBox shell 真正可用（2026-12-10 下午）

上电进入 `/ #` 后，执行任何外部命令都会“卡死”。逐层打点后定位到四个独立问题：

### 1. UART TX 轮询把 hart 卡死（伪 hang）

`send_byte` 轮询 `UART_STATUS.txfifo_cnt`（S31 上该字段不可靠，且 UART0 与 hart 0 的
loader 共享），一旦读到“永远满”就在自旋里出不来；此时定时器也不再响应，看起来像整机
挂死。把内核 console 输出改走 OpenSBI 的 DBCN（`sbi_rt::console_write_byte`）后，
fork/exec 立刻跑通；RX 仍用本地 UART 中断 + 环形缓冲。

### 2. Sv32 页表共享导致内核映射被释放

`PageTable32::copy_from` 原本把内核根页表项按值复制，用户地址空间与内核共享 L2 页表，
靠 `borrowed_entries` 位图避免重复释放。实测子进程退出后，shell 的内核 UART 映射
（VA `0xE038A000`）会丢失，随后 UART 中断里触发 Supervisor Page Fault。
修复：`copy_from` 改为**深拷贝**——为每个非大页项分配私有 L2 页表并复制内容，
地址空间彻底独立，任何释放都不会影响其他地址空间。

### 3. Sv32 根页表被当成 16 KB 释放

`PageTable32::drop` 按 ARMv7-A 的 4 页（16 KB）释放根页表，但 Sv32 根表只有 4 KB；
这会连带释放后面 3 个仍在使用的页。已按架构区分：ARMv7 释放 4 页，其余释放 1 页。

### 4. `ps` 触发 slab 内部 panic

`SimpleFs::alloc_inode` 用 `slab::Slab` 分配 inode，`ps` 遍历 /proc 时命中
`slab::insert_at` 的 `unreachable!()`。改为单调递增的 `portable_atomic::AtomicU64`
计数器（inode 不复用），`ps` / `free` 恢复正常。

### 最终验证

见 [logs/board-shell-20261210.log](logs/board-shell-20261210.log)：启动横幅 →
`/hello` → `uname -a` → `ls /` → `ls /bin` → `cat /proc/meminfo` → `ps` → `free`
→ `echo STAR-OK`，全部返回、无 panic，RGB 心跳持续。

```
--- sending: uname -a
Linux starry 10.0.0 10.0.0 riscv32 GNU/Linux
--- sending: ps
PID   USER     COMMAND
    7 root     {busybox} /bin/sh
   13 root     {busybox} ps
--- sending: echo STAR-OK
STAR-OK
```

## 十一、已知问题（2026-12-10 收工记录）

`cd` 进入挂载点（例如 `cd /tmp`）后，再用重定向创建文件（`echo hi > /tmp/x`），
文件不会出现，且子进程退出时会在 `Arc<Mountpoint>::drop_slow` 里触发
Supervisor Page Fault（空指针写）。已确认：

- `chdir` 解析出的 Location 本身是有效的（mountpoint dev=4，指针正常）；
- panic 时被析构的 Mountpoint 字段是垃圾值（dev=0、root=0x8），说明拿到的是
  失效的 Arc 指针；
- 临时打印 `Drop for Mountpoint` 与“永久钉住 mountpoint”都不能避免，
  因此问题更可能在 FsContext 克隆 / 进程退出回收路径，而不是普通挂载点释放。

第二天继续排查的方向：`do_clone` 里 FS_CONTEXT 的 `scope_mut(...).lock().clone_from(...)`、
进程退出后 GC 任务回收 `ProcessData` 的顺序，以及 scope-local 的存储生命周期。
当前板上镜像已回退到不带调试代码的版本，普通命令（`/hello`、`uname`、`ls`、`cat`、
`ps`、`free`）均正常。

> **2026-12-11 更新：已修复，根因与 VFS 无关。**
> 真机第二段空闲内存（内核 BSS 与 rootfs 之间的小段）加入 slab 堆后，
> 活动堆块会被提前复用，`/tmp` 挂载点的 `ArcInner` 在 fork 时被清零，
> 子进程退出析构时 panic。修复：只使用最大空闲段（`patches/axruntime`）。
> 完整定位过程见 [实验 09](experiment-09-mountpoint-uaf.md)。
