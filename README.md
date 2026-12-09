# StarryOS on ESP32-S31

把 [StarryOS](https://github.com/Starry-OS/StarryOS) 移植到 ESP32-S31（RV32，Sv32 MMU，16 MiB PSRAM）的过程记录。

> 本仓库是个人进展记录，不是 StarryOS 官方仓库。板子：ESP32-S31-Function-CoreBoard-1（模组 WROOM-3，16 MB Flash / 16 MB PSRAM）。

## 进度

| 阶段 | 内容 | 状态 |
|---|---|---|
| 阶段一 | 硬件准备、跑通社区 Linux、弄清启动链路与内存布局 | **完成（2026-12-09）** |
| 阶段二 | StarryOS 补 riscv32 支持，QEMU 跑通，再上板 | **进行中**：QEMU riscv64 基线已跑通，riscv32 适配未开始 |
| 阶段三 | DMA / 千兆网口 / 双核 SMP | 未开始 |

阶段一的结论：板子上跑起了 annoyedmilk 的 Linux 7.3.7（Buildroot 2026.11，镜像 v1.0.0-rc3），串口进 shell，Wi-Fi 和 SSH 可用。启动链路和内存布局已用实机日志验证，见 `docs/`。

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
│   └── README.md           阶段二：riscv64 基线与 riscv32 适配路径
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
