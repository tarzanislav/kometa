# Skúška titulkov z dabingu na krátkej ukážke. Zvuk ani text neopustia tento počítač: z internetu sa
# len raz stiahnu modely (Hugging Face), potom ide všetko bez neho.
param(
    [string]$Video = '',
    [ValidateSet('', 'cs', 'sk')][string]$Jazyk = '',
    [double]$Od = -1,
    [double]$Minut = -1,
    [string]$Modely = (Join-Path $PSScriptRoot 'modely'),
    [switch]$Ticho   # bez otázok a bez otvorenia priečinka (pre skúšky)
)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8

function Koniec([string]$veta) { Write-Host ''; Write-Host $veta -ForegroundColor Yellow; exit 1 }
function Cislo([string]$t, [double]$inak) {
    $n = 0.0
    $t = $t.Trim().Replace(',', '.')
    if ([double]::TryParse($t, [Globalization.NumberStyles]::Float, [Globalization.CultureInfo]::InvariantCulture, [ref]$n) -and $n -ge 0) { $n } else { $inak }
}

if (-not $Video -and -not $Ticho) {
    Add-Type -AssemblyName System.Windows.Forms
    $o = New-Object System.Windows.Forms.OpenFileDialog
    $o.Title = 'Vyber video s českým alebo slovenským dabingom'
    $o.Filter = 'Videá a zvuk|*.mkv;*.mp4;*.avi;*.webm;*.mov;*.ts;*.m4v;*.mp3;*.m4a;*.flac;*.wav|Všetky súbory|*.*'
    if ($o.ShowDialog() -eq 'OK') { $Video = $o.FileName }
}
if (-not $Video -or -not (Test-Path -LiteralPath $Video)) { Koniec 'Nie je vybrané žiadne video.' }
if (-not $Jazyk) {
    $x = Read-Host 'Jazyk dabingu: 1 = čeština, 2 = slovenčina'
    $Jazyk = if ($x.Trim() -eq '2') { 'sk' } else { 'cs' }
}
if ($Od -lt 0) { $Od = if ($Ticho) { 0 } else { Cislo (Read-Host 'Od ktorej minúty začať (Enter = 5)') 5 } }
if ($Minut -le 0) { $Minut = if ($Ticho) { 3 } else { Cislo (Read-Host 'Koľko minút skúsiť (Enter = 3)') 3 } }
if ($Minut -le 0) { $Minut = 3 }

# FFmpeg z Komety, inak z počítača
$ff = Join-Path $env:USERPROFILE '.kometa\nastroje\ffmpeg.exe'
if (-not (Test-Path -LiteralPath $ff)) {
    $c = Get-Command ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $c) { Koniec 'Chýba FFmpeg. Otvor Kometu, v Nastaveniach ho doinštaluj a skús to znova.' }
    $ff = $c.Source
}

# modely: presné znenie (revízia) a kontrolný súčet
$hf = 'https://huggingface.co/handy-computer'
$potrebne = if ($Jazyk -eq 'cs') {
    @{ meno = 'canary-1b-v2-Q8_0.gguf'; url = "$hf/canary-1b-v2-gguf/resolve/692af661b140183b60e44f55ad03c59e1e77d078/canary-1b-v2-Q8_0.gguf"; sucet = '224f83d1bc487b3303b495a7d6874912fdece93de19d1a04b550829c30a5d289' },
    @{ meno = 'parakeet-ultra-Q8_0.gguf'; url = "$hf/parakeet-ultra-gguf/resolve/a1539be1b849ea7463b88343e5277b373d0c4ea9/parakeet-ultra-Q8_0.gguf"; sucet = '007a59761e9258779f189df396b50d12b83bb5b79e66df4b955c230d2f2a0a59' },
    @{ meno = 'whisper-large-v3-Q8_0.gguf'; url = "$hf/whisper-large-v3-gguf/resolve/274ad1d1cf680b7ee53cc70f78461394cd3a344b/whisper-large-v3-Q8_0.gguf"; sucet = '2fa1a5f179f8a511a53e2108db270aa4af3ce08cd976af4180e2854666bb4ba3' }
} else {
    @{ meno = 'whisper-large-v3-sk-Q8_0.gguf'; url = ''; sucet = '' },
    @{ meno = 'parakeet-tdt-0.6b-v3-sk-Q8_0.gguf'; url = ''; sucet = '' }
}
New-Item -ItemType Directory -Force -Path $Modely | Out-Null
foreach ($m in $potrebne) {
    $ciel = Join-Path $Modely $m.meno
    if (Test-Path -LiteralPath $ciel) { continue }
    if (-not $m.url) { Koniec "Slovenský model $($m.meno) ešte nie je zverejnený. Skús zatiaľ češtinu." }
    Write-Host "Sťahujem model $($m.meno) (len prvýkrát)…"
    $cast = "$ciel.cast"
    & curl.exe -L --fail --retry 5 -C - --progress-bar -o $cast $m.url
    if ($LASTEXITCODE -ne 0) { Koniec 'Sťahovanie sa prerušilo. Spusti skúšku znova, bude pokračovať.' }
    if ((Get-FileHash -LiteralPath $cast -Algorithm SHA256).Hash -ne $m.sucet) {
        Remove-Item -LiteralPath $cast
        Koniec 'Stiahnutý model je poškodený, zmazal som ho. Spusti skúšku znova.'
    }
    Move-Item -LiteralPath $cast -Destination $ciel
}

$dir = Join-Path $PSScriptRoot 'vysledky'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
$meno = [IO.Path]::GetFileNameWithoutExtension($Video)
$ukazka = Join-Path $dir "$meno - ukazka $(Get-Date -Format 'HHmmss').mkv"
$kultura = [Globalization.CultureInfo]::InvariantCulture
Write-Host 'Vystrihujem ukážku (pôvodné video sa nemení)…'
& $ff -hide_banner -loglevel error -nostdin -ss ($Od * 60).ToString($kultura) -i $Video -t ($Minut * 60).ToString($kultura) -map '0:v:0?' -map '0:a' -c copy $ukazka
if ($LASTEXITCODE -ne 0) { Koniec 'Ukážka sa z videa nedala vystrihnúť.' }

$env:KOMETA_FFMPEG = $ff
$zaciatok = Get-Date
$argumenty = @('prepis', $ukazka, '--jazyk', $Jazyk, '--models', $Modely)
& (Join-Path $PSScriptRoot 'kometa.exe') @argumenty
if ($LASTEXITCODE -ne 0) {
    if ($Ticho) { exit 1 }
    $x = Read-Host 'Ak treba vybrať zvukovú stopu, napíš jej číslo (Enter = skončiť)'
    if (-not $x.Trim()) { exit 1 }
    & (Join-Path $PSScriptRoot 'kometa.exe') @argumenty --stopa $x.Trim()
    if ($LASTEXITCODE -ne 0) { exit 1 }
}
Write-Host ''
Write-Host ("Hotovo za {0:N1} min. Otvor ukážku v prehrávači, titulky sú vedľa nej." -f ((Get-Date) - $zaciatok).TotalMinutes) -ForegroundColor Green
if (-not $Ticho) { Start-Process explorer.exe -ArgumentList "/select,`"$ukazka`"" }
exit 0
