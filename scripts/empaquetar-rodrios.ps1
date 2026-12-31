<#
  Crea la versión empaquetada de RodriOS: una carpeta pequeña que funciona sin el
  código ni las herramientas de Rust. Se abre con doble clic en RodriOS.exe.

  Uso:
    .\scripts\empaquetar-rodrios.ps1                    # crea o actualiza C:\RodriOS-app
    .\scripts\empaquetar-rodrios.ps1 -Destino D:\RodriOS
    .\scripts\empaquetar-rodrios.ps1 -AccesoDirecto     # además apunta el icono del escritorio al paquete
    .\scripts\empaquetar-rodrios.ps1 -Limpiar           # además borra las carpetas de compilación (target)

  Los datos (PIN, dispositivos, proyectos, tareas) se copian al paquete solo la primera
  vez; las siguientes se conservan los que ya tenga.
#>
param(
    [string]$Destino = 'C:\RodriOS-app',
    [switch]$AccesoDirecto,
    [switch]$Limpiar
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$core = Join-Path $root 'apps\center\core'
$desktop = Join-Path $root 'apps\center\desktop'

if (Get-Process rodrios-center-core, rodrios-desktop, RodriOS -ErrorAction SilentlyContinue) {
    Write-Host 'RodriOS está abierto. Pulsa "Apagar servidor", cierra la ventana y vuelve a intentarlo.' -ForegroundColor Yellow
    exit 1
}

foreach ($project in $core, $desktop) {
    Push-Location $project
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw "No compiló: $project" }
    } finally { Pop-Location }
}

New-Item -ItemType Directory -Force $Destino | Out-Null
Copy-Item (Join-Path $core 'target\release\rodrios-center-core.exe') $Destino -Force
Copy-Item (Join-Path $desktop 'target\release\rodrios-desktop.exe') (Join-Path $Destino 'RodriOS.exe') -Force
Copy-Item (Join-Path $PSScriptRoot 'rodrios.ico') $Destino -Force

$data = Join-Path $core '.rodrios-data'
if ((Test-Path $data) -and -not (Test-Path (Join-Path $Destino '.rodrios-data'))) {
    Copy-Item $data $Destino -Recurse
}

if ($AccesoDirecto) {
    $link = Join-Path ([Environment]::GetFolderPath('Desktop')) 'RodriOS.lnk'
    $shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut($link)
    $shortcut.TargetPath = Join-Path $Destino 'RodriOS.exe'
    $shortcut.Arguments = ''
    $shortcut.WorkingDirectory = $Destino
    $shortcut.IconLocation = (Join-Path $Destino 'rodrios.ico') + ',0'
    $shortcut.WindowStyle = 1
    $shortcut.Save()
    Write-Host "Acceso directo actualizado: $link"
}

if ($Limpiar) {
    foreach ($project in $core, $desktop) {
        Push-Location $project
        try { cargo clean } finally { Pop-Location }
    }
}

Write-Host "Paquete listo en $Destino" -ForegroundColor Green
