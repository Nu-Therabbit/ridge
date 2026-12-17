# Builds the Microsoft Store package: ridge.exe and ridge-notify.exe from the `store` Cargo feature (no self-update, never
# portable, Start with Windows through the package's startup task), the logos and packaging/store/AppxManifest.xml, packed
# unsigned into dist-store/Ridge-<version>-<arch>.msix (outside dist/, which every frontend build empties) for Partner Center, which signs it.
#   powershell -File scripts/store-package.ps1                # x64
#   powershell -File scripts/store-package.ps1 -Arch arm64    # needs the MSVC ARM64 build tools and clang (for ring)
#   powershell -File scripts/store-package.ps1 -Bundle        # both, plus dist-store/Ridge-<version>.msixbundle
#   powershell -File scripts/store-package.ps1 -TestSign      # also a self-signed copy to install on this PC
# Run it from PowerShell: in Git Bash /usr/bin/link shadows the MSVC linker.
#
# The Files tool's engine and the Pomelo wheel go inside the package (the Store's policy 10.2.2 allows no code downloaded
# after install): -EngineArchive, or the RIDGE_POMELO_ENGINE_ZIP variable, names pomelo-engine-<VERSION>.zip on this PC. It
# is checked against VERSION, ARCHIVE_SHA256 and ARCHIVE_SIZE in src-tauri/src/pomelo_engine/mod.rs and unpacked beside
# ridge.exe in pomelo-engine\<VERSION>\, only in the staging folder under src-tauri\target-store (ignored by git): neither the
# archive nor the engine ever goes into this repository. Without it the build stops.
#
# Partner Center, adding arm64: open the app's new submission, Packages, and upload Ridge-<version>-x64.msix and
# Ridge-<version>-arm64.msix together (or the one .msixbundle from -Bundle instead of both). Both carry the same version;
# the Store hands each PC the package of its architecture. Check that the Packages table lists x64 and arm64, then
# submit. Device family availability stays Windows.Desktop.
param(
    [ValidateSet('x64', 'arm64')][string]$Arch = 'x64',
    [switch]$Bundle,
    [switch]$TestSign,
    [string]$EngineArchive = $env:RIDGE_POMELO_ENGINE_ZIP
)
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot

# The engine's archive, checked before anything is built: the one version, hash and size Ridge's code names.
$engineSource = Get-Content -Raw (Join-Path $root 'src-tauri\src\pomelo_engine\mod.rs')
$engineVersion = [regex]::Match($engineSource, 'const VERSION: &str = "([^"]+)";').Groups[1].Value
$engineSha = [regex]::Match($engineSource, 'const ARCHIVE_SHA256: &str = "([0-9a-f]{64})";').Groups[1].Value
$engineSize = [regex]::Match($engineSource, 'const ARCHIVE_SIZE: u64 = ([\d_]+);').Groups[1].Value -replace '_', ''
if (-not $engineVersion -or -not $engineSha -or -not $engineSize) { throw 'VERSION, ARCHIVE_SHA256 or ARCHIVE_SIZE not found in src-tauri\src\pomelo_engine\mod.rs' }
if (-not $EngineArchive) { throw "No engine archive: pass -EngineArchive or set RIDGE_POMELO_ENGINE_ZIP to pomelo-engine-$engineVersion.zip" }
if (-not (Test-Path -LiteralPath $EngineArchive -PathType Leaf)) { throw "Engine archive not found: $EngineArchive" }
$EngineArchive = (Resolve-Path -LiteralPath $EngineArchive).Path
if ((Get-Item -LiteralPath $EngineArchive).Length -ne [int64]$engineSize) { throw "Engine archive is not the $engineSize bytes of pomelo-engine $engineVersion" }
if ((Get-FileHash -LiteralPath $EngineArchive -Algorithm SHA256).Hash.ToLowerInvariant() -ne $engineSha) { throw "Engine archive does not match ARCHIVE_SHA256 of pomelo-engine $engineVersion" }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$publisher = 'CN=6324E174-874E-4AF4-BEFF-97AD455C0AFD'
$rustTargets = @{ x64 = 'x86_64-pc-windows-msvc'; arm64 = 'aarch64-pc-windows-msvc' }

# Package versions have four parts and the Store wants the last one 0: 0.2.0 becomes 0.2.0.0.
function Get-StoreVersion([string]$Version) {
    if ($Version -notmatch '^\d{1,5}\.\d{1,5}\.\d{1,5}$') { throw "Version '$Version' is not major.minor.patch" }
    "$Version.0"
}
if ((Get-StoreVersion '0.2.0') -ne '0.2.0.0') { throw 'Get-StoreVersion self-check failed' }

# Build tools report progress on stderr, which Windows PowerShell would take as a stopping error: only the exit code counts.
function Invoke-Tool([string]$File) {
    $ErrorActionPreference = 'Continue'
    & $File @args
    if ($LASTEXITCODE) { throw "$(Split-Path -Leaf $File) failed ($LASTEXITCODE)" }
}

# The 512 px icon at $Size px as a PNG, for the scale and target-size variants Windows picks by screen scale (a 44 px tile on a 200% screen is blurry).
function Save-Icon([Drawing.Image]$Icon, [int]$Size, [string]$Path) {
    $bitmap = [Drawing.Bitmap]::new($Size, $Size)
    try {
        $graphics = [Drawing.Graphics]::FromImage($bitmap)
        try {
            $graphics.InterpolationMode = 'HighQualityBicubic'
            $graphics.SmoothingMode = 'HighQuality'
            $graphics.PixelOffsetMode = 'HighQuality'
            $graphics.DrawImage($Icon, 0, 0, $Size, $Size)
        }
        finally { $graphics.Dispose() }
        $bitmap.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
    }
    finally { $bitmap.Dispose() }
}
Add-Type -AssemblyName System.Drawing

$version = (Get-Content -Raw (Join-Path $root 'src-tauri\tauri.conf.json') | ConvertFrom-Json).version
$storeVersion = Get-StoreVersion $version

# The newest Windows SDK that has the packaging tools.
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Directory |
    Where-Object { $_.Name -match '^10\.[\d.]+$' -and (Test-Path (Join-Path $_.FullName 'x64\makeappx.exe')) } |
    Sort-Object { [version]$_.Name } | Select-Object -Last 1
if (-not $sdk) { throw 'makeappx.exe not found: install a Windows 10 or 11 SDK' }
$tools = Join-Path $sdk.FullName 'x64'

# Its own target folder, so the Store build never mixes with the GitHub build's files.
$target = Join-Path $root 'src-tauri\target-store'
$out = Join-Path $root 'dist-store'
New-Item -ItemType Directory -Path $out -Force | Out-Null

# One .msix for one architecture; the Rust target is always named, so an ARM PC building x64 gets x64.
function New-StorePackage([string]$PackageArch) {
    $rustTarget = $rustTargets[$PackageArch]
    $previousTarget = $env:CARGO_TARGET_DIR
    $env:CARGO_TARGET_DIR = $target
    # The frontend build leaves out the wallpapers of unknown source (vite.config.ts).
    $env:RIDGE_STORE = '1'
    Push-Location $root
    try {
        # npx.cmd: the npx.ps1 shim rereads the caller's command line and loses splatted arguments.
        # Out-Host: the tools' output must not become part of what this function returns.
        Invoke-Tool npx.cmd tauri build --no-bundle --features store --target $rustTarget | Out-Host
    }
    finally {
        Pop-Location
        $env:CARGO_TARGET_DIR = $previousTarget
        Remove-Item Env:RIDGE_STORE
    }

    $stage = Join-Path $target "store-staging-$PackageArch"
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse }
    New-Item -ItemType Directory -Path $stage | Out-Null
    foreach ($exe in 'ridge.exe', 'ridge-notify.exe') { Copy-Item -LiteralPath (Join-Path $target "$rustTarget\release\$exe") -Destination $stage }
    # Where the Store build looks for it (resource_dir, the folder of ridge.exe). ExtractToDirectory refuses entries outside it.
    $engineDir = Join-Path $stage "pomelo-engine\$engineVersion"
    [IO.Compression.ZipFile]::ExtractToDirectory($EngineArchive, $engineDir)
    if (-not (Test-Path -LiteralPath (Join-Path $engineDir 'pomelo-engine.exe'))) { throw "pomelo-engine.exe missing from $EngineArchive" }
    foreach ($logo in 'Square44x44Logo', 'Square71x71Logo', 'Square150x150Logo', 'StoreLogo') {
        Copy-Item -LiteralPath (Join-Path $root "src-tauri\icons\$logo.png") -Destination $stage
    }
    Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination $stage
    Copy-Item -LiteralPath (Join-Path $root 'licenses') -Destination $stage -Recurse
    $icon = [Drawing.Image]::FromFile((Join-Path $root 'src-tauri\icons\icon.png'))
    try {
        foreach ($variant in @{ 'Square44x44Logo.scale-200' = 88; 'Square44x44Logo.scale-400' = 176; 'Square71x71Logo.scale-200' = 142; 'Square150x150Logo.scale-200' = 300; 'StoreLogo.scale-200' = 100 }.GetEnumerator()) {
            Save-Icon $icon $variant.Value (Join-Path $stage "$($variant.Key).png")
        }
        # The app list and taskbar icons; the unplated ones come without the colored plate Windows puts behind a tile.
        foreach ($size in 16, 24, 32, 48, 256) {
            Save-Icon $icon $size (Join-Path $stage "Square44x44Logo.targetsize-$size.png")
            Save-Icon $icon $size (Join-Path $stage "Square44x44Logo.targetsize-${size}_altform-unplated.png")
        }
    }
    finally { $icon.Dispose() }
    $manifest = (Get-Content -Raw (Join-Path $root 'packaging\store\AppxManifest.xml')).Replace('{version}', $storeVersion).Replace('{arch}', $PackageArch)
    [IO.File]::WriteAllText((Join-Path $stage 'AppxManifest.xml'), $manifest, [Text.UTF8Encoding]::new($false))

    $msix = Join-Path $out "Ridge-$version-$PackageArch.msix"
    Invoke-Tool (Join-Path $tools 'makeappx.exe') pack /d $stage /p $msix /o | Out-Host
    $msix
}

if ($Bundle) {
    # makeappx bundles every package in a folder: only these two go in.
    $bundleDir = Join-Path $target 'store-bundle'
    if (Test-Path -LiteralPath $bundleDir) { Remove-Item -LiteralPath $bundleDir -Recurse }
    New-Item -ItemType Directory -Path $bundleDir | Out-Null
    foreach ($a in 'x64', 'arm64') { Copy-Item -LiteralPath (New-StorePackage $a) -Destination $bundleDir }
    $package = Join-Path $out "Ridge-$version.msixbundle"
    Invoke-Tool (Join-Path $tools 'makeappx.exe') bundle /d $bundleDir /p $package /bv $storeVersion /o
}
else {
    $package = New-StorePackage $Arch
}
Get-Item -LiteralPath $package

if ($TestSign) {
    # A self-signed code-signing certificate in the user's store, its subject equal to the package's Publisher. No admin needed.
    $cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
        Where-Object { $_.Subject -eq $publisher -and $_.NotAfter -gt (Get-Date) } | Select-Object -First 1
    if (-not $cert) {
        $cert = New-SelfSignedCertificate -Type Custom -Subject $publisher -KeyUsage DigitalSignature -FriendlyName 'Ridge Store test signing' `
            -CertStoreLocation Cert:\CurrentUser\My -TextExtension @('2.5.29.37={text}1.3.6.1.5.5.7.3.3', '2.5.29.19={text}')
    }
    $cer = Join-Path $env:TEMP 'crest-store-test.cer'
    Export-Certificate -Cert $cert -FilePath $cer | Out-Null
    $signed = Join-Path $out ([IO.Path]::GetFileNameWithoutExtension($package) + '-test' + [IO.Path]::GetExtension($package))
    Copy-Item -LiteralPath $package -Destination $signed -Force
    Invoke-Tool (Join-Path $tools 'signtool.exe') sign /fd SHA256 /sha1 $cert.Thumbprint $signed
    Write-Host ''
    Write-Host 'Test copy signed. Trust its certificate once, from an elevated PowerShell:'
    Write-Host "  Import-Certificate -FilePath '$cer' -CertStoreLocation Cert:\LocalMachine\TrustedPeople"
    Write-Host 'Then install it (no admin needed; an arm64 package only installs on an ARM PC):'
    Write-Host "  Add-AppxPackage -Path '$signed'"
}
