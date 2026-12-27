# ESP32-S31 USB Host / UVC 试验交接

## 现场身份

- 开发板为 ESP32-S31-Function-CoreBoard-1
- 串口为 COM6，Flash 16 MiB，PSRAM 16 MiB
- 记录日期为 2026-12-27
- 原 StarryOS 132 回退点为 `0c1bd5ced9d9ace5c24527df9a12fd7c0f8fe6e25059a72f997616190c516d19`
- 当前 USB/UVC 试验快照为 `0a4a55651a827a250aa85759026e18bb7131d42701279405b9c6c07d04355c3a`

试验快照沿用 132 的 loader、分区表和 rootfs，只替换 Linux payload 和末尾清单，因此可以用统一的整片恢复工具回退。试验 payload 长度为 5,435,716 字节，CRC32 为 `0x7f101d6d`。

## 已集成的功能

试验分支为 [`feat/esp32s31-wireless-usb-trial`](https://github.com/XiaoZi-Li/tgoskits/tree/feat/esp32s31-wireless-usb-trial)，最新提交为 [`91a5a6ba67`](https://github.com/XiaoZi-Li/tgoskits/commit/91a5a6ba67886790906082ff14d3979584eb1d3f)。镜像打开了以下 feature。

- ESP32-S31 USB OTG HS DWC2 Host
- CLIC 输入 36 和中断矩阵 source 99 的板级路由
- ESP32-S31 UTMI 时钟、PHY reset、Host 下拉电阻初始化
- UVC、`media-uvc`、`ax-media` 和 `/dev/videoX` 路径
- RV32 `AtomicI64` 通过 `ax-atomic` portable fallback 兼容
- ESP-Hosted Wi-Fi、HCI 和蓝牙代码仍保留在试验分支

## 实板证据

启动日志已确认以下 USB Host 状态。

```text
usbfs: discovered 1 USB host(s)
dwc2: root port scan connected=true enabled=false speed=Full
dwc2: root port reset connected=true enabled=true speed=High
```

日志文件为 `logs/usb-host-trial-20261226.log` 和 `logs/usb-uvc-trial-20261226.log`。UVC feature 已通过 RV32 目标构建并刷入实板，但当前日志还没有出现摄像头设备描述符或视频帧。Windows 当前看到的 `USB2.0 HD UVC WebCam` 父设备位于 PC USB 总线，不能作为板载 USB Type-A 枚举证据。摄像头实测时应直接插在开发板 USB 2.0 Type-A 口。

## 无线边界

Wi-Fi 和蓝牙驱动可以编译，但实板日志仍为 `InvalidMagic` 和 `HCI shared block not ready`。ESP-Hosted 需要无线协处理器端发布共享内存固件信息，当前 StarryOS 与 ESP32-S31 射频硬件在同一颗芯片上，尚未完成原生 S31 射频栈移植。因此本试验镜像不宣称 Wi-Fi 或蓝牙已经可用。

## 切换和回退

- `Switch.cmd` 菜单第 7 项切换 USB/UVC 试验镜像，确认词为 `wireless-usb`
- `Switch.cmd` 菜单第 8 项恢复 StarryOS 132 音频回退点，确认词为 `starryos-132`
- 命令行回退使用 `E:\ESP\S31\s31.cmd restore 0c1bd5ced9d9ace5 --write`

切换前应保持 USB 数据线连接，工具会保存当前整片快照并完成 16 MiB 全片校验。不要只写单独的 kernel 或 manifest。

## PR #3554 状态

PR [#3554](https://github.com/rcore-os/tgoskits/pull/3554) 仍是独立的 ES8311 最小核心提交。当前 head 为 `df2f4c833ef5`，PR 仍为 OPEN / BLOCKED。静态检查成功，但 Workspace Clippy 和 std tests 最近一次被取消，AxVisor 板卡失败属于基础设施 selector 问题。USB、UVC、Wi-Fi、蓝牙和板级绑定不属于该 PR 的范围。
