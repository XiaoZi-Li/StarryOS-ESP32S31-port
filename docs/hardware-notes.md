# 硬件与网络实测记录

> 全部为本机 + 本板实测，不是查资料抄的。

## 开发板

| 项 | 值 |
|---|---|
| 型号 | ESP32-S31-Function-CoreBoard-1 |
| 模组 | ESP32-S31-WROOM-3-N16R16V |
| Flash | 16 MB，QIO 80 MHz |
| PSRAM | 16 MB 八线，250 MHz |
| CPU | 双核 RV32 @ 320 MHz，rv32imafc + Zba/Zbb/Zbs + Zc* |
| MMU | Sv32 |
| 串口芯片 | CP210x（部分板子是 CH9102X） |
| USB | UART Type-C（COM10）+ 原生 USB/JTAG Type-C |

## 串口与烧录

- 端口：`COM10`，115200 8N1
- 烧录：同一根线，esptool 5.7.0，921600 波特率
- 921600 实测稳定；1.5 Mbps 读整片时在 60.9% 出现 `Corrupt data, expected 0x1000 bytes but received 0xfc1`，不要贪快
- 进入下载模式：一般 esptool 自动复位；不行就按住 BOOT 再点 RESET

## 网络

### Wi-Fi

- 芯片只支持 **2.4 GHz**。SSID `Zhijia-5G` 扫不到，2.4G 的同名网络 `Zhijia` 可以
- 实测连接：BSSID `70:85:6c:77:a4:b0`，信道 2447 MHz，WPA2-PSK / CCMP，信号 -40 dBm
- DHCP 拿到 `192.168.110.172/24`（会变）
- mDNS 主机名：`esp32s31.local`，Windows 上 `Resolve-DnsName` 可解析，`ssh` 可直接用主机名
- 配置文件：`/etc/wpa_supplicant.conf`，改完 `/etc/init.d/S40wifi restart`

### 以太网

`esp32s31` 默认构建**没有 eth0**，插网线不通。需要千兆网口要换 `coreboard1` 构建（rootfs 必须放 U 盘）。

### SSH

- 服务端：Dropbear，仅允许密钥登录，不认密码
- 配置：把公钥写入 `/root/.ssh/authorized_keys`，权限 600
- 连接：`ssh root@esp32s31.local` 或 `ssh root@192.168.110.172`
- 注意：板子重装固件会重新生成主机密钥，需要 `ssh-keygen -R esp32s31.local`

## 板载外设（Linux 下）

| 外设 | 状态 | 备注 |
|---|---|---|
| RGB LED（WS2812，GPIO60） | 不工作 | esp32s31 构建没有驱动，灯珠保持上一次颜色（锁存型，断电才清） |
| 以太网 PHY（YT8531，RGMII） | 不工作 | 同上，构建没启用 |
| USB Host | 不工作 | esp32s31 构建没启用 DWC2 |
| I2C | 禁用示例 | `esp32s31.dts` 里有示例总线 |
| GPIO | 可用 | `pinctrl`、`gpioinfo`、`gpioget`、`gpioset`、`gpiomon` |
| Wi-Fi / 蓝牙 / 802.15.4 | 可用 | 固件跑在 hart 0 |

## 烧录与回退

- 当前固件：annoyedmilk v1.0.0-rc3，esp32s31 构建
- 回退备份：`E:\ESP\personal_demo\s31\backup\s31_full_flash_20261209.bin`（16 MB 整片）
  - 内容：模块化 eth_rgb 固件（RGB 常亮绿，固定 IP 192.168.1.77）
  - SHA256：`50CA8A1ADC27F93EABCF520FB5B08E6B632A9CFA34ECC17132BCDF7A3F0CD716`
- 脚本：`stage1-linux/scripts/flash.ps1`

## ESP-IDF 环境（阶段一前半段用）

- 版本：v6.1.1（v5.5.6 没有 s31 芯片定义）
- 激活：`. 'C:\Espressif\tools\Microsoft.v6.1.1.PowerShell_profile.ps1'`
- 自带 esptool 5.7.0
- 之前用 eth_rgb 工程验证过：以太网 RGMII + YT8531 PHY、WS2812、HTTP 服务、UDP 广播，详见现场纪要 `E:\ESP\personal_demo\s31\DEV_LOG.md`
