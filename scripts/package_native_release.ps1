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
$files = @("YT-Duo-Rust.exe", "LICENSE", "THIRD_PARTY_NOTICES.md", "README.txt")
@"
YT-Duo Rust $version
Extract the whole folder. Launch YT-Duo-Rust.exe and keep worker beside it.
The portable checks GitHub for matching Rust downloads at startup.
"@ | Set-Content (Join-Path $bundle "README.txt") -Encoding utf8
$zip = Join-Path $destination "YT-Duo-$version-Rust-Portable.zip"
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
# The marker belongs inside Setup only.
$installerSource = Join-Path $destination "installer-input"
New-Item -ItemType Directory $installerSource -Force | Out-Null
foreach ($name in $files) {Copy-Item -LiteralPath (Join-Path $bundle $name) -Destination $installerSource -Force}
New-Item -ItemType Directory (Join-Path $installerSource "worker") -Force | Out-Null
Copy-Item (Join-Path $bundle "worker/*") (Join-Path $installerSource "worker") -Recurse -Force
Set-Content -LiteralPath (Join-Path $installerSource "ytduo-rust-installed.txt") -Value "installed"
& $ISCC "/DAppVersion=$version" "/DBundleDir=$installerSource" "/O$destination" (Join-Path $PSScriptRoot "native_setup.iss")
$setup = Join-Path $destination "YT-Duo-$version-Rust-Setup.exe"
@($zip,$setup) | ForEach-Object {
    "$((Get-FileHash -LiteralPath $_).Hash.ToLowerInvariant())  $(Split-Path $_ -Leaf)"
} | Set-Content -LiteralPath (Join-Path $destination "SHA256SUMS.txt") -Encoding ascii
$destination
