$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$framework = Join-Path $env:WINDIR "Microsoft.NET/Framework64/v4.0.30319"
$output = Join-Path $root "build/YT-Duo-WPF-Prototype.exe"
New-Item -ItemType Directory (Split-Path $output) -Force | Out-Null
$references = @("PresentationCore", "PresentationFramework", "WindowsBase") | ForEach-Object {
    "/reference:" + (Join-Path $framework "WPF/$_.dll")
}
& (Join-Path $framework "csc.exe") /nologo /target:winexe /platform:x64 /reference:System.Xaml.dll @references "/out:$output" (Join-Path $PSScriptRoot "wpf_prototype.cs")
if ($LASTEXITCODE) { throw "WPF compilation failed" }
$output

