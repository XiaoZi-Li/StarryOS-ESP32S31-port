# 启动链路笔记

> 基于 2026-12-09 实机串口日志（`stage1-linux/logs/linux-boot-20261209.log`）整理。
> 固件：annoyedmilk/esp32-s31-linux v1.0.0-rc3，esp32s31 默认构建。
> 板子：ESP32-S31-Function-CoreBoard-1（WROOM-3，16 MB Flash / 16 MB PSRAM）。

## 总览

```
ESP ROM → ESP-IDF 二阶段 bootloader → loader 应用（hart 0）→ OpenSBI（hart 1, M 态）→ Linux（hart 1, S 态）
```

和任务书里写的 `ROM → SPL → OpenSBI → U-Boot → Linux` 不完全一样：这套移植没有 U-Boot，二级引导用的是 ESP-IDF 的 bootloader，loader 应用自己兼任了"把内核搬到内存并校验"的角色。乐鑫官方 BSP 那条线才是 SPL + U-Boot FIT。

## 逐级拆解

### 0. 上电复位

```
ESP-ROM:esp32s31-20251218
Build:Dec 18 2025
rst:0x1 (POWERON),boot:0x58 (SPI_FAST_FLASH_BOOT)
SPI mode:DIO, clock div:1
```

ROM 里的固件（mask ROM）从 flash 读二级 bootloader。`rst:0x1` 是上电复位，`boot:0x58` 表示从 SPI flash 启动。注意 ROM 版本日期 2025-12-18，比芯片文档还新，说明这颗芯片的 ROM 还在迭代。

### 1. ESP-IDF 二阶段 bootloader

```
I (26) boot: ESP-IDF v6.1-1-g9e3a34c4d5 2nd stage bootloader
I (46) boot.esp32s31: SPI Flash Size : 16MB
I (54) boot: Partition Table:
I (63) boot:  0 nvs              WiFi data        01 02 00009000 00006000
I (70) boot:  1 phy_init         RF data          01 01 0000f000 00001000
I (76) boot:  2 opensbi          Unknown data     01 40 00010000 00040000
I (83) boot:  3 factory          factory app      00 00 00050000 001c0000
I (89) boot:  4 linux            Unknown data     01 40 00210000 00400000
I (96) boot:  5 rootfs           Unknown data     01 40 00610000 00800000
I (102) boot:  6 data            Unknown data     01 40 00e10000 001f0000
```

这一级是标准的 ESP-IDF bootloader，职责是读分区表、校验、加载 `factory` 分区里的应用。分区表就是这套移植的"磁盘布局"，七个分区的用途见 `memory-map.md`。

### 2. loader 应用（hart 0）

`factory` 分区里跑的是 `s31-linux-loader`，一个 ESP-IDF 应用（版本 v1.0.0-rc3，编译于 2026-12-05）。它做四件事：

```
I (584) esp_psram: Found 16MB PSRAM device
I (584) esp_psram: Speed: 250MHz
I (740) s31-linux-loader: opensbi copied: flash=0x00010000 size=0x00030000 psram=0x50f00000
I (1320) s31-linux-loader: kernel copied: flash=0x00210000 file=0x003ca204 memory=0x003dd970 psram=0x50000000
I (1320) s31-linux-loader: handoff: OpenSBI=0x50f00000 kernel=0x50000000
```

1. 初始化 16 MB 八线 PSRAM（250 MHz），这是 Linux 的"物理内存"
2. 把 OpenSBI 从 flash `0x10000` 拷到 PSRAM `0x50f00000`（0x30000 = 192 KB）
3. 把内核从 flash `0x210000` 拷到 PSRAM `0x50000000`，同时按 `linux` 分区末尾的 size/CRC32 清单校验
4. 回写 D-cache、配置 hart 1 的 PMA（物理内存属性，让 hart 1 能访问 PSRAM）、把 hart 1 放去 OpenSBI 入口，自己留在 hart 0

之后 hart 0 不退出，转成 ESP-Hosted 无线固件：

```
I (87)  stats: ESP-Hosted Firmware version :: NG-1.0.6.0.30
I (1470) s31-linux-loader: hart 0 resident, heap: 338244 bytes free, 77404 internal
```

这就是这套移植"单核 Linux"的原因：hart 0 被 Wi-Fi/蓝牙/802.15.4 固件占着，Linux 只用 hart 1。注意 ESP-Hosted 固件通过共享内存（`0x2f050000`）和 Linux 通信，不是 USB。

### 3. OpenSBI（hart 1，M 态）

```
OpenSBI v1.0.0-rc3
Platform Name               : ESP32-S31
Platform HART Count         : 1
Platform Timer Device       : esp32s31-mtimer @ 320000000Hz
Platform Console Device     : esp32s31-uart0
Firmware Base               : 0x50f00000
Firmware Size               : 180 KB
Domain0 Boot HART           : 1
Domain0 Next Address        : 0x50000000
Domain0 Next Mode           : S-mode
Boot HART Base ISA          : rv32imafcbnx
```

OpenSBI 跑在 M 态，负责最后的特权级准备：配置 CLIC、定时器（`esp32s31-mtimer`，不是标准 CLINT）、PMP 保护（把 OpenSBI 自己和 hart 0 的无线固件堆用 PMP 锁住，Linux 碰不到），然后跳到 `0x50000000` 进 S 态。

`rv32imafcbnx` 里的 `b` 是位操作扩展（Zba/Zbb/Zbs），`x` 是厂商扩展。内核编译时也用了这些扩展（上游 patch 0020）。

### 4. Linux（hart 1，S 态）

```
Linux version 7.3.7 ... riscv32-buildroot-linux-musl-gcc ...
Machine model: Espressif ESP32-S31-WROOM-3-N16R16V
Kernel command line: earlycon=sbi console=ttyS0,115200 esp32_shm.radio_service=bt+154 root=/dev/mtdblock0 rootfstype=squashfs ro rootwait init=/sbin/overlay-init
CLIC: initialized, 48 interrupts, S-mode non-vectored
Memory: 11468K/16384K available
```

关键点：

- **CLIC**：S31 没有 PLIC，外部中断走 CLIC。日志里 `48 interrupts, S-mode non-vectored` 说明 48 个中断源、非向量模式。这是和 QEMU virt（PLIC）最大的差别，StarryOS 上板必须自己写 CLIC 驱动
- **rootfs**：`root=/dev/mtdblock0`，squashfs 只读挂到 `/rom`，`/sbin/overlay-init` 再把 UBIFS（mtd1）叠成可写的 `/overlay` 和 `/`
- **串口**：`2038a000.serial: ttyS0`，基址 0x2038A000，不是 8250 兼容
- **内存**：16384K 里 Linux 可用 11468K，剩下的被 OpenSBI、DMA 池、无线固件堆、pstore 占掉

### 5. 用户空间启动

```
Starting syslogd: OK
Starting klogd: OK
Running sysctl: OK
zram0: detected capacity change from 0 to 12288
Adding 6140k swap on /dev/zram0
Starting watchdog: OK
Loading nftables rules: OK
Starting network: OK
Starting crond: OK
Starting dropbear sshd: OK
Starting mdnsd: OK

=== ESP32-S31 Linux / Buildroot ===
```

Buildroot 的 init 脚本按编号顺序拉起服务，最后打印 banner。mdnsd 让 `esp32s31.local` 能被解析，这是 SSH 用主机名而不是 IP 的原因。

## 对 StarryOS 移植的含义

| 环节 | 现状 | StarryOS 需要做什么 |
|---|---|---|
| 二级引导 | ESP-IDF bootloader + loader 应用，跑 hart 0 | 可以复用：把 StarryOS 内核当成 payload 放进 `linux` 分区，loader 拷到 PSRAM 后跳转 |
| 内核格式 | Linux Image + size/CRC32 清单 | 改 loader 认 StarryOS 的镜像格式，或者让 StarryOS 输出符合清单的镜像 |
| 特权级 | OpenSBI 从 M 态跳 S 态，传 DTB 指针 | StarryOS 要能吃 S-mode 启动，支持内建 DTB 或不用 DTB |
| 中断 | CLIC，48 源，非向量 | 写 CLIC 驱动，替换 PLIC 假设 |
| 定时器 | esp32s31-mtimer @ 320 MHz | 写 mtimer 驱动，SBI TIME 扩展也能用 |
| 串口 | 0x2038A000，非 8250 | 写 UART 驱动，或用 SBI DBCN 早期输出 |
| 内存 | PSRAM 0x50000000 起，内部 SRAM 0x2F000000 起 | 链接脚本、物理内存管理器按两段内存写 |
| 页表 | Sv32 两级 | StarryOS 只有 Sv39/Sv48，这是最大的改造点 |
| rootfs | squashfs + UBIFS overlay | 先用 initramfs 或内存根文件系统跑测试，rootfs 最后做 |

## 待验证

- loader 校验内核的清单格式（`linux.size` 最后 12 字节）细节
- CLIC 的 M 态配置是否完全由 OpenSBI 完成，S 态还需要哪些寄存器操作
- PSRAM 的 cache 属性（cached 0x50000000 / uncached 0xC0000000）在 StarryOS 里怎么映射
- hart 0 的无线固件是否必须存在（不启动 Wi-Fi 时能否释放 hart 0 给 Linux）
