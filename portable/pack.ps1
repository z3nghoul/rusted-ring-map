# Builds the release archive: dist\rusted-ring-map-<version>-windows.zip.
# It holds no game files and nothing made from them.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$rustup = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
# These flags apply to this build only, in its own target folder. 0x1F survives spaces in paths.
$env:CARGO_ENCODED_RUSTFLAGS = @(
    '-Ctarget-feature=+crt-static'
    "--remap-path-prefix=$root=src"
    "--remap-path-prefix=$cargo=cargo"
    "--remap-path-prefix=$rustup=rustup"
    '-Clink-arg=/PDBALTPATH:%_PDB%'
) -join [char]0x1F
$env:CARGO_PROFILE_RELEASE_STRIP = 'symbols'
$env:CARGO_TARGET_DIR = Join-Path $root 'target\portable'
# Paths inside the strings of C code, such as SQLite.
$env:CFLAGS = "/d1trimfile:$cargo\ /d1trimfile:$root\"
$env:CXXFLAGS = $env:CFLAGS

cargo build --release --target x86_64-pc-windows-msvc -p rusted-ring-map
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
$bin = Join-Path $env:CARGO_TARGET_DIR 'x86_64-pc-windows-msvc\release'

$stage = Join-Path $root 'target\portable\zip'
if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
$licenses = Join-Path $stage 'licenses'
New-Item -ItemType Directory -Force $licenses, (Join-Path $root 'dist') | Out-Null
Copy-Item -LiteralPath (Join-Path $bin 'rusted-ring-map.exe') $stage
python (Join-Path $PSScriptRoot 'licenses.py') (Join-Path $licenses 'THIRD-PARTY-LICENSES.txt')
if ($LASTEXITCODE -ne 0) { throw 'could not collect the licenses' }
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') (Join-Path $licenses 'LICENSE.txt')
# Notepad on older Windows needs CRLF.
foreach ($name in (Get-ChildItem -LiteralPath $PSScriptRoot -Filter '*.txt').Name) {
    $text = [IO.File]::ReadAllText((Join-Path $PSScriptRoot $name)) -replace "`r?`n", "`r`n"
    [IO.File]::WriteAllText((Join-Path $stage $name), $text, (New-Object Text.UTF8Encoding $true))
}

# Only the program and its texts: no saves, no copies of them, no game data.
$extra = Get-ChildItem -LiteralPath $stage -Recurse -File | Where-Object Extension -NotIn '.exe', '.txt'
if ($extra) { throw "unexpected files in the archive: $($extra.Name -join ', ')" }

# No user name, project folder or Steam ID may end up in the files.
$private = @([regex]::Escape($env:USERNAME), [regex]::Escape($root), [regex]::Escape((Split-Path -Qualifier $root) + '\myprojects'), '7656119\d{10}')
$pattern = '(?i)(\\Users\\' + $private[0] + '|/Users/' + $private[0] + '|' + ($private[1..3] -join '|') + ')'
foreach ($file in Get-ChildItem -LiteralPath $stage -Recurse -File) {
    $bytes = [IO.File]::ReadAllBytes($file.FullName)
    $views = @([Text.Encoding]::GetEncoding(28591).GetString($bytes), [Text.Encoding]::Unicode.GetString($bytes))
    if ($bytes.Length -gt 1) { $views += [Text.Encoding]::Unicode.GetString($bytes, 1, $bytes.Length - 1) }
    foreach ($view in $views) {
        $found = [regex]::Match($view, $pattern)
        if ($found.Success) { throw "$($file.Name): private data found: $($found.Value)" }
    }
}

$version = [regex]::Match((Get-Content -Raw -LiteralPath (Join-Path $root 'Cargo.toml')), '(?m)^version = "(.+)"').Groups[1].Value
$zip = Join-Path $root "dist\rusted-ring-map-$version-windows.zip"
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip -Force
"{0}: {1:N1} MB" -f $zip, ((Get-Item -LiteralPath $zip).Length / 1MB)
Get-ChildItem -LiteralPath $stage -Recurse -File | ForEach-Object { "  {0}: {1:N1} MB" -f $_.Name, ($_.Length / 1MB) }
