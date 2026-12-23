# 117 的板上复测 · 2026-12-23

本次沿用 CoreBoard-1 的双 hart OpenSBI v1.9、11 MiB 加载窗口和 2044 KiB ext2 根盘。实板通过串口烧录后回读清单，CRC32 为 `0x3E38E8A6`。首次运行的是 117 原始构建。以下均为该版本实测，网络接入实验单独记录。

## 串口和进程

| 运行方式 | 核对内容 | 结果 |
|---|---|---|
| 15 条命令 | `ps`、`uname -a`、`ls /`、`ls /bin`、`free`、内存、定时、管道、重定向、后台等待及提示符 | 12 次退出码 0，`status=0`、`bg=0` |
| 24 组交替执行 | 每次 `smp_stress 1` 后交替执行 `ps` 或 `ls /` | 24 次 PASS，72 次退出码 0 |
| 4 次独立复位 | 每次执行 `uname -a`、`ls /`、`ps`、`smp_stress 3`、10 次 `/bin/true`、末尾回显 | 每次均记录 17 次退出码 0，累计 40 次 true |
| 长压后复查 | `smp_stress 300` 后再次回显、列进程 | 302 次退出码 0，shell 可继续交互 |

116 交替试验在第 6 组出现非法指令，117 的这批样本未重现。位图同步和最后一次用户态返回前的处理见[源码](exec_cache.rs)。样本通过不足以排除所有并发映射或调度时序问题。

## 双核

```text
[smp] 300/300 cpu0_us=213597 cpu01_us=137040 atomic=8192 locked=256
[smp] PASS rounds=300 serial_ms=64264 parallel_ms=40804 speedup=1.57x checksum=20c29d34
SMP_RC=0
```

同一程序先在 CPU 0 串行计算两份工作，再将一份发给固定在 CPU 1 的线程。计时包含计算和会合，创建、销毁和同步计数不计入这两段时间。每轮还比较两份计算结果、原子总数、加锁总数和超时。源码见[压力程序](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/blob/main/tools/smp_stress.c)。

## 和同板 Linux 对读

- [Linux 串口](../../stage1-linux/logs/linux-boot-20261209.log) 和[命令结果](../../stage1-linux/logs/linux-checks-20261209.log)来自 12 月 9 日，内核 7.3.7，架构 `riscv32`。见[启动链](../../docs/boot-chain.md)和[内存布局](../../docs/memory-map.md)。该固件实际使用专用 loader，串口中没有独立 U-Boot 阶段。
- 本次 `uname -a` 给出 `Linux starry 10.0.0 10.0.0 riscv32 GNU/Linux`。目标架构一致。Linux 的 `MemTotal` 为 11896 kB，117 为 5488 kB。两个系统的内核、根盘和统计口径不同。117 的 `MemFree` 为 2311 kB，`MemAvailable` 为 2855 kB。
- 117 的 `df -h` 虽退出为 0，但 proc 等虚拟文件系统出现 200.0T 的容量显示，不能用来判断实板容量。上述已有 Linux 记录只覆盖部分命令。新基线尚无 QEMU RV32 的完整用户态回归，也没有同一份测试脚本在两套系统上的逐项对照。
