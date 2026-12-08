$ErrorActionPreference = 'Stop'

# Template file: the version and checksum placeholders in this file are
# replaced by .github/workflows/publish-chocolatey.yml before `choco pack` runs.
$packageName = 'killport'
$version = '__VERSION__'
$toolsDir = Split-Path -Parent $MyInvocation.MyCommand.Definition

# Chocolatey can run this script from a 32-bit process on 64-bit Windows (the
# community repository verifier does that), so prefer the native architecture.
$architecture = $env:PROCESSOR_ARCHITECTURE
if (-not [string]::IsNullOrEmpty($env:PROCESSOR_ARCHITEW6432)) {
  $architecture = $env:PROCESSOR_ARCHITEW6432
}

if ($architecture -eq 'ARM64') {
  $url = "https://github.com/igor-couto/kill-port/releases/download/v$version/killport-$version-windows-aarch64.zip"
  $checksum = '__CHECKSUM_ARM64__'
} elseif ($architecture -eq 'AMD64') {
  $url = "https://github.com/igor-couto/kill-port/releases/download/v$version/killport-$version-windows-x86_64.zip"
  $checksum = '__CHECKSUM_X64__'
} else {
  throw "killport ships 64-bit Windows builds only (AMD64 and ARM64); detected architecture '$architecture'."
}

$archivePath = Join-Path $toolsDir "killport-$version-windows.zip"

Get-ChocolateyWebFile -PackageName $packageName -FileFullPath $archivePath -Url $url -Checksum $checksum -ChecksumType 'sha256'

Get-ChocolateyUnzip -FileFullPath $archivePath -Destination $toolsDir -PackageName $packageName

Install-BinFile -Name 'killport' -Path (Join-Path $toolsDir 'killport.exe')
