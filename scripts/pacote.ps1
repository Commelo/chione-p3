# Monta a pasta do app pronta para rodar em outro PC e um .zip dela.
#
# Uso, na raiz do repositório:  powershell -ExecutionPolicy Bypass -File scripts\pacote.ps1
#
# O processo auxiliar de sensores vai com o runtime do .NET embutido, para
# quem usa não precisar instalar o .NET. O driver PawnIO não vai junto;
# quem o leva é o instalador (scripts\instalador.ps1).

$ErrorActionPreference = "Stop"
$raiz = Split-Path -Parent $PSScriptRoot
Set-Location $raiz

$versao = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$pasta = Join-Path $raiz "dist\ChioneP3"
$zip = Join-Path $raiz "dist\ChioneP3-$versao-portatil.zip"

Write-Host "Compilando o app..."
cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build falhou" }

if (Test-Path $pasta) { Remove-Item -Recurse -Force $pasta }
New-Item -ItemType Directory -Force $pasta | Out-Null

Write-Host "Publicando o processo auxiliar de sensores..."
dotnet publish sensorworker -c Release -r win-x64 --self-contained true `
    -p:PublishSingleFile=true -p:EnableCompressionInSingleFile=true `
    -o (Join-Path $pasta "sensorworker")
if ($LASTEXITCODE -ne 0) { throw "dotnet publish falhou" }

foreach ($exe in "chione-app.exe", "chione-settings.exe", "chionectl.exe") {
    Copy-Item (Join-Path $raiz "target\release\$exe") $pasta
}
Copy-Item LICENSE, README.md $pasta
New-Item -ItemType Directory -Force (Join-Path $pasta "licencas") | Out-Null
Copy-Item assets\fonts\OFL.txt (Join-Path $pasta "licencas\Outfit-OFL.txt")

# Os fundos vão ao lado do app; ele os copia para a pasta de dados na primeira vez.
Copy-Item -Recurse assets\fundos (Join-Path $pasta "fundos")
Copy-Item instalador\FUNDOS.md (Join-Path $pasta "licencas\FUNDOS.md")

# As bibliotecas Rust que entram nos executáveis, com a licença de cada uma.
Write-Host "Listando as licenças das bibliotecas..."
$linhas = foreach ($pacote in "chione-app", "chione-settings", "chionectl") {
    cargo tree -p $pacote -e normal --prefix none -f "{p}|{l}|{r}"
}
$bibliotecas = $linhas | Where-Object { $_ -and $_ -notmatch '^chione' } |
    ForEach-Object { ($_ -replace ' \(.*?\)', '') } | Sort-Object -Unique
$texto = @("# Bibliotecas de terceiros", "",
    "O processo auxiliar de sensores usa a LibreHardwareMonitorLib (MPL 2.0): https://github.com/LibreHardwareMonitor/LibreHardwareMonitor",
    "e leva o runtime do .NET (MIT): https://github.com/dotnet/runtime", "",
    "O instalador oferece instalar o driver PawnIO (GPL 2.0 ou posterior, com exceção para programas que só falam com o driver),",
    "com o instalador oficial, sem modificação. Código-fonte: https://github.com/namazso/PawnIO", "",
    "Bibliotecas Rust nos executáveis (nome e versão | licença | código-fonte):", "")
$texto += $bibliotecas
$texto | Set-Content -Encoding utf8 (Join-Path $pasta "licencas\TERCEIROS.md")

if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $pasta -DestinationPath $zip

$tamanho = "{0:N1} MB" -f ((Get-ChildItem -Recurse $pasta | Measure-Object Length -Sum).Sum / 1MB)
$tamanhoZip = "{0:N1} MB" -f ((Get-Item $zip).Length / 1MB)
Write-Host "Pasta: $pasta ($tamanho)"
Write-Host "Zip:   $zip ($tamanhoZip)"
