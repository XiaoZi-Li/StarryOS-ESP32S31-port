# 板级改动归档（ESP32-S31）

这些文件归档了实验 08 到实验 10 在 WSL 构建树里相对上游 crate 的改动，按原路径存放，
方便逐个覆盖到对应的 crate 源码上复现。

| 目录 | 上游版本 | 改动 |
|---|---|---|
| `axcpu/` | 0.3.0-preview.8 | `scause` 只按 bit31 判定中断，高位 CLIC level/状态位忽略；异常用低 12 位解码；用户态同一逻辑 |
| `axruntime/` | 0.3.0-preview.2 | 初始化分配器前清零所有 FREE 段；选**最大**空闲段初始化，其余段失败只告警 |
| `axdriver/` | 0.3.0-preview.2 | `default = []`（板上不要 PCI）；ramdisk 从 `ROOTFS_PADDR/ROOTFS_SIZE` 的 PSRAM 镜像建立 |
| `axfs-ng/` | 0.3.0-preview.2 | ext4 `read_dir` 跳过 `ino == 0` 的空目录项 |
| `axplat-esp32s31/` | 本仓库平台包 | `console.rs`：TX 走 OpenSBI DBCN，RX 仍用 UART 中断 + 环形缓冲（S31 上轮询 TX FIFO 状态位会永久“满”） |
| `page_table_multiarch/` | 0.3.0-preview.2 | Sv32 `copy_from` 深拷贝内核 L2 页表（地址空间不共享）；`drop` 只释放 1 页根表（Sv32 根表 4 KB，不是 ARMv7 的 16 KB） |
| `kernel/` | StarryOS `2e075ac` | `s31_icache_sync`（厂商 SBI 0x09000612 func 4）、可执行页缺页后按页同步 I-cache、`esp32s31` feature 裁剪、`-C link-arg`；pseudofs inode 改用原子计数器（修 `ps` 的 slab panic） |
| `starryos/` | 同上 | `esp32s31` feature、板级 `init-board.sh`、链接平台包 |
| `axnet-ng/` | 0.3.0-preview.2 | 有线网卡注入、直连路由、按需监听表、收包唤醒与 TCP 锁顺序 |
| `axtask/` | 0.3.0-preview.2 | 跨核轮询与取消定时器，锁外执行唤醒 |

平台包本身在 [`../axplat-esp32s31`](../axplat-esp32s31)。

## 覆盖方式

阶段三推荐在板端仓库运行 `STAGE3=1 bash tools/apply_port.sh`，按顺序应用基础和
增量补丁。板端 `tools/sync_repo.sh` 从 WSL 构建树同时更新两仓库的源码归档。
网络版根盘、双核固件和实测结果见 [实验 10](../../experiment-10-smp-hart0.md)。

1. 按仓库根 `Cargo.toml` 的 `[patch.crates-io]` 把 `axdriver`、`axruntime`、
   `axfs-ng`、`axcpu` 指向本地 crate 副本；
2. 用本目录的对应文件覆盖这些副本的源文件；
3. 把 `kernel/` 与 `starryos/` 的文件覆盖到 StarryOS 工作区；
4. 按 [`../../tools/build_board.sh`](../../tools/build_board.sh) 构建。

详细启动链、载荷格式、踩坑与真机日志见
[`../../experiment-08-board-bringup.md`](../../experiment-08-board-bringup.md)。
