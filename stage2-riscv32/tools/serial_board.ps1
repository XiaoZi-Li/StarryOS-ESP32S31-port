<#
.SYNOPSIS
    连接 ESP32-S31 板子的 StarryOS 串口控制台。

.DESCRIPTION
    以 115200 8N1 打开 COM 口，实时打印；-Reset 通过 RTS 复位板子，
    从 ESP-ROM 开始采集完整启动日志；-Log 同时写入文件。

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\serial_board.ps1 -Reset
    powershell -ExecutionPolicy Bypass -File .\serial_board.ps1 -Reset -Log .\board-boot.log
#>
param(
    [string]$Port = "COM10",
    [int]$Baud = 115200,
    [string]$Log = "",
    [switch]$Reset
)

$serial = New-Object System.IO.Ports.SerialPort($Port, $Baud, 'None', 8, 'One')
$serial.ReadTimeout = 500
try {
    $serial.Open()
} catch {
    Write-Error "无法打开 $Port：$($_.Exception.Message)。请确认串口没被其他终端占用。"
    exit 1
}

Write-Host "已连接 $Port @ $Baud 8N1，Ctrl+C 退出" -ForegroundColor Green

if ($Reset) {
    # CP210x/CH9102X: RTS -> EN(reset), DTR -> BOOT。保持 DTR 低，拉 RTS 再释放。
    $serial.DtrEnable = $false
    $serial.RtsEnable = $true
    Start-Sleep -Milliseconds 200
    $serial.RtsEnable = $false
    Write-Host "已复位板子" -ForegroundColor Yellow
}

$writer = $null
if ($Log) {
    $writer = New-Object System.IO.StreamWriter($Log, $false, [Text.Encoding]::UTF8)
    $writer.AutoFlush = $true
    Write-Host "日志写入 $Log" -ForegroundColor Yellow
}

try {
    while ($true) {
        $chunk = $serial.ReadExisting()
        if ($chunk.Length -gt 0) {
            Write-Host -NoNewline $chunk
            if ($writer) { $writer.Write($chunk) }
        } else {
            Start-Sleep -Milliseconds 50
        }
    }
} finally {
    if ($writer) { $writer.Close() }
    $serial.Close()
}
