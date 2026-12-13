# 实验 10：双核交接、睡眠唤醒与千兆以太网

> 日期：2026-12-11 ~ 2026-12-12
> 目标：让 OpenSBI 认两颗 hart，把 hart 0 从厂商射频固件里解放出来，并让它
> 真正跑进内核。
> **最终结果见第十节**。最小 loader + 2-hart OpenSBI 下，两核均可运行睡眠任务。
> 千兆全双工链路通过整帧回环和直连电脑收发验证。前几节保留早期实验记录。

## 一、改动总览

| 位置 | 内容 |
|---|---|
| `StarryOS-ESP32S31/loader-smp/` | 新工程：无射频、无 ESP-Hosted 的最小 loader（IDF 6.1，`esp32s31` target） |
| `patches/board-bringup/opensbi-smp.patch` | OpenSBI 平台补丁：`hart_count = 2`、`hart_index2id = {1, 0}`、SRAM 握手、APM 只在 cold boot 初始化、交接前整 D-cache 回写 |
| `StarryOS-ESP32S31/docs/known-issues.md` | 第 4 条改为 SMP 进度与剩余工作 |

分区与刷写不变：

```
opensbi 分区 0x10000  <- fw_jump.bin（2-hart 版，134 KB）
factory 分区 0x50000  <- s31-smp-loader.bin
linux   分区 0x210000 <- StarryOS payload（未改）
```

厂商 `factory` 应用已备份到
`E:\ESP\personal_demo\s31\backup\vendor_factory_app_0x50000.bin`，整片备份
`s31_full_flash_20261209.bin` / `s31_linux_rc3_full_20261210.bin` 可整片恢复。

## 二、引导链

```
ROM -> 2nd stage -> s31-smp-loader (hart 0, 无射频)
     1. open APM、关看门狗、开 TRNG
     2. 从 flash 拷贝 opensbi(0x30000 字节) 与 kernel 到 PSRAM，校验 CRC
     3. 清 D-cache，启动 hart 1（linux_hart_entry：设 PMA 后跳 0x50F00000）
     4. 轮询 SRAM 0x2F04FF00 的握手字（OpenSBI 在 final_init 发布）
     5. hart 0 跳 _start_warm（a0=0, a1=0）
OpenSBI (hart 1 cold boot) -> 握手发布 -> StarryOS（S-mode，hart 1）
hart 0 -> _start_warm -> sbi_init -> 停在 sbi_hsm_hart_wait（等启动请求）
```

握手结构（`0x2F04FF00`，loader 预留的 SRAM 池顶部）：

```c
struct esp32s31_smp_handoff {
    volatile u32 magic;       /* "SMP1" */
    volatile u32 warm_entry;  /* scratch->warmboot_addr */
    volatile u32 boot_hartid;
    volatile u32 reserved;
};
```

选在 `final_init` 发布的原因：此时 `coldboot_done`、HSM 与 domain 都已就绪，
hart 0 进 warm boot 不会与 cold boot 抢初始化。

## 三、踩坑（按出现顺序）

### 1. 2 hart 撑爆 0x30000 固件窗口

OpenSBI 的 `fw_size = 代码/BSS + hart_count*stack + heap`。1 hart 时是
`0x22000 + 0x2000 + 0x9000`；2 hart 用默认 `SBI_PLATFORM_DEFAULT_HEAP_SIZE(2)`
正好等于 `0x30000`，而平台检查要求 ≤ `0x2FFFC`（最后一个字要让给 HP_APM
region 2 的 DMA 语义）。把 heap 固定回 `0x8000` 即可，剩 ~8 KB 给后续
IPI/HSM 代码。

### 2. 锁定 PMP 对 M 模式生效（hart 0 取指 PSRAM 失败）

现象：hart 0 跳到 `0x50F002DA` 立即 `mcause = 1`（Instruction access fault），
MEPC/MTVAL 都是跳转目标；关 I-cache 后变成 `mcause = 0x19`（cache error，
IDF panic 会按 cache 错误上报）。

打印 hart 0 的 PMP 全表后根因明确：

```
pmp10 cfg=0x9b addr=0x51fffffc   # L | NAPOT | R|W，无 X，覆盖 [0x50000000,0x52000000)
```

IDF 默认的 `CONFIG_ESP_SYSTEM_MEMPROT`（PMP 变体）会把 PSRAM 配成锁定的 RW，
在别的 RISC-V 核上 M 模式不受 PMP 限制，但 S31 的“锁定 PMP 对 M 模式也生效”
（厂商 `docs/internals.md` 在 Hart 0 一节明确写了这一点）。于是 hart 0 能读写
PSRAM、不能取指。

修复：loader 的 `sdkconfig.defaults` 加

```
# CONFIG_ESP_SYSTEM_MEMPROT is not set
```

之后 `pmp10 cfg=0x9f`（多出 X 位），hart 0 顺利进入 `_start_warm`。

> 排查中试过但无效的路线，记录以免重复：改 PMA entry 2（会破坏 IDF 的 TOR
> 链，反而更糟）、`Cache_PSRAM_MMU_Set` 映射整片 PSRAM、`Cache_FLASH_MMU_Set`
> 映射 0x50F00000（返回 4：vaddr 超出 ICache MMU 范围）、`Cache_Mask_All`、
> 关 I-cache/D-cache。结论是这些都不是 0x50F00000 取指失败的原因。

### 3. warm boot 重跑 APM 初始化会把 boot hart 打死

`esp32s31_early_init()` 原本对 cold/warm 都调用 `esp32s31_apm_init()`。APM 是
全局寄存器，重写期间正在从固件区取指的 hart 1 会读到全 0（APM 拦下的访问
返回 0、不报总线错误），表现为 banner 打完就静默。

修复：`early_init` 里只在 `cold_boot` 调 `apm_init`/`pma_init`；warm hart 沿用
自己启动时的 APM/PMA。

### 4. D-cache 不跨核共享；`cache_sync` 的锁在新 loader 下会挂

hart 0 进了 `sbi_init` 却停在 `wait_for_coldboot`：`coldboot_done` 是 hart 1
写在 PSRAM 里的全局变量，但两核 D-cache 不共享，hart 0 永远读到 0。

修复：交接发布时对 **整个 D-cache** 做回写（`CACHE_SYNC_SIZE = 0` 表示全量，
按勘误跑两遍），之后 hart 0 读到 `coldboot_done = 1`、握手字也可见。

注意不能用平台现成的 `esp32s31_cache_sync()`：它的互斥锁放在 RF 共享内存
（`0x2F050000`），最小 loader 不启动射频，那块 SRAM 在这种状态下访问会挂住。
握手回写改为直接写 `CACHE_SYNC_MAP/ADDR/SIZE/CTRL` 寄存器、不取锁。

## 四、早期单核内核验证

```
I (379) app_init: Project name:     s31-smp-loader
I (505) s31-smp-loader: opensbi copied: flash=0x00010000 size=0x00030000 psram=0x50f00000
I (1165) s31-smp-loader: kernel copied: flash=0x00210000 file=0x003ff000 memory=0x00e00000 psram=0x50000000
I (1165) s31-smp-loader: handoff: OpenSBI=0x50f00000 kernel=0x50000000
Platform HART Count         : 2
Domain0 Boot HART           : 1
Domain0 HARTs               : 0x1*,0x0*
Boot HART ID                : 1
I (1195) s31-smp-loader: opensbi ready: hart 0 joins at 0x50f002da
...
StarryOS on ESP32-S31  (riscv32 / Sv32)
smp = 1
[  1.177682 0 axruntime:162] Primary CPU 0 started, arg = 0x0.
[  1.739691 0:8 starry_kernel::task::user:22] Enter user space: ip=0x406ab78, sp=0x3ffffee0
```

hart 0 的落点由临时打点确认：`coldboot_done = 1` → `hstate = 1`
（`SBI_HSM_STATE_START_PENDING`）→ 进入 `init_warm_startup` 的
`sbi_hsm_hart_wait`，即“已就绪、等启动请求”。打点已从最终代码移除。

## 五、早期方案（后续实验见第七、八、十节）

1. **平台 IPI 设备**。最初计划让 `ipi_send(hartindex)` 先做 cache 回写，
   再置目标 hart 的 CLIC IP 位。第七节的实测发现远端写入会挂起总线。
2. **HSM 等待的可见性**：`sbi_hsm_hart_wait` 的自旋读取要加 D-cache 失效
   （或把 HSM 状态放到非 cache 的 SRAM 窗口），否则 hart 0 看不到
   `START_PENDING`。TP 同理适用于 IPI/定时器共享数据。
3. **内核 SMP**：`axplat-esp32s31` 的 `max-cpu-num = 2`、`_start_secondary`
   入口、每核栈与 percpu、IPI 事件（resched/TLB shootdown）、双核调度。
4. 之后补 `sbi_tlb`/`sbi_ipi` 在 CLIC 上的事件路径，并把 `opensbi` 分区
   从 0x30000 窗口扩大的可行性一并评估（当前只剩 ~8 KB 余量）。

## 七、M3：双 hart 进内核（2026-12-12）

在第六节的基础上继续，OpenSBI 与内核两侧都改了：

- **OpenSBI**：加 `sbi_ipi_device`（CLIC）、`sbi_hsm_read_state` 平台钩子，
  `sbi_hsm_hart_wait` 改为轮询（不走 WFI），平台在交接时整 D-cache 回写。
- **内核**：`max-cpu-num = 2`、`smp` feature 打通（`Cargo.toml` 的 `smp`
  加上 `axplat-esp32s31?/smp`，`APP_FEATURES="esp32s31 smp"`）；平台包实现
  `_start_secondary`（`a0=hartid`、`a1=栈顶`，`cpu_id = 1 - hartid`）、
  `cpu_boot` 走 `sbi_rt::hart_start(hartid, entry, sp)`；`irq.rs` 的 CLIC、
  中断矩阵、`send_ipi` 全部改成每 hart 寻址（CLIC `+0x10000`，矩阵 `+0x800`），
  IPI 改到 CLIC 外部输入 16（input 1 不仲裁）。

真机结果：

```
smp = 2
[ 1.178] Primary CPU 0 started
esp32s31: hart 0 entered the warm boot path
[ 1.680] Secondary CPU 1 started.
[ 1.694] Secondary CPU 1 init OK.
[s31-led] heartbeat 0
[ 1.789] Enter user space
```

即 hart 0 作为 logical CPU 1 完成 percpu、MM、调度器二级初始化，内核继续
进入用户态。

### 跨 hart CLIC 不可用，改用 HP_SYS 的 CPU-to-CPU 中断源

`ipi_send` 里对另一颗 hart 的 CLIC 块（`0x1080_0000 + hart * 0x10000`）写
IP/IE 会让**发起方**卡死在 SBI ecall 里不返回（主核停在 `hart_start` 内部）。
去掉这次写之后系统能完整启动，确认跨 hart CLIC 访问在这个 revision 上不可用
（总线挂死，不是异常）。

替代方案（已实现）：SoC 自带 `ETS_CPU_INTR_FROM_CPU_0..3`（matrix source 65），
写 `HP_SYS` 的 `CPU_INT_FROM_CPU_0` 寄存器（`0x2058_6010`）即可在**另一颗 hart**
上触发中断，再由中断矩阵路由到 CLIC 输入 16：

- 每核 `init_percpu` 把自己的矩阵块里 source 65 → CLIC 16；
- `send_ipi` 直接写 `0x2058_6010 = 1`（不再跨核写 CLIC）；
- 处理 IPI 时先清 HP_SYS 源，再清 CLIC 16 的 IP 位；
- `axconfig` 的 mmio-ranges 增加 `[0x2058_6000, 0x1000]`。

至此内核有了可用的跨核中断通道。

### 仍未打通：用户态 init 停住（且只在无射频 loader 下复现）

`smp = 2`、secondary 初始化完成、进入用户态都正常，但 init 的第一条输出
（单核时是 `Welcome to Starry OS...` 和提示符）没有出现，心跳也停在这一次。
今天的隔离结论（每一步都上板验证）：

| 变量 | 结果 |
|---|---|
| 厂商 loader + 当前 OpenSBI + 单核 payload | **正常进 shell**（Welcome、`/ #`、心跳持续） |
| 最小 loader + 当前 OpenSBI + 单核 payload | 停在进入用户态后（心跳 0） |
| 最小 loader，hart 0 不进 OpenSBI（停在 wfi） | 仍停 |
| 最小 loader，延迟 1.5 s 再起 hart 1 | 仍停 |
| 内核平台包回退到改动前（单核、旧 irq.rs） | 仍停 |
| 非 SMP feature 构建 | 仍停 |

即：**问题既不在 OpenSBI，也不在 hart 0 进 OpenSBI，也不在内核 SMP 改动**，
而是最小 loader 少了厂商 loader 的某项初始化。线索：用户 init 的入口是
`ip=0x406ab78`，即用户态代码从 **flash XIP** 执行，所以首位嫌疑是 loader
阶段对 flash/cache 的初始化差异（厂商 loader 走 IDF 完整初始化 + 射频的
`shm_flash_share_cache()`；最小 loader 只做了镜像拷贝与 PSRAM 初始化）。

顺带修正的两处（已入库）：
- 当时通过调整 CLIC 地址恢复了 hart 1 的 tick。第十节给出了两颗 hart
  均适用的本地窗口寻址规则。
- 跨核 IPI：CLIC 直写不可用，改用 HP_SYS `CPU_INT_FROM_CPU_0`（source 65）。

下一步：在最小 loader 里二分补回初始化（PSRAM heap、board init、flash/缓存
相关），或以 flash XIP 访问为线索直接对比两边 IDF 的 sdkconfig 差异。
板子当前恢复为“可用配置”（厂商 loader + 2-hart OpenSBI + 单核 payload）。

## 八、M4：双核跑起来、用户态进 shell（2026-12-12 晚）

第七节留下的两个阻塞（secondary CPU 起不来、进入用户态后静默）都在这一节
解决，真机上 `smp = 2`、`Secondary CPU 1 init OK`、用户进程在 CPU 1 上跑
shell。两个根因都不在“SMP 逻辑”，而是两颗芯片级的前置条件。

### 8.1 根因一：hart 0 没有 PSRAM 的 PMA 条目（取指即挂）

现象：`hart_start(hart 0)` 返回 0（OpenSBI 已把状态置为 STARTED、写了
`next_addr = 0x5000306c`），但 hart 0 连 `_start_secondary` 的第一条指令都没
执行；OpenSBI 侧也看不到 warm 路径的任何打印。

定位手段：在 `_start_secondary` 开头往 `.bss` 里的标记字写进度值
（`0xa5a50001` = 进入入口、`0xa5a50002` = 过 `init_mmu`、`0xa5a500ff` =
掉进临时 trap 向量），由 boot hart 在 `cpu_boot()` 里读出来打印。结果一直是
`marker=0x0`，说明 hart 0 根本没开始取指。同时给 OpenSBI 的
`wait_for_coldboot()` / `init_warm_startup()` 加打印，一行都没有。

在 loader 里读 hart 0 的 PMA CSR（`0xbc0` 配置、`0xbd0..` 地址）看到：

```
pma before: cfg=e0000001/20000001 addr=01ffffff 0b802000 0bc00000 0bc20000
```

即 hart 0 的 PMA 表里**没有 PSRAM（0x50000000）这一项**：IDF 固件的 PMA 只
覆盖内部 SRAM / flash 窗口。hart 1 之所以能跑，是 `linux_hart_entry` 里显式
设了 `PMA_ENTRY_SET_NAPOT(2, PSRAM...)`；而 OpenSBI 的
`esp32s31_pma_init()` 只在 cold boot hart 上跑，warm boot 的 hart 0 拿不到。

修复（`loader-smp/main/main.c`）：hart 0 跳 `_start_warm` 前给自己补一条
PSRAM 的 RWX PMA 条目：

```c
PMA_ENTRY_SET_NAPOT(3, PSRAM_BASE, PSRAM_PMA_SIZE,
                    PMA_NAPOT | PMA_EN | PMA_R | PMA_W | PMA_X);
```

补上后串口立刻出现 OpenSBI 的 warm 路径打印，hart 0 顺利从 `_start_secondary`
启动，`Secondary CPU 1 started / init OK`。

### 8.2 根因二：SBI 缓存扩展用的互斥锁在射频共享内存里

用户态随后仍然静默。这次用最小侵入的打点确认了路径：`uctx.run()` 返回后
`A`（进入循环）→`B`（`set_timer_state`）→`P`（**PageFault 分支**），然后
卡死。也就是说用户程序第一条指令就触发了取指页错误，处理里挂住。

原因是本移植为了绕开“S31 的 I-cache 不由 fence.i 失效”，在**每次取指页错误**
后调用 OpenSBI 的厂商缓存扩展（`EID 0x09000612`，func 4 = ICACHE_SYNC；调用点
在 `kernel/src/task/user.rs` 的页错误分支，封装为
`kernel/src/mm/mod.rs::s31_icache_sync`）。而平台里这条扩展走的是
`esp32s31_cache_sync()`，它的自旋锁放在**射频共享内存**
（`ESP_SHM_ADDR + ESP_SHM_CTRL + ESP_SHM_CACHE_LOCK_OFF`，`0x2F05xxxx`）：
有射频的厂商 loader 下那块 SRAM 可访问，最小 loader 不启动射频时访问会挂住，
于是 M-mode 里的 `while (atomic_raw_xchg_ulong(...))` 永远出不来。

修复（`platform.c`）：锁搬进固件自己的内存，不再碰 ESP_SHM。

```c
static volatile unsigned long esp32s31_cache_lock;   /* 原来是 ESP_SHM 里的锁 */
...
while (atomic_raw_xchg_ulong(&esp32s31_cache_lock, 1)) ;
```

### 8.3 顺带修掉：HSM 等待用 WFI 等不到启动请求

`lib/sbi/sbi_hsm.c` 的 `sbi_hsm_hart_wait()` 在平台把跨 hart CLIC 写入去掉之后
没有中断能唤醒它，`wfi()` 会一直睡下去。平台注释本来写的是“warm boot 路径
轮询状态字、不走 WFI”，代码里却还是 `wfi()`（复现时被上游文件覆盖掉了）。
删除 `wfi()`，靠 `sbi_hsm_read_state()`（平台实现成走 PSRAM 非缓存别名）忙等。

### 8.4 真机结果

```
smp = 2
[  1.693561 axruntime::mp:56] Secondary CPU 1 started.
[  1.707022 axruntime::mp:69] Secondary CPU 1 init OK.
[  1.805383 0:10 starry_kernel::task::user:22] Enter user space: ip=0x406ab78
Welcome to Starry OS on ESP32-S31 (riscv32, single hart)!
/ # uname -a
Linux starry 10.0.0 10.0.0 riscv32 GNU/Linux
/ # [s31-led] heartbeat 1: rgb=(0,255,0)
[  8.774555 1:11 starry_kernel::task::user:22] Enter user space: ip=0x404e60c
```

注意用户进程已经跑在 **CPU 1**（日志前缀 `1:11`），说明双核调度在工作；心跳
任务仍在，串口 shell 可交互。

### 8.5 现在刷这套镜像

```
0x10000  opensbi-build/out/platform/esp32s31/firmware/fw_jump.bin
0x50000  StarryOS-ESP32S31/loader-smp/build/s31-smp-loader.bin
0x210000 StarryOS-ESP32S31/out/StarryOS_esp32s31_payload.bin (+ 0x60FFF4 manifest)
```

内核要带 `smp`：`APP_FEATURES="esp32s31 smp"`（`tools/build_kernel.sh` 支持
环境变量覆盖），否则 `axplat-esp32s31` 编译会停在缺 `cpu_boot`。

### 8.6 M4 时的遗留问题

- 用户态**每进一个新代码页**都要走一次取指页错误 + 整页 icache 同步，shell
  命令能跑但明显慢；后续应改成页错误时只同步一次并用 `satp` 的 ASID/页表
  标记避免重复。
- 双核目前是“CPU 1 跑空闲任务 + 可被调度”，IPI 只用于 resched；TLB
  shootdown 路径还没在真机上压过。
- 当时以太网 TX 仍挂起，后续定位见第十节。

## 九、M4 构建与刷写参数

OpenSBI（WSL，交叉工具链用 riscv32-linux-musl）：

```bash
make -C <opensbi-src> PLATFORM_DIR=<sdk>/opensbi/platform PLATFORM=esp32s31 \
  O=<out> CROSS_COMPILE=<musl-> PLATFORM_RISCV_ISA=rv32imac_zicsr2p0_zifencei2p0 \
  PLATFORM_RISCV_ABI=ilp32 ESP32S31_FB_UNCACHED=0 ESP32S31_USB_SERIAL_JTAG_CONSOLE=0
```

loader（Windows，IDF v6.1.1 + `IDF_TOOLS_PATH=C:\Espressif`）：

```powershell
idf.py -C StarryOS-ESP32S31\loader-smp set-target esp32s31 build
python -m esptool --chip esp32s31 -p COM10 -b 921600 write-flash `
  0x10000 fw_jump.bin 0x50000 StarryOS-ESP32S31\loader-smp\build\s31-smp-loader.bin
```

串口：`tools/serial_probe.ps1 -Port COM10 -Reset -Seconds 15`。

## 十、M5：双核定时唤醒与千兆收发（2026-12-12）

### 10.1 先在单核定位以太网

同一套 loader 和 OpenSBI 下，原双核镜像 15 秒内心跳只到 1，
`s31-eth` 的首次睡眠没有结束。临时改成 `max-cpu-num = 1`，保留
`APP_FEATURES="esp32s31 smp"`，用显式的 TX 完成状态和回环帧内容验证。

| 上板改动 | 观察 |
|---|---|
| 原驱动 | TX 超时，`TDES0=0xb1000000`。时钟扫描还会清掉已设置的 MAC 和 DMA 寄存器。 |
| 停用扫描，RE/TE 改到 bit 2/3 | TX 交还 OWN，RX 报 `0x01528322` 等带 CRC 错误的状态。原低两位只选择前导码。 |
| TX 链式位改到 bit 20，RX 回收仅归还 OWN | TDES3 和 RDES3 保持指向下一项，RX 仍有 CRC 错误。 |
| 从 YT8531 的 `0x11` 读取解析结果 | 实际协商为 1000 Mbps 全双工。旧代码据能力位配置了 100 Mbps。切到 125 MHz 参考时钟后回环通过，外部帧可读。 |
| 对齐 IDF 启动顺序，改用整帧比较 | 单核和双核均通过，TX、RX 都完成了多轮描述符复用。 |

IDF 6.1.1 的 `esp_eth_mac_esp.c` 在软复位完成后设置 MAC 和 DMA。
`esp_hal_emac/emac_hal.c` 的 `emac_hal_start` 先开 MAC TE，再开 DMA ST、
DMA SR，最后开 MAC RE。增强描述符定义在 `esp_hal_emac/include/hal/emac_hal.h`。
S31 的 `gmac_reg.h` 把此前当作 MMC 的 `+0x718` 和 `+0x784` 定义为 PTP
寄存器，且本板的 MMCSEL 为零。自检现在核对 TX 完成状态与全部 64 字节，
并去掉接收长度中的 4 字节 FCS。

### 10.2 让两颗 CPU 都处理本核定时队列

恢复 `max-cpu-num = 2`。`axtask/src/future/time.rs` 的 `TIMER_RUNTIME` 是
per-CPU 变量，tick 回调只唤醒当前 CPU 的到期任务。先前只在启动核看到持续
tick，无法覆盖被调度到 CPU 1 后再次睡眠的任务。

- 按厂商 `docs/internals.md` 和 IDF `soc/interrupt_reg.h`，两颗 hart
  的本地 CLIC 都在 M `0x10800000`、S `0x10A00000`。`+0x10000` 指向对端。
  OpenSBI 的平台 `timer_init` 只在冷启动执行，因此把逐核配置放入设备
  `warm_init`，在每颗 hart 上设置阈值并把外部输入 16 至 47 交给 S 模式。
- CPU 0（hart 1）独占 `mtimecmp`，每次收到 CLIC 5 时置位 HP_SYS slot 2
  （`0x20586018`）。CPU 1（hart 0）通过矩阵源 67 → CLIC 17 接收，
  清除电平源后执行同一个 tick 回调。CPU 1 跳过 SBI 定时器编程。
- 普通 IPI 仍走 CLIC 16，按目标物理 hart 使用不同的源 65 / 66。
  调度 tick 有独立通道。TLB shootdown 压测仍待完成。
- 320 MHz 下，旧的 `ticks * 1_000_000_000` 计算约 57.6 秒就会溢出。
  正反换算改成按 8 tick 与 25 ns 的整数比先求商余。

### 10.3 最终镜像验收

COM10 复位后采集约 96 秒。约第 12 秒执行 `sleep 1; echo ok`，第 40 秒
执行 `uname -a`，第 67 秒连续三次执行 `sleep 1 && echo ok`，四次均返回
`ok`。继续采样时心跳达到 305，收发统计包含一次内部回环。

```text
Platform HART Count         : 2
smp = 2
Secondary CPU 1 init OK.
Welcome to Starry OS on ESP32-S31 (riscv32)!
[s31-eth] LINK UP: 1000 Mbps full duplex
[s31-eth] GMAC=0x00001037 hw=0x1b056727 bus=0x02001080 op=0x00002006 mac=0x00000c0c
[s31-eth] loopback OK: 64 bytes, full frame matches
Linux starry 10.0.0 10.0.0 riscv32 GNU/Linux
[s31-eth] DHCP DISCOVER (301 bytes, tx done), tx=52 err=0 rx=114 rx_err=0
[s31-led] heartbeat 305: rgb=(255,0,0)
```

外部 RX 可见电脑发来的 ARP 与 IPv4。两次独立的 15 秒电脑网卡采样均增加
5 个广播包、1505 字节，接收错误增量为零，与板端每 3 秒 301 字节的发送量
吻合。直连环境未见 DHCP 回复。测试覆盖以太网帧收发，IP 租约与协议栈接入另计。

### 10.4 从归档重现双核引导链

两个仓库并排放置。下面在 WSL 的 `StarryOS-ESP32S31` 目录执行。
先按该仓库的 `REPRODUCE.md` 将基础补丁应用到 StarryOS `2e075ac`，
准备好根文件系统和交叉工具链。以下命令假定各源码树为干净的指定基线，
并使用 `~/starry-esp32s31` 布局。

```bash
base="$HOME/starry-esp32s31"
kernel="$base/StarryOS"
sdk="$base/refs/esp32-s31-linux"
patches="$(cd ../starryos-esp32s31-port/stage2-riscv32/patches && pwd)"
board="$patches/board-bringup"
STAGE3=1 bash tools/apply_port.sh "$kernel"
```

平台补丁以 `esp32-s31-linux` 的 `ffb044cd73e9` 为基线。核心补丁直接从
实际的 `opensbi-build/src` 对比上游 OpenSBI `cbf9f6734dd8` 生成，已经包含
本次构建使用的厂商改动。新建构建副本时只需应用一次这份完整核心补丁。

```bash
git -C "$sdk" apply "$board/opensbi-smp.patch"
mkdir -p "$base/opensbi-build"
mkdir "$base/opensbi-build/src"
git -C "$sdk/external/opensbi" archive cbf9f6734dd8 | tar -x -C "$base/opensbi-build/src"
git -C "$base/opensbi-build/src" apply "$board/opensbi-core-smp.patch"
bash tools/build_opensbi3.sh
# 网络版用板端 REPRODUCE.md 中的 make_network_rootfs.sh 生成 network.ext2。
ROOTFS="$PWD/out/network.ext2" bash tools/buildpayload.sh
```

按第九节把 `opensbi-build/out/platform/esp32s31/firmware/fw_jump.bin` 和
最小 loader 分别刷到 `0x10000`、`0x50000`。在 Windows 板端仓库中执行
`./tools/flash_starry.ps1 -Action flash -Port COM10` 刷 payload 与清单。
验收串口可以使用以下命令，`-Commands` 会把带分号的整行交给板端 shell。

```powershell
./tools/serial_probe.ps1 -Port COM10 -Reset -BootWaitMs 12500 -IntervalMs 27500 `
  -Commands @('sleep 1; echo ok', 'uname -a', 'for i in 1 2 3; do sleep 1 && echo ok; done')
```

M5 当时重放补丁与目录覆盖后，核对了 613 个 StarryOS 文件、367 个 OpenSBI
核心文件和 4 个平台文件，均与构建树对应文件逐字节相同。该板使用的
payload 长度为 `0x3ff000`，CRC32 为 `0xca868804`。

## 十一、M6：双核协议栈、板端服务与同板对照（2026-12-12）

最终板端保留最小 loader、双 hart OpenSBI 和双核 StarryOS。测试期间只在
模组分区表的 `linux` 分区切换镜像。最终 payload 为 4,190,208 字节，
CRC32 `0x92478fe0`，内核 `_ekernel=0x501a6000`，根盘起点 `0x50200000`。
板端仓库的 `STAGE3=1 bash tools/apply_port.sh` 从 `2e075ac` 依次应用
基础和增量补丁，干净回放后 501 个变更文件与实机构建树一致。

### 11.1 DMA、GMAC 和网络线程

- `dma.rs` 将片上 SRAM 池的永久分配、设备屏障和 PSRAM 三种缓存操作放在同一接口。
  GMAC 一次分配 16 个 RX、8 个 TX 描述符及各自 1,536 字节缓冲，共 37,632 字节。
  PSRAM 自检用独占的 64 字节对齐行，执行回写、失效、回写并失效和读回。
- YT8531 的 RX 与千兆 TX 延迟采用 Linux 的 13 档，清除额外 RX 延迟位，
  校验 `A001 & 0x100 == 0`、`A003 & 0x3c0f == 0x340d`。
  切换系统后外线收包恢复。链路为 1 Gbps 全双工，64 字节 MAC 回环完整匹配。
- GMAC 源 98 映射到当前核 CLIC 36。早期版本在双向连续测试的第五条流超时。
  改为 IRQ 只确认状态并唤醒唯一收包线程。该线程绑定注册 IRQ 的 CPU，
  10 ms 超时轮询。EthernetDevice 在数据入队后唤醒 socket 等待者。
  axnet-ng 直接安装网卡、回环及直连路由，监听表按端口分配，统一服务、
  socket 集合与监听表的加锁顺序。验收结束采样 `irq=186502 rx=207758
  tx=144143 rxerr=0 txerr=0`。

### 11.2 线程、进程与内存

普通 IPI 通过 CLIC 16 完成 64 轮往返，两个方向各 64 次。CPU0 继续将共享
时钟节拍转发给 CPU1。异步定时器共用按到期时间排序的队列，持锁移出到期项，
在锁外唤醒，解决任务跨核轮询和取消时查错队列的问题。

在 `fork`、HTTP 和压测混跑中曾观察到 BTreeMap 析构 panic 和空 Waker。
检查 RV32 release 的嵌套栈帧，用户任务入口、clone、进程初始化和文件表构造
共需约 69,840 字节，已超过原 64 KiB。用户任务内核栈改为 128 KiB。
随后在约第 120 轮同时请求 HTTP 时耗尽物理页。将 S31 的普通内核线程及
副核启动栈从 256 KiB 调至 64 KiB，复测时约第 100 轮发起 10 次请求，
均得到正确正文，后段采样还有 448 个空闲页。

| 板端 pthread 测试 | 串行计算 | 并行计算 | 加速 | 校验 |
|---|---:|---:|---:|---|
| 300 轮，期间访问 HTTP | 61,982 ms | 30,988 ms | 2.00× | `20c29d34` |
| 吞吐测试后再跑 30 轮 | 6,202 ms | 3,098 ms | 2.00× | `89bec11a` |

每轮在 CPU0 顺序执行两条各 300 万次迭代的整数计算链，再绑核到 CPU0、
CPU1 并行执行同样工作并逐项核对。计时包含计算和会合。线程创建、join、
每轮 8,192 次原子累加和 256 次互斥锁计数单独校验。

### 11.3 HTTP、SSH 与 iperf3

板端 `192.168.1.51/24`，直连主机 `192.168.1.50/24`。HTTP 外线返回
`200 OK` 和 `StarryOS ESP32-S31`，板内 wget 回环也通过。根盘构建时将
`/root/.ssh` 及公钥文件的属主改为 root。最终版响应 `SSH-2.0-dropbear_2026.94`。
主机校验板端主机密钥后通过公钥登录，远程执行 `echo SSH_OK && uname -a`
返回 `SSH_OK` 和 `Linux starry 10.0.0 10.0.0 riscv32 GNU/Linux`。

Linux 对照为同一块板上的 7.3.7，厂商 CoreBoard-1 单核设备树、24 个
BSP 补丁、stmmac、Motorcomm PHY 和 64/64 描述符，改用 gzip initramfs。
两边使用同一份板端 iperf3 3.22。主机 WSL 的 iperf3 3.17.1 运行
`iperf3 -4 -c 192.168.1.51 -P 1 -l 8192 -t 10 -J`，板端发送时加 `-R`。
每次取 `end.sum_received.bits_per_second / 1e6`，单位 Mbps。

| 方向 | 系统 | 第一次 | 第二次 | 第三次 | 中位数 |
|---|---|---:|---:|---:|---:|
| 板端收 | StarryOS | 61.42 | 57.06 | 58.03 | 58.03 |
| 板端收 | Linux | 88.58 | 89.21 | 86.17 | 88.58 |
| 板端发 | StarryOS | 44.93 | 45.02 | 45.03 | 45.02 |
| 板端发 | Linux | 33.05 | 33.53 | 33.21 | 33.21 |

StarryOS 接收中位数低 34.5%，发送中位数高 35.6%。StarryOS 接收时主机
三个发送端重传计数为 466、388、412，Linux 对照为 11、15、10。
StarryOS 端的 `TCP_INFO` 仍为占位实现，仅使用接收字节数和时间计算吞吐。
两套系统的栈、核数和环大小有差异，数据对应各自的实际板端配置。

### 11.4 追加复测：双核计算通过，不限速接收出现停顿

按 11.3 的 TCP 参数重跑，主机对每条 10 秒流设置了 35 秒进程超时。
三组都在板端接收方向中断，之后主机无法访问 HTTP。未完成的组不计算中位数。

| 重测 | 现象 | 末次可见串口记录 |
|---|---|---|
| 第一组 | 收 61.22、61.86 Mbps，第 3 条超时 | 故障后发送 uname 仅回显部分字符 |
| 复位后 | 首条接收流超时 | heartbeat 48，irq=670 rx=792 tx=175 rxerr=0 txerr=0 |
| 再复位，先跑 300 轮和并发 HTTP | 首条接收流约 5 秒后停止输出 | heartbeat 243，irq=18271 rx=21160 tx=3587 rxerr=0 txerr=0 |

第三组测速前 pthread 计算串行 62,019 ms、并行 31,014 ms，程序报告
1.99 倍，checksum=20c29d34。并发请求 10 次正文均正确。末次计数未显示
MAC 收发错误，无法据此确定停顿发生的层次。持续接收稳定性仍待排查。

复位恢复后，30 轮短测串行 6,213 ms、并行 3,117 ms，checksum=89bec11a。
HTTP、SSH、板内回环和 sleep 成功。单流 8 KiB、限速 10 Mbps、各 5 秒时
接收 10.3 Mbps、发送 9.92 Mbps。复测命令、串口标志及恢复入口见
[板端仓库的离线手册](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/blob/main/docs/stage3-retest.html)。

## 十二、2026-12-13：不限速接收停顿的根因与修复

### 定位手段

新增 `net-diag` 特性：两个心跳任务分别钉在 CPU 0 / CPU 1，每秒直接写 UART0
FIFO（`0x2038a000`，不经过 SBI、堆和锁），同时在 axhal / axplat / axnet /
axtask / axcpu 里维护计数。卡住时逐秒对照：

```
@@0 up=... n=248/264 ph=2 sp=11 it=... ipi=511/512 ie=... s1=011 si=1 fx=0 th=15 rt=11/24 ...
@@1 (缺失)
```

- CPU 1 心跳停写，CPU 0 仍活；网络工作线程停在 `ph=2`；
- `ie==irq`，不是中断风暴；`si=1`（SIE 已开）、`s1=011`（CLIC IE16/IE17 已设）、
  `th=15`、`rt=11`（tick 路由正常）；CPU 0 的 `pl` 继续增长；
- 结论：副核 CLIC 停止投递时钟、IPI 与电平中断，`wfi` 永远不返回。

另一个独立缺陷：`axruntime` 从未注册 IPI 处理函数（`axfeat/ipi` 未开），
启动自检的 IPI 测试临时注册后又注销，跨核调度 IPI 全失效（`ipi=0/N`）；
`axipi::init()` 只在副核调用，主核第一次发 IPI 即 panic
（`Use uninitialized value: IpiEventQueue`）。

### 修复

| 位置 | 改动 |
|---|---|
| `kernel/Cargo.toml` | `esp32s31` 特性加入 `axfeat/ipi` |
| `patches/axruntime/src/lib.rs` | 主核注册 IPI 处理前先 `axipi::init()` |
| `patches/axtask/src/api.rs` | `run_idle`：CPU 0 仍 `wfi`，CPU 1 改 `spin_loop()`，副核 CLIC 失效时已就绪任务仍能运行 |
| `kernel/src/mm/mod.rs`、`kernel/src/task/user.rs` | 可执行页逐页跨核 I-cache 同步；cache 扩展调用串行化（不改变停顿结论，仅修一致性隐患） |

### 真机验证（`out/fix-20261213-092738.bin`，CRC32 `0x6a8ca8a7`）

- 不限速单流 TCP（板端 server，`-P 1 -l 8192 -t 10`）：接收 3/3 通过
  67.28 / 66.05 / 67.32 Mbps；发送 3/3 通过 46.05 / 45.81 / 45.99 Mbps；
- 同轮 HTTP 10/10 = 200，SSH 公钥登录 `echo`/`uname`/`ps` 正常；
- `smp_stress 300` PASS，串行 62.100 s、并行 31.109 s、1.99 倍、`20c29d34`；
- 300 秒串口采集心跳连续，`rxerr=0 txerr=0`；
- 诊断版另有 20/20 次不限速接收（61–68 Mbps）、1.15M 帧 0 错误、273 s 浸泡。

### 仍存在的限制

- 串口命令以 0.9 s 间隔连续灌入时，控制台会在第 17 条附近停显、心跳停止，
  0.9 s→2.5 s 间隔后同一套命令 30/30 完成。输入速率与控制台唤醒路径待查。
- 高负载后偶发用户进程 SIGILL/SIGSEGV（dropbear 子进程、`ps`），
  与本轮停顿无直接关系，仍需定位用户态页面复用。

- 2026-12-13 09:53 用发布补丁在干净目录重建同一内核并刷机，首条不限速接收
  80.25 Mbps，第二条超时，随后 HTTP/SSH 不可达。说明上述修复显著降低触发
  概率（诊断版 20/20、生产镜像 3/3 曾全过），但副核 CLIC 停投这一根因
  尚未完全消除，演示前应复位并谨慎对待不限速测速。
