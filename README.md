# StarryOS on ESP32-S31

## 最新、最完整进展

当前完整交接在 [`stage4-complete-132`](https://github.com/XiaoZi-Li/StarryOS-ESP32S31-port/tree/stage4-complete-132) 分支。该分支包含 tgoskits 132 音频、阶段四复现材料、USB Host/UVC 试验和基线边界说明。`main` 主要保留阶段一到阶段三以及较早的 tgoskits 网络记录。

开始复现前请先阅读 [`BASELINE-BOUNDARIES.md`](BASELINE-BOUNDARIES.md)，确认使用历史基线还是当前 tgoskits 基线。

把 [StarryOS](https://github.com/Starry-OS/StarryOS) 移植到 ESP32-S31（RV32，Sv32 MMU，16 MiB PSRAM）的过程记录。

## 2026-12-23 · tgoskits 新基线

[128 实板验收](tgoskits/128/README.md)记录同一内核上自动启动的 HTTP 与 SSH、30 条用户态命令、300 轮双核压力测试和有线网络数据。
[小内存下的换页对照实验](tgoskits/125/README.md)记录从握手超时、回收策略到管道申请失败的排查过程。
[117 的复测](tgoskits/117/board.md)和[首次千兆接入](tgoskits/120/README.md)保留早期数据。

复现请使用 [板级仓库的 tgoskits 补丁](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/tree/main/patches/tgoskits)。

下文的双核网络版属于原 StarryOS 基线，实测成绩与上述新基线分开记录。

## 阶段三 · 复测与源码入口

**已刷双核网络版**：从[板端仓库下载离线复测手册](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/raw/refs/heads/main/docs/stage3-retest.html)，
保存后用浏览器打开。若单独下载，请在手册顶部填写板端仓库目录。
电脑 USB-C 接 UART，RJ45 网线直连，电脑 `192.168.1.50/24`，板端 `192.168.1.51/24`。
串口使用 115200 8N1，HTTP 与公钥 SSH 开机启动。

| 仓库 | 职责与文件 |
|---|---|
| 本仓库 StarryOS-ESP32S31-port | 保存移植思路、失败现象、修复和真机数据。[实验 10](stage2-riscv32/experiment-10-smp-hart0.md) 第 10.4 节说明最小 loader 和双 hart OpenSBI，第十一节说明网络栈、双核压力测试和同板对照。 |
| [StarryOS-ESP32S31](https://github.com/XiaoZi-Li/StarryOS-ESP32S31) | 提供可应用到固定上游版本的基础和增量补丁、构建及刷写脚本、网络根盘生成器、压测源码和复测手册。[阶段三构建](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/blob/main/REPRODUCE.md#阶段三双核网络版) 使用 `STAGE3=1` 和本地密钥。 |

在本仓库的 [kernel/src 快照](stage2-riscv32/patches/board-bringup/kernel/src) 中，
`dma.rs` 负责 SRAM 分配和 PSRAM 缓存维护，`eth.rs` 配置 GMAC 与 YT8531，
`net_s31.rs` 连接 axnet-ng，`ipi_test.rs` 检查双向核间中断。
跨核定时器和协议栈修改见 [axtask 与 axnet-ng 快照](stage2-riscv32/patches/board-bringup)。

> 本仓库是个人进展记录，不是 StarryOS 官方仓库。板子：ESP32-S31-Function-CoreBoard-1（模组 WROOM-3，16 MB Flash / 16 MB PSRAM）。

## 阶段二 · 单核历史版本

| 你要做什么 | 去哪里 |
|---|---|
| 不编译，直接刷到板子 | [prebuilt payload](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/tree/v0.1.1-bringup/prebuilt)（已真机验证） |
| 从源码从头构建 | [REPRODUCE.md](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/blob/v0.1.1-bringup/REPRODUCE.md) |
| 只要完整移植补丁 | [patches/esp32s31-port.patch](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/blob/v0.1.1-bringup/patches/esp32s31-port.patch) |

以上链接固定在已验证版本 [`v0.1.1-bringup`](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/tree/v0.1.1-bringup)，
不随后续开发变化；最新内容见 [StarryOS-ESP32S31 主分支](https://github.com/XiaoZi-Li/StarryOS-ESP32S31)。

## 进度

| 阶段 | 内容 | 状态 |
|---|---|---|
| 阶段一 | 硬件准备、跑通社区 Linux、弄清启动链路与内存布局 | **完成（2026-12-09）** |
| 阶段二 | StarryOS 补 riscv32 支持，QEMU 跑通，再上板 | **完成（2026-12-10）**：QEMU riscv32 BusyBox shell 跑通；真机上电直接进入 BusyBox shell，可 fork/exec 外部命令（`uname`、`ls`、`cat`、`ps`、`free` 等），结果与板上 Linux 一致 |
| 阶段三 | DMA / 千兆网口 / 双核 SMP | HTTP、SSH、双向 iperf3 和 300 轮双核压测已有[真机记录](stage2-riscv32/experiment-10-smp-hart0.md)。追加复测出现接收超时及串口停顿，稳定性待排查。 |

阶段一的结论：板子上跑起了 annoyedmilk 的 Linux 7.3.7（Buildroot 2026.11，镜像 v1.0.0-rc3），串口进 shell，Wi-Fi 和 SSH 可用。启动链路和内存布局已用实机日志验证，见 `docs/`。

## 阶段二当前成果（2026-12-10）

- QEMU riscv32：Sv32、virtio-blk、ext4、动态链接，BusyBox 1.38 交互 shell 跑通。
- ESP32-S31 真机：loader → OpenSBI → StarryOS，PSRAM 14.5 MB、CLIC、UART 中断、
  320 MHz mtimer 全部工作；内嵌 ext2 根文件系统；上电直接进入 BusyBox shell。
- shell 可以 fork/exec 板上自带 BusyBox 的动态 applet，`/hello` 静态程序也能运行；
  `uname -a`、`ls /`、`ls /bin`、`cat /proc/meminfo`、`ps`、`free` 均正常返回。
- RGB 心跳稳定性测试：GPIO60 上的 WS2812 每 500 ms 换色，串口持续打印心跳；
  2026-12-10 复测 25 秒共 49 次心跳、颜色循环正常。
- 关键修复：
  - 物理 hart 1 → 逻辑 CPU 0；CLIC 按 `scause` bit31 判定中断；
  - S31 的 I-cache 需要厂商 SBI `0x09000612` 同步（`fence.i` 无效）；
  - 多段空闲内存选最大段、启动清零 PSRAM；ext2 目录跳过 inode 0；
  - **控制台输出改走 OpenSBI DBCN**：S31 上轮询 UART TX FIFO 状态位会永久“满”，
    导致 fork 后随机卡死（详见实验 08）；
  - **Sv32 页表深拷贝**：`PageTable32::copy_from` 不再与内核共享 L2 页表，
    避免用户进程退出释放页表时破坏其他地址空间的内核映射
    （表现为 UART 映射丢失、Supervisor Page Fault）；
  - Sv32 根页表只有 4 KB，`Drop` 改为只释放 1 页；
  - pseudofs 的 inode 改为原子计数器，修复 `ps` 触发 slab 内部崩溃。
- 证据：[实验 08](stage2-riscv32/experiment-08-board-bringup.md)、
  [完整启动日志](stage2-riscv32/logs/board-boot-20261210.log)、
  [shell 交互日志](stage2-riscv32/logs/board-shell-20261210.log)、
  [RGB 心跳日志](stage2-riscv32/logs/board-rgb-heartbeat-20261210.log)、
  [最终验收日志（含 cd + 重定向）](stage2-riscv32/logs/board-acceptance-20261211.log)、
  [干净构建产物验收日志](stage2-riscv32/logs/board-acceptance-final-20261211.log)、
  [串口连接说明](stage2-riscv32/board-connect.md)。
- **已修复（2026-12-11）**：`cd` 进入挂载点后重定向/执行外部命令触发的
  `Arc<Mountpoint>` 析构 panic。根因不是 VFS，而是 ESP32-S31 的两段空闲内存：
  第二段（内核 BSS 与 rootfs 之间的小段）加入 slab 堆后，活动堆块会被提前
  当作空闲块复用，挂载点对象被清零。修复：只使用最大空闲段，其余段跳过
  （`patches/axruntime`）。排查过程见
  [实验 09](stage2-riscv32/experiment-09-mountpoint-uaf.md)。
- 阶段二 BusyBox shell 使用 COM10/115200。阶段三已接入 axnet-ng，
  通过网线运行 HTTP、Dropbear 和 iperf3，保留串口控制台。
- 相关提交：`b52c28a`（真机启动）、`8f1c827`（RGB 心跳）、`691d5f4`（启动日志与串口指南）。

## 阶段二最终验收（2026-12-11）

按老师口径（上板启动 + 命令行可用）完成验收，串口日志已归档：

- [board-acceptance-20261211.log](stage2-riscv32/logs/board-acceptance-20261211.log)：
  `cd /tmp` → `echo hi > /tmp/x` → `ls` → `cat /tmp/x`（hi）→ `uname -a` → `ps`
  → `free` → `cd /dev` → `ls` 全部正常，RGB 心跳持续，无 panic。
- [board-acceptance-final-20261211.log](stage2-riscv32/logs/board-acceptance-final-20261211.log)：
  用可复现仓库 [`v0.1.1-bringup`](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/tree/v0.1.1-bringup)
  的干净构建产物刷入后的同口径验收。

## 硬件

| 项 | 值 |
|---|---|
| 开发板 | ESP32-S31-Function-CoreBoard-1 |
| 模组 | ESP32-S31-WROOM-3-N16R16V（16 MB Flash + 16 MB PSRAM） |
| CPU | 双核 RV32 @ 320 MHz（rv32imafc + Zba/Zbb/Zbs） |
| 串口 | COM10（CP210x），115200 8N1，也是烧录口 |
| MAC | 1c:29:04:d1:ff:1a |
| 无线 | Wi-Fi 6（2.4G only）、BT 5.4、802.15.4 |

## 目录

```
├── docs/
│   ├── boot-chain.md       启动链路笔记（实机日志验证）
│   ├── memory-map.md       内存与 Flash 布局
│   ├── hardware-notes.md   硬件、串口、网络、SSH 实测记录
│   └── stage1-report.html  阶段一图文报告
├── stage1-linux/
│   ├── README.md           阶段一执行记录（命令、结果、踩坑）
│   ├── logs/               串口原始日志（Wi-Fi 密码已脱敏）
│   └── scripts/flash.ps1   烧录 / 备份 / 回退脚本
├── stage2-riscv32/
│   ├── README.md           阶段二总览与 QEMU/上板状态
│   ├── experiment-08-board-bringup.md  ESP32-S31 真机启动与踩坑
│   ├── board-connect.md    串口连接板子与启动横幅说明
│   ├── logs/               真机启动日志
│   ├── tools/              板级构建、根文件系统、载荷与串口脚本
│   └── patches/            axplat-esp32s31 平台包与板级 crate 改动
└── README.md
```

## 快速开始（阶段一固件）

前置：esptool 5.7.0。

```powershell
# 备份当前整片 flash
.\stage1-linux\scripts\flash.ps1 -Action backup

# 烧录 Linux（会擦掉整片 flash）
.\stage1-linux\scripts\flash.ps1 -Action flash

# 回退到备份
.\stage1-linux\scripts\flash.ps1 -Action restore
```

镜像不在仓库里，从 [annoyedmilk/esp32-s31-linux releases](https://github.com/annoyedmilk/esp32-s31-linux/releases) 下载 `esp32s31-flash.zip`，选 `esp32s31`（默认构建，rootfs 在 Flash，不需要 U 盘）。

烧完串口 115200，看到 `=== ESP32-S31 Linux / Buildroot ===` 即成功，root 空密码登录。

网络：板子只支持 2.4 GHz Wi-Fi；SSH 只认密钥，把公钥写进 `/root/.ssh/authorized_keys` 后 `ssh root@esp32s31.local`（mDNS）。

## 为什么不用 coreboard1 构建

annoyedmilk 的 `coreboard1` 构建有千兆网口，但 rootfs 必须放在 U 盘里，没盘起不来。阶段一的目标是看 Linux 启动、拿启动链路，用默认 `esp32s31` 构建（rootfs 在 Flash 的 squashfs + UBIFS overlay）更省事，代价是没有 eth0。后续需要网口时再切。

## 参考

- [annoyedmilk/esp32-s31-linux](https://github.com/annoyedmilk/esp32-s31-linux)：本次运行的上游，Linux 7.3.7 + OpenSBI 1.9，含 `docs/internals.md`
- [GrieferPig/esp32-s31-linux](https://github.com/GrieferPig/esp32-s31-linux)：另一个社区移植，Linux 6.18，双核 SMP
- [espressif/esp-linux-bsp](https://github.com/espressif/esp-linux-bsp)：乐鑫官方 BSP，developer preview
- [Starry-OS/StarryOS](https://github.com/Starry-OS/StarryOS)：移植目标，当前只支持 riscv64 / loongarch64 / aarch64

## 许可

本仓库文档与脚本为个人产出。上游代码和镜像遵循各自许可证。


基线边界说明见 [BASELINE-BOUNDARIES.md](BASELINE-BOUNDARIES.md)。历史 StarryOS / 原厂路线与当前 tgoskits 128/132 路线分开复现。
