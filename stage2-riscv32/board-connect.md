# 串口连接板子（StarryOS）

> **阶段三双核网络版**支持 USB-UART 与有线 SSH 公钥登录。请使用
> [阶段三复测手册](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/blob/main/docs/stage3-retest.html)
> （下载原始文件后打开）。本页下方保留阶段二的单核记录，`serial_board.ps1`
> 用于监听输出，手动输入命令请用 PuTTY 等交互串口终端。

## 硬件连接

- 用 USB-C 线接板子的 **UART Type-C** 口（板子上标 UART 的那个，CP210x/CH9102X）
- Windows 设备管理器里通常是 `COM10`（以实际为准）
- 参数：**115200 8N1**，无流控

## 一键连接并复位

仓库自带 PowerShell 脚本：

```powershell
powershell -ExecutionPolicy Bypass -File `
  e:\Study\Study\Code\Rust\OPEN_SOURCE_OS_TRAINING_CAMP\starryos-esp32s31-port\stage2-riscv32\tools\serial_board.ps1 -Reset
```

`-Reset` 会通过 RTS 复位板子，从 ESP-ROM 开始打印完整启动日志；不加 `-Reset` 只连当前输出。
按 `Ctrl+C` 退出。

保存日志：

```powershell
... serial_board.ps1 -Reset -Log .\board-boot.log
```

## 你会看到什么

```
ESP-ROM:esp32s31-20251218
...
OpenSBI v1.0.0-rc3
Platform Name : ESP32-S31
Domain0 Next Address : 0x50000000
...
====================================================
  StarryOS on ESP32-S31  (riscv32 / Sv32)
  port bring-up OK: loader -> OpenSBI -> S-mode
  PSRAM 16 MB | UART0 115200 | CLIC timer 320 MHz
  type: serial console (SSH not enabled yet)
====================================================
Welcome to Starry OS on ESP32-S31 (riscv32, single hart)!
[s31-led] heartbeat 0: rgb=(255,0,0)
...
/ # /hello
HELLO-FROM-S31-USERSPACE
/ # uname -a
Linux starry 10.0.0 10.0.0 riscv32 GNU/Linux
```

已归档的完整日志：
[`logs/board-boot-20261210.log`](logs/board-boot-20261210.log)、
[`logs/board-shell-20261210.log`](logs/board-shell-20261210.log)（含 `ps` / `free` 等命令）、
[`logs/board-rgb-heartbeat-20261210.log`](logs/board-rgb-heartbeat-20261210.log)
（25 秒 49 次 RGB 心跳，颜色循环正常）。

## 阶段二为何只使用串口

StarryOS 当前是阶段二的最小系统：

- 没有网络设备驱动（S31 的 Wi-Fi 固件在 hart 0，以太网驱动也未移植）；
- 没有启用 `net-ng` 协议栈，也没有 sshd。

所以现在的“登录”方式是串口控制台，但 **BusyBox shell 已可用**：
可以 fork/exec 板上的动态 applet，`uname`、`ls`、`cat`、`ps`、`free` 都正常。
要恢复原厂 Linux 的 SSH，可以整片写回备份：

```
esptool --chip esp32s31 -p COM10 -b 921600 write-flash 0x0 `
  E:\ESP\personal_demo\s31\backup\s31_linux_rc3_full_20261210.bin
```

恢复后仍是原来的 `ssh root@esp32s31.local`（或 `192.168.110.172`）。

## 后续做 SSH 的路径

1. 修掉 BusyBox 动态 shell 的 VFS inode 问题，先让 shell 跑起来；
2. 在 `esp32s31` 板级 feature 打开 `net-ng`，接 Wi-Fi（ESP-Hosted 共享内存）或 coreboard1 的以太网；
3. 移植 dropbear（或轻量 SSH server）到 musl/BusyBox 根文件系统；
4. 启动时打印欢迎横幅（现在串口已经有），SSH 登录后再输出一份。
