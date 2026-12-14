param(
    [string]$OutputName = "rust-desktop-next",
    [string]$ISCC = "$env:LOCALAPPDATA/Programs/Inno Setup 6/ISCC.exe"
)
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $true
$root = Split-Path -Parent $PSScriptRoot
$bundle = (Resolve-Path -LiteralPath (Join-Path $root "build/$OutputName")).Path
$version = [regex]::Match((Get-Content (Join-Path $root "native/Cargo.toml") -Raw), 'version\s*=\s*"([\d.]+)"').Groups[1].Value
if ($version -notmatch '^\d+\.\d+\.\d+$') {throw "Invalid Rust version"}
$destination = Join-Path $root "build/rust-release"
New-Item -ItemType Directory $destination -Force | Out-Null
$files = @("YT-Duo.exe", "LICENSE", "THIRD_PARTY_NOTICES.md", "README.txt")
@"
YT-Duo $version
Extract the whole folder. Launch YT-Duo.exe and keep worker beside it.
The portable checks GitHub for matching downloads at startup.
"@ | Set-Content (Join-Path $bundle "README.txt") -Encoding utf8
$zip = Join-Path $destination "YT-Duo-$version-Portable.zip"
$stagedZip = $zip + ".staging"
$stream = [IO.File]::Open($stagedZip, [IO.FileMode]::Create)
try {
    $archive = [IO.Compression.ZipArchive]::new($stream,[IO.Compression.ZipArchiveMode]::Create,$true)
    try {
        $entries = @($files | ForEach-Object {Get-Item -LiteralPath (Join-Path $bundle $_)})
        $entries += Get-ChildItem -LiteralPath (Join-Path $bundle "worker") -File -Recurse -Force
        foreach ($entry in $entries) {
            $relative = $entry.FullName.Substring($bundle.Length + 1).Replace('\','/')
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive,$entry.FullName,$relative)
        }
    } finally {$archive.Dispose()}
} finally {$stream.Dispose()}
Move-Item -LiteralPath $stagedZip -Destination $zip -Force
# A distinct filename prevents the legacy Tk updater from treating this as its own EXE.
$portableExe = Join-Path $destination "YT-Duo-$version-Windows-Portable.exe"
Push-Location $root
try {
    py -c "from scripts.build_release import build_native_portable; import sys; build_native_portable(*sys.argv[1:])" $zip $portableExe $version
    if ($LASTEXITCODE -ne 0) { throw "Portable EXE packaging failed" }
} finally { Pop-Location }
# The marker belongs inside Setup only.
$installerSource = Join-Path $destination "installer-input-$version"
New-Item -ItemType Directory $installerSource -Force | Out-Null
foreach ($name in $files) {Copy-Item -LiteralPath (Join-Path $bundle $name) -Destination $installerSource -Force}
New-Item -ItemType Directory (Join-Path $installerSource "worker") -Force | Out-Null
Copy-Item (Join-Path $bundle "worker/*") (Join-Path $installerSource "worker") -Recurse -Force
Set-Content -LiteralPath (Join-Path $installerSource "installed.txt") -Value "installed"
& $ISCC "/DAppVersion=$version" "/DBundleDir=$installerSource" "/O$destination" (Join-Path $PSScriptRoot "native_setup.iss")
$setup = Join-Path $destination "YT-Duo-$version-Setup.exe"
@($zip,$portableExe,$setup) | ForEach-Object {
    "$((Get-FileHash -LiteralPath $_).Hash.ToLowerInvariant())  $(Split-Path $_ -Leaf)"
} | Set-Content -LiteralPath (Join-Path $destination "SHA256SUMS.txt") -Encoding ascii
# Keep a local copy of the verified Windows packages alongside the download guide.
$localReleases = Join-Path $root "Releases/windows"
New-Item -ItemType Directory $localReleases -Force | Out-Null
foreach ($package in @($zip, $portableExe, $setup)) {
    Copy-Item -LiteralPath $package -Destination $localReleases -Force
}
$destination
