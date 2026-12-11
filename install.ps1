# chipai installer: Windows
$ErrorActionPreference = "Stop"

$repo = if ($env:CHIPAI_REPO) { $env:CHIPAI_REPO } else { "XopoIII/chipai" }
$installDir = if ($env:CHIPAI_INSTALL_DIR) { $env:CHIPAI_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "chipai\bin" }

$arch = switch ($env:PROCESSOR_ARCHITECTURE) {
    "ARM64" { "arm64" }
    default { "x86_64" }
}

Write-Host ""
Write-Host "  chipai installer"
Write-Host ("  " + ("-" * 46))
Write-Host ""

$name = "chipai-windows-$arch"
$url = "https://github.com/$repo/releases/latest/download/$name.zip"
$tmp = Join-Path $env:TEMP ("chipai-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tmp | Out-Null

function Write-Step($n, $text) {
    Write-Host ("  [{0}/5] {1}" -f $n, $text)
}

try {
    Write-Step 1 "downloading $url"
    Invoke-WebRequest -Uri $url -OutFile (Join-Path $tmp "chipai.zip")

    Write-Step 2 "verifying sha256"
    $checksumsUrl = "https://github.com/$repo/releases/latest/download/checksums.txt"
    $expected = $null
    try {
        $checksums = Join-Path $tmp "checksums.txt"
        Invoke-WebRequest -Uri $checksumsUrl -OutFile $checksums
        $expected = Get-Content $checksums |
            Where-Object { $_ -match "\s+$name\.zip$" } |
            ForEach-Object { ($_ -split '\s+')[0] } |
            Select-Object -First 1
    }
    catch {
        $expected = $null
    }
    if ($expected) {
        $actual = (Get-FileHash -Algorithm SHA256 -Path (Join-Path $tmp "chipai.zip")).Hash.ToLower()
        if ($expected -ne $actual) { throw "checksum mismatch for $name.zip" }
        Write-Host "        sha256 ok"
    }
    else {
        Write-Host "        checksums.txt unavailable, skipping verification"
    }

    Write-Step 3 "unpacking"
    Expand-Archive -Path (Join-Path $tmp "chipai.zip") -DestinationPath $tmp -Force

    $bin = Get-ChildItem -Path $tmp -Recurse -Filter "chipai.exe" | Select-Object -First 1
    if (-not $bin) { throw "chipai.exe not found in archive" }

    Write-Step 4 "installing to $installDir"
    New-Item -ItemType Directory -Path $installDir -Force | Out-Null
    Copy-Item $bin.FullName (Join-Path $installDir "chipai.exe") -Force

    Write-Step 5 "checking user PATH"
    # Keep the registry value type so existing %VARIABLE% entries keep expanding.
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $true)
    if ($null -eq $key) { throw "cannot open HKCU\Environment" }
    try {
        $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
        $userPath = ""
        if ($key.GetValueNames() -contains "Path") {
            $kind = $key.GetValueKind("Path")
            $userPath = [string]$key.GetValue("Path", "", [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        }
        $entries = @($userPath -split ';' | Where-Object { $_ -ne '' })
        $present = @($entries | Where-Object { $_.TrimEnd('\') -ieq $installDir.TrimEnd('\') }).Count -gt 0
        if (-not $present) {
            $key.SetValue("Path", (@($entries) + $installDir) -join ';', $kind)
            Write-Host "      added $installDir"
        }
        else {
            Write-Host "        already present"
        }
    }
    finally {
        $key.Close()
    }

    # Tell running shells that the environment changed, and add the directory to
    # this window too: `chipai` must work right here, without reopening the terminal.
    try {
        if (-not ("Chipai.Native" -as [type])) {
            Add-Type -Namespace Chipai -Name Native -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Auto)]
public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, IntPtr wParam, string lParam, uint flags, uint timeout, out IntPtr result);
'@
        }
        $result = [IntPtr]::Zero
        [Chipai.Native]::SendMessageTimeout([IntPtr]0xffff, 0x001A, [IntPtr]::Zero, "Environment", 2, 5000, [ref]$result) | Out-Null
    }
    catch {
        Write-Host "restart the terminal to pick up the updated PATH"
    }
    $session = @($env:Path -split ';' | Where-Object { $_ -ne '' })
    if (@($session | Where-Object { $_.TrimEnd('\') -ieq $installDir.TrimEnd('\') }).Count -eq 0) {
        $env:Path = "$env:Path;$installDir"
    }

    Write-Host ""
    Write-Host "  installed: $installDir\chipai.exe"
    if (Get-Command chipai -ErrorAction SilentlyContinue) {
        chipai --version
    }
    else {
        & (Join-Path $installDir "chipai.exe") --version
        Write-Host "chipai is on PATH; restart the terminal if it still cannot be found"
    }
    Write-Host ""

    # chipai asks its own questions (service, updates) exactly once, so the
    # installer does not ask them again.
    if (-not [Console]::IsInputRedirected) {
        & (Join-Path $installDir "chipai.exe") install
        if ($LASTEXITCODE -ne 0) {
            Write-Host 'next: run "chipai" for the menu, or "chipai install" to keep it running at boot'
        }
    }
    else {
        Write-Host 'next: run "chipai" for the menu, or "chipai install" to keep it running at boot'
    }
}
finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
