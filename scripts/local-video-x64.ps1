# Run from PowerShell to build a local copy with the optional MediaInfo reader.
[CmdletBinding()]
param([switch]$StageOnly)
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path $PSScriptRoot -Parent)
try {
    $arch = 'x86_64-pc-windows-msvc'
    $out = Join-Path (Get-Location) "target\$arch\release"
    if (!$StageOnly) {
        & "$PSScriptRoot\cargo-guard.cmd" build --release --locked --target $arch --target-dir target -p rf-app
        if ($LASTEXITCODE -ne 0) { throw 'RustyFiles build failed.' }
    }
    $zip = Join-Path ([IO.Path]::GetTempPath()) 'rusty-codec-2612.zip'
    $hash = '846DC9C028CE8CA986B9123D20D0F62BD96F8ECF79BB0D0020C7AA106796121D'
    if (!(Test-Path -LiteralPath $zip) -or (Get-FileHash $zip).Hash -ne $hash) {
        Invoke-WebRequest -UseBasicParsing -Uri 'https://mediaarea.net/download/binary/libmediainfo0/26.12/MediaInfo_DLL_26.12_Windows_x64_WithoutInstaller.zip' -OutFile $zip
    }
    if ((Get-FileHash $zip).Hash -ne $hash) { throw 'Unexpected MediaInfo archive.' }
    New-Item -ItemType Directory -Force -Path $out | Out-Null
    & tar.exe -xf $zip -C $out MediaInfo.dll Developers/License.html
    if ($LASTEXITCODE -ne 0) { throw 'Could not extract MediaInfo.' }
    Move-Item -LiteralPath "$out\Developers\License.html" -Destination "$out\MediaInfo-License.html" -Force
    Copy-Item -LiteralPath "$PSScriptRoot\Starta RustyFiles.cmd" -Destination $out -Force
    New-Item -ItemType Directory -Force -Path "$out\settings" | Out-Null
    if (!(Test-Path -LiteralPath "$out\settings\settings.toml")) {
        @('[columns]', 'properties = ["RustyFiles.VideoCodec:145"]') |
            Set-Content -LiteralPath "$out\settings\settings.toml" -Encoding ascii
    }
    Write-Output $out
} finally {
    Pop-Location
}
