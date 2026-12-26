# Run in PowerShell 7 on Windows after prepare.py has staged the payload.
param(
    [Parameter(Mandatory)][string]$Stage,
    [Parameter(Mandatory)][string]$Output
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$stageDir = (Resolve-Path -LiteralPath $Stage).Path
$outDir = (New-Item -ItemType Directory -Force -Path $Output).FullName
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Directory |
    Where-Object { $_.Name -match '^10\.0\.\d+\.0$' -and
                   (Test-Path "$($_.FullName)\x64\makeappx.exe") -and (Test-Path "$($_.FullName)\x64\makepri.exe") } |
    Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (!$sdk) { throw 'Windows 10 or 11 SDK required' }
$makepri = Join-Path $sdk.FullName 'x64\makepri.exe'
$makeappx = Join-Path $sdk.FullName 'x64\makeappx.exe'
$manifest = Join-Path $stageDir 'AppxManifest.xml'
[xml]$xml = Get-Content -Raw -LiteralPath $manifest
$version = $xml.Package.Identity.Version
$msix = Join-Path $outDir "TaktMusicPlayer_$($version)_x64.msix"
$config = Join-Path $outDir 'priconfig.xml'
& $makepri createconfig /cf $config /dq ru-RU /pv 10.0 /o
# Keep all scales in the one x64 package, including high DPI assets.
[xml]$pri = Get-Content -Raw -LiteralPath $config
foreach ($node in $pri.SelectNodes('//packaging')) {
    [void]$node.ParentNode.RemoveChild($node)
}
$pri.Save($config)
& $makepri new /pr $stageDir /cf $config /mn $manifest /of "$stageDir\resources.pri" /o
& $makeappx pack /o /h SHA256 /d $stageDir /p $msix

$unpacked = Join-Path $outDir 'verify'
& $makeappx unpack /o /p $msix /d $unpacked
foreach ($file in Get-ChildItem -LiteralPath $stageDir -File -Recurse) {
    $relative = [IO.Path]::GetRelativePath($stageDir, $file.FullName)
    $packed = Join-Path $unpacked $relative
    if ((Get-FileHash -LiteralPath $packed).Hash -ne (Get-FileHash -LiteralPath $file.FullName).Hash) {
        throw "Changed payload after round-trip: $relative"
    }
}
Get-FileHash -LiteralPath $msix
