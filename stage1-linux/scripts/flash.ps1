# ESP32-S31 烧录 / 备份 / 回退脚本
#
# 默认值都写在下面这一段，按需改，不用传参数。
# 用法：
#   .\flash.ps1 -Action backup    读回整片 16MB flash 存到备份目录
#   .\flash.ps1 -Action flash     擦除并烧录 Linux 镜像
#   .\flash.ps1 -Action restore   擦除并写回最新一份备份
#
# 注意：flash 和 restore 都会擦掉整片 flash，务必先确认备份存在。

param(
  [ValidateSet('backup', 'flash', 'restore')]
  [string]$Action = 'backup'
)

# ===== 按需修改的默认值 =====
$Port      = 'COM10'
$Baud      = 921600
$Python    = 'C:\Espressif\tools\python\v6.1.1\venv\Scripts\python.exe'
$BackupDir = 'E:\ESP\personal_demo\s31\backup'
$Image     = 'E:\ESP\personal_demo\s31\linux\images\annoyedmilk-v1.0.0-rc3\esp32s31-linux-v1.0.0-rc3-esp32s31-flash\flash.bin'
$FlashSize = 0x1000000   # 16 MB
# ============================

function Invoke-Esptool {
  param([string[]]$Arguments)
  & $Python -m esptool --chip esp32s31 -p $Port -b $Baud @Arguments
  if ($LASTEXITCODE -ne 0) { throw "esptool 失败，退出码 $LASTEXITCODE" }
}

if (-not (Test-Path $Python)) { throw "找不到 Python: $Python" }
if (-not (Test-Path $BackupDir)) { New-Item -ItemType Directory -Force $BackupDir | Out-Null }

switch ($Action) {
  'backup' {
    $stamp = Get-Date -Format 'yyyyMMdd_HHmmss'
    $out = Join-Path $BackupDir "s31_full_flash_$stamp.bin"
    Write-Host "读回整片 flash 到 $out" -ForegroundColor Cyan
    Invoke-Esptool @('read-flash', '0x0', ('0x{0:X}' -f $FlashSize), $out)
    $size = (Get-Item $out).Length
    $hash = (Get-FileHash $out -Algorithm SHA256).Hash
    Write-Host ("完成：{0} 字节" -f $size) -ForegroundColor Green
    Write-Host ("SHA256：{0}" -f $hash) -ForegroundColor Green
  }

  'flash' {
    if (-not (Test-Path $Image)) { throw "找不到镜像: $Image" }
    Write-Host "擦除整片 flash..." -ForegroundColor Yellow
    Invoke-Esptool @('erase-flash')
    Write-Host "写入 $Image" -ForegroundColor Cyan
    Invoke-Esptool @('write-flash', '0x0', $Image)
    Write-Host "烧录完成，串口 115200 按 RESET 看启动日志" -ForegroundColor Green
  }

  'restore' {
    $bak = Get-ChildItem $BackupDir -Filter 's31_full_flash_*.bin' |
           Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if (-not $bak) { throw "备份目录里没有 s31_full_flash_*.bin" }
    Write-Host ("写回备份：{0} ({1} 字节)" -f $bak.FullName, $bak.Length) -ForegroundColor Yellow
    Invoke-Esptool @('erase-flash')
    Invoke-Esptool @('write-flash', '--flash-mode', 'dio', '--flash-freq', '80m', '--flash-size', '16MB', '0x0', $bak.FullName)
    Write-Host "回退完成" -ForegroundColor Green
  }
}
