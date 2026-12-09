# 内存与 Flash 布局

> 数据来源：`stage1-linux/logs/linux-boot-20261209.log` 实测 + annoyedmilk 的 `docs/internals.md`。
> 板子：ESP32-S31-Function-CoreBoard-1，16 MB Flash + 16 MB PSRAM，512 KB 内部 SRAM。

## 地址空间总览

| 区间 | 大小 | 用途 |
|---|---|---|
| `0x2F000000` - `0x2F080000` | 512 KB | 内部 SRAM（hart 访问不经过 cache） |
| `0x20380000` 附近 | — | 外设寄存器（UART0 在 `0x2038A000`） |
| `0x50000000` - `0x50FFFFFF` | 16 MB | PSRAM，cached，Linux 的物理内存 |
| `0xC0000000` - `0xC0FFFFFF` | 16 MB | PSRAM 的 uncached 别名（同一块内存的另一视图） |
| `0x00000000` - `0x00FFFFFF` | 16 MB | Flash 的 MMU 映射（XIP 用） |

关键理解：PSRAM 有两个地址视图，`0x50000000` 走 cache，`0xC0000000` 不经过 cache。DMA 和崩溃日志（pstore）必须用 uncached 别名，否则 cache 和 DMA 会打架。

## PSRAM 布局（Linux 视角）

| 地址 | 大小 | 用途 | 属性 |
|---|---|---|---|
| `0x50000000` | 约 14.2 MB | Linux 可用 RAM 起点，内核 Image 也加载在这 | 可读可写可执行 |
| `0x50E78000` | 32 KB | pstore / ramoops 崩溃日志 | 保留，no-map，Linux 通过 `0xC0E78000` 写 |
| `0x50E80000` | 256 KB | hart 0 无线固件堆 | 保留，no-map |
| `0x50EFF000` | 4 KB | OpenSBI 下方的 guard page（APM 陷入用） | 保留，no-map |
| `0x50F00000` | 192 KB | OpenSBI（128 KB 代码 + 64 KB 数据/堆栈） | 保留，no-map |
| `0x50F30000` | 64 KB | Linux RAM | 可读写 |
| `0x50F40000` | 768 KB | LCD 帧缓冲（只有 Korvo-1 用；S31 板子是 Linux RAM） | 按板子不同 |

实测内核启动时打印的各段保留内存：

```
OF: reserved mem: 0x50f00000..0x50f2ffff (192 KiB) opensbi@50f00000
OF: reserved mem: 0x50eff000..0x50efffff (4 KiB) apm-guard@50eff000
OF: reserved mem: 0x50e80000..0x50ebffff (256 KiB) fw-heap@50e80000
OF: reserved mem: 0x50e78000..0x50e7ffff (32 KiB) pstore@50e78000
OF: reserved mem: 0xc0e78000..0xc0e7ffff (32 KiB) ramoops@c0e78000
```

`Memory: 11468K/16384K available` —— 16 MB 里 Linux 实际拿到 11.2 MB，差的 4.9 MB 就是上面这些保留区加上内核自身、页表等开销。

`free` 实测：

```
              total        used        free      shared  buff/cache   available
Mem:          11896        5328         692          28        5876        5028
Swap:          6140         580        5560
```

MemTotal 11896 kB ≈ 11.6 MiB，和作者 README 一致。Swap 是 zram（内存压缩出来的假交换区），不占 flash。

## 内部 SRAM 布局

| 地址 | 大小 | 用途 |
|---|---|---|
| `0x2F040000` | 56 KB | Linux 的 DMA 池（`shared-dma-pool`），所有外设 DMA 都用这块 |
| `0x2F04E000` | 8 KB | Linux 的 trap 代码（`CONFIG_RISCV_TRAP_SRAM`），异常处理放在 SRAM 里避免 cache 问题 |
| `0x2F050000` | 52 KB | 共享块：loader 请求、flash 邮箱、ESP-Hosted 环形队列 |
| `0x2F079000` | 4 KB | LCD DMA 描述符环（只有 Korvo-1） |

内部 SRAM 还有一大块被 loader 和无线固件占着：loader 静态段约 156 KB，ESP-IDF 堆约 210 KB（不含 802.15.4 时）。

## Flash 分区表

```
## Label            Usage          Type ST Offset   Length
 0 nvs              WiFi data        01 02 00009000 00006000   (24 KB)
 1 phy_init         RF data          01 01 0000f000 00001000   (4 KB)
 2 opensbi          Unknown data     01 40 00010000 00040000   (256 KB)
 3 factory          factory app      00 00 00050000 001c0000   (1.75 MB)
 4 linux            Unknown data     01 40 00210000 00400000   (4 MB)
 5 rootfs           Unknown data     01 40 00610000 00800000   (8 MB)
 6 data             Unknown data     01 40 00e10000 001f0000   (1.94 MB)
```

对应关系：

- `factory` 里是 loader + 无线固件，由 ESP-IDF bootloader 加载执行
- `opensbi` 和 `linux` 由 loader 拷到 PSRAM，不是直接执行
- `rootfs` 是 squashfs 只读根文件系统，内核用 `root=/dev/mtdblock0` 挂载
- `data` 是 UBIFS 可写分区，启动后被 overlay-init 叠成 `/overlay` 和 `/`，所有修改（Wi-Fi 配置、SSH 公钥）都存在这里

## Flash 写入注意

- 烧录用 `write-flash 0x0 flash.bin`，14.7 MB 的整片镜像覆盖到 0xE10000 之后
- `flash_erase /dev/mtd1 0 0` 会清空 `data` 分区，等价于恢复出厂：Wi-Fi 配置和 SSH 公钥都会丢
- 备份用整片读回（16 MB），回退时整片写回，见 `stage1-linux/scripts/flash.ps1`

## 对 StarryOS 的映射要点

StarryOS 上板时需要把上面这张表翻译成自己的物理内存管理器：

1. 可用内存是两段不连续：PSRAM `0x50000000` 起约 14 MB（避开保留区）+ 内部 SRAM 小块
2. PSRAM 是 cached 的，DMA 必须用 `0xC0000000` 别名或者显式回写/失效 cache
3. 内核不能假设从 `0x80000000`（QEMU virt 的 DRAM 起点）启动，链接脚本要按 `0x50000000` 写
4. Sv32 的 4 GiB 虚拟空间里，`0x50000000` 和 `0xC0000000` 都在内核直接映射区，页表为 4 KB 页时高 10 位分别是 0x140 和 0x300
