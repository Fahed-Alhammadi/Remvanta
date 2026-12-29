# Puts nasm on the PATH of a GitHub job on Windows: a fixed version, checked before it is used.
# The core's video encoder needs it (core/crates/engine/build.rs). When nasm's own site does not
# answer, the same file comes from the Internet Archive, so that no release waits for one site.
$ErrorActionPreference = 'Stop'
$version = '3.02'
$sha256 = '161d0bfaff53c2f9e9f3e69fd0672323ebabafd1268976a5cec11be92a19aee7'
$own = "https://www.nasm.us/pub/nasm/releasebuilds/$version/win64/nasm-$version-win64.zip"
# The time is the day the Archive took it. A new version needs a new one: https://web.archive.org/web/*/<address>
$sources = $own, "https://web.archive.org/web/20261013081635id_/$own"
$zip = Join-Path $env:RUNNER_TEMP 'nasm.zip'
$good = $false
foreach ($source in $sources) {
    try {
        Invoke-WebRequest $source -OutFile $zip -MaximumRetryCount 3 -RetryIntervalSec 15 -TimeoutSec 60
        $found = (Get-FileHash $zip -Algorithm SHA256).Hash
        if ($found -ne $sha256) { throw "it has the SHA-256 $found, expected $sha256" }
        $good = $true
        break
    } catch { Write-Warning "${source}: $_" }
}
if (-not $good) { throw "no source gave nasm-$version-win64.zip as it should be" }
Expand-Archive $zip -DestinationPath $env:RUNNER_TEMP
$folder = Join-Path $env:RUNNER_TEMP "nasm-$version"
& (Join-Path $folder 'nasm.exe') -v
if ($LASTEXITCODE -ne 0) { throw 'nasm does not start' }
Add-Content $env:GITHUB_PATH $folder
