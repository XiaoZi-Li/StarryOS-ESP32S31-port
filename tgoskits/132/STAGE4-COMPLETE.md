# Stage 4 complete handoff

The complete Stage 4 evidence is split across the two personal archive
repositories so reviewers can reproduce both the board tools and the porting
history.

- Board tools, 132 test scripts, audio design, speaker retest and the local
  space-key voice page are in the `stage4-complete-132` branch of
  [StarryOS-ESP32S31](https://github.com/XiaoZi-Li/StarryOS-ESP32S31).
- The end-to-end acceptance order is [`stage4/REPRODUCE-COMPLETE.md`](https://github.com/XiaoZi-Li/StarryOS-ESP32S31/blob/stage4-complete-132/stage4/REPRODUCE-COMPLETE.md).
- The same package includes a configuration panel for serial port, ASR path,
  local Python environment, VAD, TTS level and OpenAI-compatible model endpoints.
  API keys stay in the user's local configuration file and are not committed.
- This repository keeps the porting history, source snapshots and the 132
  comparison at [`tgoskits/132`](.).
- The upstream code slice is [PR #3554](https://github.com/rcore-os/tgoskits/pull/3554).
  It intentionally excludes the full RV32 foundation and the local model
  gateway, which remain separately reproducible materials.

## Validated boundary

StarryOS 132 and same-board Linux completed five rounds of capture, playback
and digital loopback with 76,000 compared samples and zero mismatches. The
connected J9 speaker produced the confirmed tone path. The local web page uses
the board microphone and speaker while SenseVoice, Qwen3.5 and Chinese TTS run
on the directly connected PC.


## USB Host / UVC 试验补充

阶段四归档现在还包含独立的 USB/UVC 试验镜像记录。USB OTG HS 根端口已在实板达到 High-Speed，UVC 已通过 RV32 构建并进入镜像。摄像头描述符和视频帧需要把设备直接插在开发板 USB Type-A 后再验收。详情见 [USB/UVC 试验交接](USB-HOST-UVC-TRIAL-20261227.md)。
