# 板子参数核对：任务书 vs 实测

> 日期：2026-12-10
> 数据来源：ESP-IDF v6.1.1 的 `soc_caps.h`、annoyedmilk Linux 的启动日志、esptool 识别结果、eth_rgb 固件实测。
> 目的：确认任务书参数哪些是真的、哪些有差异、哪些会影响 StarryOS 移植。

## 一、逐项核对

| 任务书参数 | 实测 / 官方头文件 | 结论 |
|---|---|---|
| 双核 32 位 RISC-V | `SOC_CPU_CORES_NUM (2U)`；Linux 日志 `Platform HART Count: 1`（另一个给了无线固件） | ✅ 双核，但 Linux 只用 1 个 |
| 主频最高 320 MHz | loader 日志 `cpu_start: cpu freq: 320000000 Hz`；OpenSBI `esp32s31-mtimer @ 320000000Hz`；esptool 报 300 MHz | ✅ **以 320 MHz 为准**，esptool 的 300 是标称值 |
| 6.86 CoreMark/MHz | 未实测 | ⏳ 待测（跑 coremark 可验证） |
| 其中一个核带 128 位数据通路和 SIMD | `SOC_SIMD_INSTRUCTION_SUPPORTED 1`；`SOC_SIMD_PREFERRED_DATA_ALIGNMENT 16`（16 字节 = 128 位） | ⚠️ SIMD 存在，但**哪个核、什么指令集待确认** |
| Sv32 MMU | Linux 7.3.7 以 Sv32 跑起来 | ✅ |
| 512 KB 片上 SRAM | Linux 内存布局 `0x2F000000`–`0x2F080000`；OpenSBI 报 512 KiB | ✅ |
| 8 位 DDR PSRAM，最高 250 MHz | 日志 `oct_psram: BitMode: 0x00 (X8 Mode)`、`Speed: 250MHz` | ✅ |
| Flash 与 PSRAM 可同时访问 | `SOC_PSRAM_MEMSPI_IS_INDEPENDENT 1`（PSRAM 有独立 MEMSPI 控制器） | ✅ 硬件支持，XIP 的前提 |
| Octal SPI | `oct_psram` 驱动，16 MB 八线 | ✅ |
| Wi-Fi 6 / BT 5.4 / 802.15.4 | esptool Features 确认；ESP-Hosted NG-1.0.6.0.30 跑在 hart 0 | ✅ |
| 千兆以太网 MAC | eth_rgb 固件实测 1000 Mbps（YT8531 PHY）；annoyedmilk 的 esp32s31 构建**没有 eth0** | ✅ 硬件在，驱动看构建 |
| USB 2.0 HS OTG | 未验证；esp32s31 构建没启用 DWC2 | ⏳ 待验证 |
| SDIO / DVP / LCD / JPEG / 2D-DMA / 双 I2S / 14 路触摸 / 60 GPIO | 部分可从 ID 确认（GPIO、RMT、I2S）；其余按需 | ⏳ 阶段三/四再看 |
| 安全启动 / Flash 加密 / TEE | 未验证，不影响移植 | ➖ 跳过 |
| 16 MB Flash + 16 MB PSRAM | 实测 `SPI Flash Size: 16MB`、`Found 16MB PSRAM` | ✅ |
| 板载 RGB LED（GPIO60） | eth_rgb 实测 | ✅ |
| 板载麦克风 + ES8311 + 功放 | Linux 无音频驱动 | ⏳ 阶段四自己做 |
| 板载 JTAG（USB Serial/JTAG） | 硬件在；coreboard1 构建支持 | ⏳ 上板调试时验证 |

## 二、2026-12-10 上板实测补充

板子在线（annoyedmilk Linux 运行中），通过 SSH 实测：

```
# /proc/cpuinfo
processor : 0
hart      : 1
isa       : rv32imac_zicntr_zicsr_zifencei_zaamo_zalrsc_zca_zba_zbb_zbs
mmu       : sv32
uarch     : esp,esp32s31
mvendorid : 0x612
marchid   : 0x80000003
```

关键结论：

- **Linux 的 ISA 字符串里没有 SIMD/P 扩展**，只有 `imac` 加位操作（zba/zbb/zbs）、原子（zaamo/zalrsc）、压缩（zca）。这不代表硬件没有 SIMD（ESP-IDF 的 `SOC_SIMD_INSTRUCTION_SUPPORTED` 是 1），而是 Linux 内核没有启用它。S31 的 SIMD 大概率是自定义扩展，需要裸机测试确认。
- Linux 跑在 **hart 1**，和 OpenSBI 日志一致。
- `ip link` 只有 `lo` 和 `wlan0`，**网线插着但没有 eth0**，确认 esp32s31 构建没有启用以太网驱动。
- dmesg 里没有 USB 相关日志，USB Host 同样没启用。
- 内存 MemTotal 11896 kB，和之前一致。

## 三、三个需要解决的问题

### 1. SIMD 在哪个核

任务书说"其中一个核带 128 位数据通路和 SIMD 指令"，但没说哪个核，ESP-IDF 的头文件也只有总开关，没有分核信息。

这直接影响 StarryOS：如果 SIMD 在 hart 0，而 annoyedmilk 的 loader 把 hart 0 锁给了无线固件（`hart 0 resident` + PMP 隔离），StarryOS 就跑在 hart 1 上，用不到 SIMD。

解决思路：

- **阶段二/三不使用 Wi-Fi**：让 loader 不启动无线固件，两个核都交给 StarryOS，SIMD 核可以用于向量化。需要改 loader（annoyedmilk 的 `bootloader/`）。
- **确认 SIMD 归属**：写一个裸机测试，在两个核上分别执行 SIMD 指令（`SOC_SIMD_INSTRUCTION_SUPPORTED`），看哪个核会 trap。这个实验可以放在阶段三。
- **Rust 的支持**：S31 的 SIMD 如果是自定义扩展，Rust 标准库里没有对应 intrinsics，只能用内联汇编。所以 SIMD 不作为阶段二的目标，先把标量路径跑通。

### 2. 512 KB SRAM 装不下内核

这是硬约束：Linux 的内核 Image 4.6 MB，根本不可能放进 512 KB SRAM。所以内核必须 **XIP 从 flash 执行**，只有 data/bss 和堆放 PSRAM。

具体方案（已写进 `size-optimization.md`）：

- text 段链接到 flash 的 MMU 映射区，执行时不拷贝
- data/bss 链接到 PSRAM `0x50000000`
- 内部 SRAM 只放 DMA 池、trap 代码、核间共享环
- 链接脚本要按"两段不连续内存"写

依赖的硬件特性是 `SOC_PSRAM_MEMSPI_IS_INDEPENDENT`：flash 和 PSRAM 各有独立控制器，可以同时访问，这是 XIP 执行时还能读写 PSRAM 数据的前提。

### 3. 双核怎么用

annoyedmilk 的方案是 hart 0 跑无线固件、hart 1 跑 Linux，所以 Linux 是单核。

StarryOS 的两个选择：

- **先单核**（阶段二）：和 Linux 一样只用 hart 1，把所有移植工作做完
- **后双核**（阶段三）：改 loader 不启动无线固件，用 OpenSBI 的 HSM 或者自己写核间启动，把 hart 0 拉起来跑 StarryOS

双核的前提是核间中断（CLIC 的 IPI）和共享内存同步，这是阶段三的核心工作。Wi-Fi 和双核在硬件上是互斥的（hart 0 只有一个），任务书阶段四的 Wi-Fi 任务需要权衡：要么放弃双核，要么把无线固件换成别的方案。

## 三、对移植路线的影响

| 发现 | 影响 |
|---|---|
| 主频 320 MHz（不是 esptool 的 300） | 定时器频率按 320 MHz 算，已确认 |
| SIMD 归属不明 | 不作为阶段二目标，阶段三做裸机测试确认 |
| 512 KB SRAM | 必须 XIP，链接脚本按两段内存写 |
| 双核与 Wi-Fi 互斥 | 阶段二单核，阶段三再决定要不要牺牲 Wi-Fi 换双核 |
| esp32s31 构建没有 eth0 | 阶段三网口驱动要基于 coreboard1 的 dts 或自己写 |
| PSRAM 可 DMA 但需 cache 维护 | DMA 层要配 cache 回写/失效，阶段三做 |

## 四、结论

任务书的参数基本都对得上，唯一需要修正的是主频以 320 MHz 为准。真正的三个硬约束是：512 KB SRAM 逼着必须 XIP、SIMD 的核归属未知、双核和 Wi-Fi 在 hart 0 上互斥。

这三个都不是阶段二能解决的，阶段二的目标不变：单核、XIP 预留、先把 riscv32 的 shell 跑起来。
