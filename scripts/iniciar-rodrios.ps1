<#
  Inicia RodriOS Center (core en Rust).

  Uso:
    .\scripts\iniciar-rodrios.ps1              # puerto 8790 (por defecto)
    .\scripts\iniciar-rodrios.ps1 -Port 8791   # otro puerto
    .\scripts\iniciar-rodrios.ps1 -Release     # compilación optimizada (más rápida, tarda más en compilar)
    .\scripts\iniciar-rodrios.ps1 -Browser     # abrir en el navegador en vez del programa de escritorio
    .\scripts\iniciar-rodrios.ps1 -NoBrowser   # no abrir nada
#>
param(
    [int]$Port = 8790,
    [switch]$Release,
    [switch]$Browser,
    [switch]$NoBrowser
)

$ErrorActionPreference = 'Stop'
$core = Join-Path $PSScriptRoot '..\apps\center\core' | Resolve-Path

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host 'No se encontró cargo. Instala Rust desde https://rustup.rs y vuelve a intentarlo.' -ForegroundColor Red
    exit 1
}

# Avisar si el puerto ya está ocupado (p. ej. por otra app).
$busy = Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue
if ($busy) {
    # Si es RodriOS que ya está encendido, basta con abrir la ventana.
    $alive = $false
    try { $alive = (Invoke-RestMethod "http://127.0.0.1:$Port/api/health" -TimeoutSec 3).service -eq 'rodrios-center-core' } catch {}
    if ($alive) {
        $exe = Join-Path $PSScriptRoot '..\apps\center\desktop\target\release\rodrios-desktop.exe'
        if ($Browser -or -not (Test-Path $exe)) { Start-Process "http://localhost:$Port/app/" }
        elseif (-not (Get-Process rodrios-desktop -ErrorAction SilentlyContinue)) { $env:RODRIOS_PORT = "$Port"; Start-Process (Resolve-Path $exe).Path }
        Write-Host 'RodriOS ya estaba encendido.' -ForegroundColor Green
        exit 0
    }
    $procs = ($busy | ForEach-Object { (Get-Process -Id $_.OwningProcess -ErrorAction SilentlyContinue).ProcessName } | Sort-Object -Unique) -join ', '
    Write-Host "El puerto $Port ya está en uso por: $procs" -ForegroundColor Yellow
    Write-Host "Usa otro puerto, por ejemplo:  .\scripts\iniciar-rodrios.ps1 -Port $($Port + 1)" -ForegroundColor Yellow
    exit 1
}

$env:RODRIOS_PORT = "$Port"
Write-Host ''
Write-Host "  RodriOS Center" -ForegroundColor Cyan
Write-Host "  PC:          se abre en la ventana de RodriOS (espera unos segundos)"
Write-Host "  Móvil:       escanea el QR que aparece en la UI (misma Wi-Fi)"
Write-Host "  Detener:     botón 'Apagar servidor' en la UI, o Ctrl + C"
Write-Host ''

# Programa de escritorio (ventana propia con WhatsApp y Telegram). Si no compila, se usa el navegador.
$app = ''
if (-not $NoBrowser -and -not $Browser) {
    Push-Location (Join-Path $PSScriptRoot '..\apps\center\desktop')
    try {
        Write-Host '  Preparando la ventana (la primera vez tarda varios minutos)...'
        cargo build --release
        if ($LASTEXITCODE -eq 0) { $app = (Resolve-Path 'target\release\rodrios-desktop.exe').Path }
    } finally { Pop-Location }
}

if (-not $NoBrowser) {
    # Abrir la ventana (o el navegador) cuando el core responda.
    Start-Job -ArgumentList $Port, $app -ScriptBlock {
        param($p, $app)
        for ($i = 0; $i -lt 1200; $i++) {
            try {
                # 127.0.0.1 y no localhost: este resuelve primero a IPv6 y agota la espera.
                Invoke-WebRequest "http://127.0.0.1:$p/api/health" -UseBasicParsing -TimeoutSec 1 | Out-Null
                if ($app) { $env:RODRIOS_PORT = "$p"; Start-Process $app } else { Start-Process "http://localhost:$p/app/" }
                break
            } catch { Start-Sleep -Milliseconds 500 }
        }
    } | Out-Null
}

Push-Location $core
try {
    if ($Release) { cargo run --release } else { cargo run }
} finally {
    Pop-Location
}
