# 阶段一：硬件准备与熟悉平台

> 验收标准（任务书）：看到 Linux 在板子上启动的串口日志，写一份启动链路与内存布局笔记。
> 结果：**达成**。2026-12-09 板子跑起 annoyedmilk 的 Linux 7.3.7，串口进 shell，Wi-Fi 和 SSH 可用。

## 时间线

### 2026-12-08 · 硬件熟悉与既有固件

- 板子到手，确认模组是 ESP32-S31-WROOM-3-N16R16V（16 MB Flash / 16 MB PSRAM）
- 安装 ESP-IDF v6.1.1（v5.5.6 的芯片列表里没有 s31），烧录官方示例，打通串口 COM10
- 写了一套以太网控制 RGB 的固件（eth_rgb）：RGMII + YT8531 PHY、WS2812、HTTP、UDP 广播
  - 踩坑：YT8531 硬件复位后会偷偷关自协商，RGMII 的 Tx/Rx 各要加约 2 ns 时钟延迟，不补的话链路能起来但收不到包
  - 踩坑：网线直连电脑没有 DHCP，备用地址要从 169.254 改成和电脑同网段
- 整片备份 flash 到 `s31_full_flash_20261208.bin`（后续已删，被 12-09 的备份替代）
- 该固件工程和现场纪要保留在 `E:\ESP\personal_demo\s31\`，不在本仓库

### 2026-12-09 · 选定 Linux 移植方案

对比了四个方案：

| 方案 | 不用 U 盘 | 网口 | 备注 |
|---|---|---|---|
| annoyedmilk `esp32s31`（默认） | 是 | 否 | **本次选择**，rootfs 在 Flash，有中文文档 |
| annoyedmilk `coreboard1` | 否 | 千兆 | rootfs 必须放 U 盘 |
| GrieferPig `generic` | 是 | 否 | 双核 SMP，但作者没测过这块板 |
| 官方 `espressif/linux` + BSP | 是（要自己编） | 是 | developer preview，只作长期关注 |

选择理由：阶段一只要看到 Linux 启动，默认构建插一根数据线就能跑，rootfs 可写（squashfs + UBIFS overlay），和任务书点名的上游一致。

### 2026-12-09 · 备份、烧录、启动

备份：

- 先用 1.5 Mbps 读整片，60.9% 处报 `Corrupt data, expected 0x1000 bytes but received 0xfc1`
- 降到 921600 重读成功，16 MB，SHA256 `50CA8A1A...D716`
- 验证结构：bootloader @0x2000（E9）、分区表 @0x8000（AA50，nvs/phy_init/factory）、app @0x10000（E9）

烧录：

```powershell
esptool --chip esp32s31 -p COM10 -b 921600 erase-flash
esptool --chip esp32s31 -p COM10 -b 921600 write-flash 0x0 flash.bin
```

- erase 1.9 秒
- write 14671872 字节，145.2 秒，808.3 kbit/s，Hash verified
- hard reset 后串口 115200 看到完整启动链路

结果：

- `=== ESP32-S31 Linux / Buildroot ===`，`root@esp32s31:~#`
- `uname -a`：Linux 7.3.7 #1 PREEMPT riscv32 GNU/Linux
- MemTotal 11896 kB，MemAvailable 5056 kB
- rootfs：squashfs 7.9M 只读挂 /rom，UBI overlay 572K 可写
- swap：zram 6140K
- CPU online：0（单核）
- 启动链路和内存布局见 `docs/boot-chain.md`、`docs/memory-map.md`

### 2026-12-09 · Wi-Fi 与 SSH

- 先按 `Zhijia-5G` 配，一直 `wpa_state=SCANNING`；`iw dev wlan0 scan` 发现 5G SSID 根本扫不到
- S31 只支持 2.4 GHz，2.4G 频段上有同名 `Zhijia`（2447 MHz），换过去一次连上
- 状态：WPA2-PSK / CCMP，信号 -40 dBm，DHCP 拿到 `192.168.110.172/24`
- SSH：Dropbear 只认密钥，把电脑的 `id_rsa.pub` 写进 `/root/.ssh/authorized_keys`，`ssh root@esp32s31.local` 免密登录成功

## 验收对照

| 任务书要求 | 完成情况 | 证据 |
|---|---|---|
| 下单开发板、板子到货前熟悉 QEMU | 板子已到，Linux 已在板上跑通 | 本文件 |
| 搭建 ESP-IDF，烧录示例，打通串口 | 完成（12-08） | 现场纪要 `DEV_LOG.md` |
| 在板子上跑一次官方或社区 Linux 移植 | 完成，annoyedmilk v1.0.0-rc3 | `logs/linux-boot-20261209.log` |
| 弄清启动链路（ROM → … → Linux） | 完成，实测逐级日志 | `docs/boot-chain.md` |
| 弄清内存布局（SRAM / PSRAM / Flash XIP） | 完成，含保留区和缓存别名 | `docs/memory-map.md` |
| 看到 Linux 启动的串口日志 | 完成，到 shell | `logs/linux-boot-20261209.log` |
| 写启动链路与内存布局笔记 | 完成 | `docs/` 下两篇 |

## 踩坑记录

| 现象 | 原因 | 处理 |
|---|---|---|
| 读整片在 60% 报 Corrupt data | CP210x 在 1.5 Mbps 下不稳 | 降到 921600 |
| `Zhijia-5G` 连不上，一直 SCANNING | 5 GHz 频段，S31 只支持 2.4 GHz | 换 2.4G 的 `Zhijia` |
| 烧完 Linux 后 RGB 灯还亮绿 | WS2812 是锁存型，芯片复位不复位灯珠；新固件没有灯驱动 | 断电重启即灭，不是故障 |
| `ssh esp32s31.local` 报 Host key verification failed | known_hosts 里原来存的是 IP | 加 `-o StrictHostKeyChecking=accept-new` |
| 界面和作者截图不一样 | 作者截图是 korvo1 构建 + fastfetch | 我们的精简构建没有 fastfetch/bash，正常 |

## 固件与镜像

| 项 | 值 |
|---|---|
| 上游 | annoyedmilk/esp32-s31-linux |
| 版本 | v1.0.0-rc3（Linux 7.3.7，Buildroot 2026.11） |
| 构建 | `esp32s31`（默认，rootfs 在 Flash） |
| 镜像 | `esp32s31-linux-v1.0.0-rc3-esp32s31-flash.zip` |
| zip SHA256 | `50e1d8175f3442e0ab099bc85f93bd1382d64d0cb2d8acb0a9b79e414d9be89d` |
| flash.bin | 14.7 MB |
| 镜像位置 | `E:\ESP\personal_demo\s31\linux\images\annoyedmilk-v1.0.0-rc3\`（不进仓库） |

## 日志说明

`logs/` 下六个文件都是 2026-12-09 的原始串口抓取，只把 Wi-Fi 密码和 PSK 替换成了 `<redacted>`：

- `linux-boot-20261209.log`：从上电到 shell 的完整启动日志（23 KB）
- `linux-checks-20261209.log`：uname / meminfo / df / ip / cpu online / mtdinfo / free
- `wifi-setup-20261209.log`：第一次配 5G SSID 失败的记录
- `wifi-scan-20261209.log`：扫描结果，能看出 5G SSID 不可见、2.4G 的 `Zhijia` 可见
- `wifi-fix-20261209.log`：换成 2.4G 后连接成功
- `ssh-key-20261209.log`：公钥写入过程
