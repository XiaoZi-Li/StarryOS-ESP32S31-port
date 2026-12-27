# StarryOS ESP32-S31 基线边界

本文件用于防止历史 StarryOS 基线和当前 tgoskits 基线混用。两套基线的源码树、loader、分区布局、rootfs、manifest 地址和复现脚本都要分开处理。

## 历史 StarryOS / 原厂基线

这条路线包含训练营早期 StarryOS、原厂 Linux 提取的 BusyBox/musl、`v0.1.1-bringup`、阶段二单核镜像和阶段三早期补丁。

- 复现入口是旧版 `REPRODUCE.md`、`prebuilt/`、`patches/esp32s31-port.patch` 或原厂 Linux 提取脚本
- 常见旧布局使用 `0x210000` Linux payload、`0x60fff4` manifest 和 `0x610000` rootfs 起点
- 旧版 `tools/flash_starry.ps1` 只适用于它记录的 payload 和 loader
- 旧版验收记录中的 COM10、旧 IP、旧快照和旧分区表不能直接代入当前 tgoskits 版本

## 当前 tgoskits 基线

这条路线从 tgoskits 的 RV32 适配和 128/132 实板版本开始，包含 HTTP、SSH、网络根盘、ES8311 音频、阶段四复现工具和当前 USB/UVC 试验。

- 复现入口是 `patches/tgoskits/`、`stage4/`、`tgoskits/128`、`tgoskits/132` 和 `stage4-complete-132` 分支
- 当前 132 和 USB/UVC 试验沿用 132 的完整 loader、分区表和 11 MiB payload 窗口
- 当前板级切换统一使用 `E:\ESP\S31\s31.cmd` 的完整 16 MiB 快照流程
- 当前阶段四回退点是 `0c1bd5ced9d9ace5`，USB/UVC 试验快照是 `0a4a55651a827a25`
- PR #3554 只属于上游 ES8311 最小核心，不等于整个 tgoskits 基线，也不包含 USB、UVC、Wi-Fi、蓝牙或语音助手

## 复现选择规则

| 目标 | 应使用的入口 | 不要混用 |
|---|---|---|
| 历史单核 StarryOS | 旧版 `prebuilt/`、旧版 `REPRODUCE.md` | tgoskits 132 rootfs、USB/UVC 试验快照 |
| tgoskits 128/132 | `patches/tgoskits/`、`stage4/`、`tgoskits/132` | 历史 `v0.1.1-bringup` payload |
| USB/UVC 试验 | `Switch.cmd` 第 7 项或 `s31.cmd restore 0a4a55651a827a25` | 旧版 `flash_starry.ps1` 单段刷写 |
| StarryOS 132 回退 | `Switch.cmd` 第 8 项或 `s31.cmd restore 0c1bd5ced9d9ace5` | Linux、FreeRTOS 或旧 StarryOS manifest |

发现基线不明时，先运行对应仓库的只读校验和 `s31.cmd probe`，不要直接写 Flash。完整切换必须保存当前整片快照并通过全片校验。
