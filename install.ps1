# chai installer: Windows
$ErrorActionPreference = "Stop"

$repo = if ($env:CHAI_REPO) { $env:CHAI_REPO } else { "XopoIII/chai" }
$installDir = if ($env:CHAI_INSTALL_DIR) { $env:CHAI_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "chai\bin" }

$arch = switch ($env:PROCESSOR_ARCHITECTURE) {
    "ARM64" { "arm64" }
    default { "x86_64" }
}

$name = "chai-windows-$arch"
$url = "https://github.com/$repo/releases/latest/download/$name.zip"
$tmp = Join-Path $env:TEMP ("chai-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tmp | Out-Null

try {
    Write-Host "downloading $url"
    Invoke-WebRequest -Uri $url -OutFile (Join-Path $tmp "chai.zip")

    $checksumsUrl = "https://github.com/$repo/releases/latest/download/checksums.txt"
    try {
        $checksums = Join-Path $tmp "checksums.txt"
        Invoke-WebRequest -Uri $checksumsUrl -OutFile $checksums
        $expected = Get-Content $checksums |
            Where-Object { $_ -match "\s+$name\.zip$" } |
            ForEach-Object { ($_ -split '\s+')[0] } |
            Select-Object -First 1
        if ($expected) {
            $actual = (Get-FileHash -Algorithm SHA256 -Path (Join-Path $tmp "chai.zip")).Hash.ToLower()
            if ($expected -ne $actual) { throw "checksum mismatch for $name.zip" }
        }
    }
    catch {
        Write-Host "checksum verification skipped: $_"
    }

    Expand-Archive -Path (Join-Path $tmp "chai.zip") -DestinationPath $tmp -Force

    $bin = Get-ChildItem -Path $tmp -Recurse -Filter "chai.exe" | Select-Object -First 1
    if (-not $bin) { throw "chai.exe not found in archive" }

    New-Item -ItemType Directory -Path $installDir -Force | Out-Null
    Copy-Item $bin.FullName (Join-Path $installDir "chai.exe") -Force

    $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if ($userPath -notlike "*$installDir*") {
        [Environment]::SetEnvironmentVariable("Path", "$userPath;$installDir", "User")
        Write-Host "added to user PATH: $installDir"
    }

    Write-Host "installed: $installDir\chai.exe"
    & (Join-Path $installDir "chai.exe") --version
    Write-Host ""
    Write-Host 'next: run "chai" for the menu, or "chai install" to keep it running at boot'
}
finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
