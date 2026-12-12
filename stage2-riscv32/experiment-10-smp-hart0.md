# 实验 10：SMP 前半程——2 hart 的 OpenSBI 与 hart 0 交接

> 日期：2026-12-11
> 目标：让 OpenSBI 认两颗 hart，并把 hart 0 从厂商射频固件里解放出来。
> 结果：**2-hart OpenSBI 上板；最小 loader 把 hart 0 送进 OpenSBI 的 warm
> boot，停在 HSM 等待态**。内核仍以 `smp = 1` 跑在 hart 1；真正双核还差
> IPI/HSM 与内核侧 SMP。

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

## 四、当前真机状态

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

## 五、剩余工作（下半程）

1. **平台 IPI 设备**：CLIC 每 hart 一块、核间偏移 `+0x10000`
   （M-CLIC `0x10800000 / 0x10900000`，S-CLIC `0x10A00000 / 0x10B00000`）。
   实现 `struct sbi_ipi_device` 的 `ipi_send(hartindex)` / `ipi_clear()`：
   先做 cache 回写（让目标 hart 看到 `next_addr/next_mode/state`），再置目标
   hart 的 CLIC IP 位。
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
- CLIC 每 hart 地址映射：hart 1 占低位块（M `0x10800000`、S `0x10A00000`），
  hart 0 在 `+0x10000`。之前写反，导致 S-mode 定时器中断被注入到另一颗 hart。
- 跨核 IPI：CLIC 直写不可用，改用 HP_SYS `CPU_INT_FROM_CPU_0`（source 65）。

下一步：在最小 loader 里二分补回初始化（PSRAM heap、board init、flash/缓存
相关），或以 flash XIP 访问为线索直接对比两边 IDF 的 sdkconfig 差异。
板子当前恢复为“可用配置”（厂商 loader + 2-hart OpenSBI + 单核 payload）。

## 八、复现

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
