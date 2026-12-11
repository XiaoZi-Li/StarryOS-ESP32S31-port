# 阶段二：StarryOS 移植到 riscv32

> **要直接复现，用可复现构建包**：
> [StarryOS-ESP32S31](https://github.com/XiaoZi-Li/StarryOS-ESP32S31)（已验证版本
> [`v0.1.1-bringup`](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/tree/v0.1.1-bringup)，
> 含补丁、构建/刷写脚本、真机验证过的 prebuilt payload）。
> 本文档只记录过程与实验细节。

> 目标：先在 QEMU riscv32 上把 StarryOS 跑进 shell，再上 ESP32-S31。
> 状态（2026-12-10）：**riscv32 内核已在 QEMU 上跑通 BusyBox 交互 shell**；
> **ESP32-S31 真机已启动内核、挂载 ext2 根文件系统、跑通用户态 write/exit，并有 RGB 心跳稳定性测试**。
> 板子当前通过 **USB-UART 串口**（COM10，115200）连接，启动横幅与完整日志见
> [board-connect.md](board-connect.md) 和 [logs/board-boot-20261210.log](logs/board-boot-20261210.log)。
> 阶段二最终验收（2026-12-11，含 `cd` + 重定向）：
> [logs/board-acceptance-20261211.log](logs/board-acceptance-20261211.log)、
> 干净构建产物验收：[logs/board-acceptance-final-20261211.log](logs/board-acceptance-final-20261211.log)。
> SSH 需要网络驱动 + 协议栈 + sshd，尚未启用。
> 真机 BusyBox 动态 shell 的挂载点清零问题已于 2026-12-11 定位并修复
> （根因是第二段空闲内存加入 slab 堆后提前复用活动块），见实验 09。

## 一、已完成：QEMU riscv64 基线

### 环境

| 项 | 值 |
|---|---|
| 宿主 | WSL2 Ubuntu 22.04 |
| StarryOS | commit `2e075ac`（main），clone 在 `~/starry-esp32s31/StarryOS` |
| QEMU（riscv64） | 11.1.4，装在 `~/.local/bin` |
| QEMU（riscv32） | 6.2.0（系统自带，偏旧，第二阶段后期要升级） |
| 交叉工具链 | `~/starry-work/toolchains/riscv64-linux-musl-cross` |
| Rust | rustup 已装 `nightly-2026-02-25`（StarryOS 的 `rust-toolchain.toml` 指定） |
| 其他依赖 | clang 14、cmake 3.22、gcc、make |

环境脚本：`~/starry-esp32s31/starry-env.sh`

```bash
export PATH="$HOME/starry-work/toolchains/riscv64-linux-musl-cross/bin:$PATH"
export RUSTFLAGS="-A warnings"
```

### 步骤与结果

```bash
source ~/starry-esp32s31/starry-env.sh
cd ~/starry-esp32s31/StarryOS
make rootfs   # 下载 rootfs-riscv64.img（1.0 GB）
make build    # 35.16 秒完成
make run      # QEMU 启动
```

启动输出（节选）：

```
arch = riscv64
platform = riscv64-qemu-virt
target = riscv64gc-unknown-none-elf
build_mode = release

Welcome to Starry OS!
SHLVL=1
HOME=/root
PWD=/

Use apk to install packages.

starry:~#
```

`make run` 是交互式的，退出 QEMU 按 `Ctrl+A` 再按 `X`。

### 顺带清理

`~/starry-work/StarryOS`（项目三阶段 0 跑 1A 用过的旧 clone）里的 `target` 构建缓存和编译产物已删除，1.3 GB 降到 56 MB，源码和 git 历史保留。

## 二、riscv32 适配的技术路径

### 摸底结论

1. **工具链有现成 target**：nightly-2026-02-25 的 rustup 里能列到 `riscv32imafc-unknown-none-elf`，正好匹配 S31 的 `rv32imafc`，不用自己造 target。目前未安装，需要 `rustup target add`。
2. **ARCH 分支写死**：`make/platform.mk` 只认 `x86_64`、`riscv64`、`aarch64`、`loongarch64`，加 riscv32 要改这个文件。
3. **平台包是外部 crate**：默认平台用 crates.io 上的 `axplat-riscv64-qemu-virt`，通过 `cargo axplat info` 解析配置。`PLAT_CONFIG` 支持显式指定配置文件，`MYPLAT` 支持换平台包，这两个是 riscv32 的入口。
4. **没有 riscv32 平台包**：需要照 `axplat-riscv64-qemu-virt` 写一个 `axplat-riscv32-qemu-virt`，内容包括：
   - Sv32 两级页表（10 + 10 + 12 位，32 位 PTE）
   - CLINT 定时器
   - 8250 串口（QEMU virt）
   - 启动入口和内存布局
5. **64 位假设**：StarryOS 内核和依赖里写死的 64 位地址宽度、原子操作、syscall ABI 要逐个改。用编译器报错驱动，不靠人工找。

### 平台包结构参考

现有依赖的写法（`Cargo.toml`）：

```toml
[dependencies.axplat-riscv64-visionfive2]
version = "0.1.0-pre.1"
features = ["fp-simd", "irq", "rtc"]
optional = true
```

说明 axplat 系列是版本化发布的 crate，不是仓库内源码。riscv32 平台包大概率要走本地 path 依赖或自己的 fork。

## 三、下一步实验

> 第一次实验（2026-12-10）：7 类错误清单见 [experiment-01-riscv32-first-build.md](experiment-01-riscv32-first-build.md)。
> 第二次实验（2026-12-10）：工具链选型与 axcpu 的 Sv32 补丁见 [experiment-02-toolchain-and-axcpu.md](experiment-02-toolchain-and-axcpu.md)。
> 第三次实验（2026-12-10）：Sv32 页表与 11 个 crate 的补丁见 [experiment-03-sv32-and-patches.md](experiment-03-sv32-and-patches.md)。
> 第四次实验（2026-12-10）：补齐 lwext4 工具链与网络层，进入内核主体见 [experiment-04-lwext4-and-kernel.md](experiment-04-lwext4-and-kernel.md)。
> 第五次实验（2026-12-10）：内核第一轮，发现 32 位 syscall ABI 差异见 [experiment-05-kernel-syscall-abi.md](experiment-05-kernel-syscall-abi.md)。
> 第六次实验（2026-12-10）：syscall 兼容层的完整映射与实施方案见 [experiment-06-syscall-compat-design.md](experiment-06-syscall-compat-design.md)。
> 第七次实验（2026-12-10）：riscv32 内核启动到用户态，全部踩坑与修复见 [experiment-07-boot-to-userspace.md](experiment-07-boot-to-userspace.md)。
> 第八次实验（2026-12-10）：ESP32-S31 真机启动、载荷格式、CLIC 与 S31 I-cache 同步，见 [experiment-08-board-bringup.md](experiment-08-board-bringup.md)。
> 第九次实验（2026-12-11）：`cd` 进挂载点后析构 panic 的根因（多段空闲内存导致堆块提前复用）与修复，见 [experiment-09-mountpoint-uaf.md](experiment-09-mountpoint-uaf.md)。
> 第十次实验（2026-12-11）：SMP 前半程——2 hart 的 OpenSBI、无射频最小 loader、hart 0 进 warm boot 并停在 HSM，见 [experiment-10-smp-hart0.md](experiment-10-smp-hart0.md)。
> 连接板子与启动日志：[board-connect.md](board-connect.md)、[logs/board-boot-20261210.log](logs/board-boot-20261210.log)。

1. 给工具链装 target：

```bash
rustup target add riscv32imafc-unknown-none-elf --toolchain nightly-2026-02-25
```

2. 在 `make/platform.mk` 里加 riscv32 分支，先指向一个占位平台配置，跑 `make ARCH=riscv32 build`，把编译器报的第一批错误收集下来。

3. 那批错误就是后续工作的地图：预计会集中在地址宽度（`usize` 假设 64 位）、页表项定义、原子操作、以及 `riscv` crate 的寄存器位宽上。

## 四、到 ESP32-S31 上板的差距

> 已完成：`axplat-esp32s31` 平台包、loader 镜像头与 manifest、CLIC/UART/定时器、
> ext2 ramdisk 根文件系统、用户态 write/exit 真机验证。
> 未完成：BusyBox 动态 shell（板级 VFS inode 清零问题），详见实验 08。

| 环节 | QEMU virt（riscv32） | ESP32-S31 | 现状 |
|---|---|---|---|
| 中断控制器 | PLIC | **CLIC**，48 源，非向量 | 已实现，按 bit31 判定中断 |
| 定时器 | CLINT | esp32s31-mtimer @ 320 MHz | 已实现（SBI TIME + rdtime） |
| 串口 | 8250 | 0x2038A000，ESP32-S3 风格 | 已实现（RX 中断 + 环形缓冲） |
| 内存起点 | 0x80000000 | PSRAM 0x50000000 | 已实现（14.5 MB + reserved rootfs） |
| 启动 | QEMU 直接加载内核 | ESP-IDF loader → OpenSBI → S-mode | 已实现（64 字节镜像头 + SIZE/CRC 清单） |
| 缓存 | 无 | PSRAM cached；I-cache 不认 fence.i | 已实现（厂商 SBI 缓存同步） |
| 根文件系统 | virtio-blk + ext4 | 内嵌 ext2 ramdisk | 已实现，BusyBox 动态加载仍有板级问题 |

## 五、参考

- StarryOS 上游：https://github.com/Starry-OS/StarryOS
- 阶段二的启动链参考：`docs/boot-chain.md`
- S31 内存布局：`docs/memory-map.md`
