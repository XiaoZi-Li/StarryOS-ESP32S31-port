# ESP32-S31 移植记录 · 2026-12-23

[117 的实板记录](117/board.md)包括 15 条 shell 命令、交替执行、复位和 300 轮双核测试。116 发生过的非法指令在本轮样本中未重现。

推荐从[最新实板验收](128/README.md)和[内存回收对照](125/README.md)开始。详细故障定位和复现方法按版本保留。

| 版本 | 已有证据 | 适用场景 |
|---|---|---|
| [128](128/README.md) | 自动双服务、30 项基础用例、300 轮双核 | 最新复现与展示 |
| [121 至 125](125/README.md) | 双服务启动、换页计数、管道内存回溯 | 低内存问题定位 |
| 116 | 实板进入 BusyBox，串口、定时唤醒和子进程退出复测通过 | 复现 shell，作为压测对照 |
| 117 | 300 轮双核通过，加速 1.57 倍 | 复现指令缓存同步和多线程计算 |
| [119、120](120/README.md) | 119 接通千兆 MAC、DMA、IRQ、ICMP 和双核压测，120 调整 TCP 内存 | 复现网络移植 |

[板级仓库](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/tree/main/patches/tgoskits) 提供从固定上游提交从基础移植到 128 的补丁。
本目录按版本保留关键源文件快照，与补丁还原后的相应文件逐字节一致。

## 为什么外部命令输出了，shell 却没有回来

108 的退出日志停在 `E4g exit: shm cleared`。109 能继续打印
`E4h exit: mm owner retired`，并处理下一条命令。两个标记之间包含 `retire_mm_owner()`。

Sv32 的用户空间和内核映射共用根页表。退出时，仍持有旧地址空间的 CPU 需要先切回自己的内核根页表。
修复在启动时按 CPU 保存内核根，在 `release_active_address_space` 中先安装该根、刷新本地 TLB，再释放 CPU 引用。
这样保留了原来的进程退出清理。对应实现位于 `os/arceos/modules/axruntime/src/thread/` 的
`bootstrap.rs` 和 `address_space.rs`。

115 又在无附加参数的 `ps` 上触发 `assertion failed: sp % 16 == 0`。
116 在 `os/StarryOS/kernel/src/mm/loader.rs` 中按 RV32 的实际宽度计算 `argc`、两组指针、终止项和辅助向量占用的字节数，
再安排填充，使进程入口栈按 16 字节对齐。

## 默认串口与双核定时

- **中断入口**。UART0 的矩阵源 9 路由到启动 hart 的 CLIC 输入 32。RV32 保存异常上下文后，在进入调度器前用 `sret` 恢复 CLIC 基础电平，保持 SIE 关闭。仅恢复中断使能位仍可能挡住同级中断。
- **[UART 接收](116/esp32s31.rs)**。先确认中断，再排空 FIFO。读满一批时才延后重新启用接收。实板日志显示 `HwIrq(32)`、`polling=false`，控制台交接早于副核启动。
- **[双核定时器](116/timer.rs)**。320 MHz 计数器低 32 位约每 13.4 秒回绕，保留 64 位时间。CPU 0 统一设置 SBI TIME 比较器。CLIC 16 负责普通 IPI，17 转发副核到期事件，18 请求重新编程。

## 116 的实板复测

ESP32-S31-Function-CoreBoard-1，双核，串口 115200 8N1，命令以 LF 结尾。每条命令核对输出、退出状态和后续提示符。

| 场景 | 实际结果 |
|---|---|
| 15 条 shell 命令 | `ps`、`ls`、管道、重定向、后台 `wait` 等完成，记录到 12 次退出码 0 |
| 8 次复位 | 每次均完成 6 条命令 |
| 空闲 32 秒 | 第一条输入得到响应，`sleep 3` 到期后能继续执行 |
| 连续派生进程 | 5 组各 10 次 `/bin/true` 后，仍能执行 `ps` 和读取内存信息 |
| `smp_stress 3` | 出现 `SIGILL`，`ip=0x19e4`，退出码 132 |
| 12 次交替压测 | 11 次成功，第 6 次出现 `SM5=132`，`ip=0x19e2`，`stval=0x2197` |

复现最后一行时，依次交替执行 `smp_stress 1` 和 `ps` 或 `ls /`。以下是便于手工复测的等价循环。

```sh
i=0
while [ "$i" -lt 12 ]; do
    smp_stress 1
    rc=$?
    echo "SM$i=$rc"
    if [ $((i % 2)) -eq 0 ]; then ps; else ls /; fi
    i=$((i + 1))
done
```

检查 `SM0` 到 `SM11` 是否齐全且均为 0，同时检查异常日志。116 在子进程失败后仍能回到 shell。

## 117 的指令缓存实验

`smp_stress` 的 ELF 入口偏移为 `0x9e2`，加上装载基址 `0x1000` 得到故障地址 `0x19e2`。
首条指令为 `0x00002197`。这促使我们检查动态链接器预读页面后，两核取指是否都能看到新内容。根因尚未确定。

117 在 `PageObject::prepare_executable_mapping` 发布可执行映射前同步页面。
[exec_cache.rs](117/exec_cache.rs) 通过物理页位图记录另一核待处理的页面。
`UserExecutionContext::enter` 完成最后一次调度检查后，再由当前核处理待同步页，覆盖任务迁移的情况。

两次实验采用相同的交替执行方式。若再出现异常，记录 CPU、PC、`stval`、映射及当次 ELF。
还要检查跨核迁移、并发映射和关中断期间的同步耗时。

## 快照位置

| 本目录 | 还原后相对于 tgoskits 根目录的路径 |
|---|---|
| [116/esp32s31.rs](116/esp32s31.rs) | `drivers/ax-driver/src/serial/esp32s31.rs` |
| [116/timer.rs](116/timer.rs) | `platforms/somehal/src/arch/riscv32/timer.rs` |
| [117/exec_cache.rs](117/exec_cache.rs) | `platforms/somehal/src/arch/riscv32/exec_cache.rs` |

源码来自 [rcore-os/tgoskits](https://github.com/rcore-os/tgoskits/tree/e6d8b09a1760546b62490251bef758a941602e5c) 的 ESP32-S31 移植工作，保留相应组件的许可。

## 132 阶段四音频与语音助手

[132 实板交接](132/README.md)记录 ES8311、I2S/GDMA、同板 Linux 对照、录放音五轮、数字回环、低内存并发和本地问答。设计材料见 [132/design.md](132/design.md)，统计见 [132/results.json](132/results.json)。
