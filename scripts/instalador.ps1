# Monta o instalador do app (Inno Setup 6).
#
# Uso, na raiz do repositório:  powershell -ExecutionPolicy Bypass -File scripts\instalador.ps1
#
# Antes: instale o Inno Setup 6 e ponha o instalador oficial do PawnIO, sem
# modificação, em instalador\terceiros\PawnIO_setup.exe
# (https://github.com/namazso/PawnIO.Setup/releases).

$ErrorActionPreference = "Stop"
$raiz = Split-Path -Parent $PSScriptRoot
Set-Location $raiz

# Versão 2.2.0 do PawnIO_setup.exe. Ao trocar de versão, troque o resumo.
$pawnioSha256 = "1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032"
$pawnio = Join-Path $raiz "instalador\terceiros\PawnIO_setup.exe"
if (-not (Test-Path $pawnio)) { throw "Falta $pawnio" }
if ((Get-FileHash $pawnio -Algorithm SHA256).Hash -ne $pawnioSha256) { throw "PawnIO_setup.exe não é o arquivo esperado (SHA-256 diferente)" }

$iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 não encontrado (ISCC.exe)" }

& (Join-Path $PSScriptRoot "pacote.ps1")
if ($LASTEXITCODE -ne 0) { throw "pacote.ps1 falhou" }

$versao = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
& $iscc "/DVersao=$versao" "instalador\chione-p3.iss"
if ($LASTEXITCODE -ne 0) { throw "ISCC falhou" }

$saida = Join-Path $raiz "dist\ChioneP3Display-$versao-instalador.exe"
Write-Host ("Instalador: $saida ({0:N1} MB)" -f ((Get-Item $saida).Length / 1MB))
Write-Host ("SHA-256: " + (Get-FileHash $saida -Algorithm SHA256).Hash)
