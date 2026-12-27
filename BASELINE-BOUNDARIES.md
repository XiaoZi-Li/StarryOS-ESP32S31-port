# main 分支的基线边界

`main` 分支保留历史开发记录和较早的 tgoskits 网络实验。它不代表当前阶段四 132 或 USB/UVC 试验镜像。

## 历史路线

- `prebuilt/`、`v0.1.1-bringup`、阶段一到阶段二的原厂 Linux / StarryOS 记录属于历史路线
- `tools/flash_starry.ps1`、旧 rootfs、旧 manifest 地址和旧 payload 只按对应文档使用
- 旧路线常见 rootfs 起点为 `0x610000`，manifest 位于旧分区末端

## tgoskits 记录

- `patches/tgoskits/`、`tgoskits/116`、`tgoskits/117`、`tgoskits/120`、`tgoskits/125`、`tgoskits/128` 是 tgoskits 适配过程的历史记录
- 这些记录不等于阶段四 132 完整交接
- 阶段四 132、USB/UVC 试验和当前回退点只在 `stage4-complete-132` 分支维护

## 使用规则

不要把 `prebuilt` 或旧 `flash_starry.ps1` 与 tgoskits 132/USB/UVC payload 混用。需要当前完整复现时切换到 `stage4-complete-132`，并阅读该分支的 `BASELINE-BOUNDARIES` 文档。
