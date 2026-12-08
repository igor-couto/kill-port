#Requires -Version 5.1
<#
.SYNOPSIS
  Unit-level harness for the rendered killport Chocolatey install and uninstall scripts.

.DESCRIPTION
  Renders packaging/chocolatey/tools/*.ps1 with the supplied version and SHA256
  values, then runs the rendered scripts with stubbed Chocolatey helper functions
  (Get-ChocolateyWebFile, Get-ChocolateyUnzip, Install-BinFile, Uninstall-BinFile)
  so the architecture detection, URL/checksum selection and shim handling can be
  proved without installing anything or requiring administrator rights.

  The stubs record their arguments in a single global hashtable. A global is used
  on purpose: a function defined in this file but called from the rendered script
  resolves $script: to the rendered script's scope, not to this file's scope.

  This script is Windows PowerShell 5.1 compatible and needs no network access.

.PARAMETER Version
  Package/release version without the leading "v", e.g. 0.1.0.

.PARAMETER ChecksumX64
  SHA256 of killport-<version>-windows-x86_64.zip (64 hex characters).

.PARAMETER ChecksumArm64
  SHA256 of killport-<version>-windows-aarch64.zip (64 hex characters).

.PARAMETER TemplateDir
  Directory holding the unrendered templates. Defaults to ../tools relative to
  this script.

.PARAMETER KeepWorkDirectory
  Keep the temporary directory with the rendered scripts for inspection.

.EXAMPLE
  .\Test-InstallScript.ps1 -Version 0.1.0 -ChecksumX64 4C8B..05 -ChecksumArm64 4E5E..C0
#>
[CmdletBinding()]
param(
  [Parameter(Mandatory = $true)]
  [ValidatePattern('^[0-9]+(\.[0-9]+){1,3}(-[0-9A-Za-z.-]+)?$')]
  [string]$Version,

  [Parameter(Mandatory = $true)]
  [ValidatePattern('^[A-Fa-f0-9]{64}$')]
  [string]$ChecksumX64,

  [Parameter(Mandatory = $true)]
  [ValidatePattern('^[A-Fa-f0-9]{64}$')]
  [string]$ChecksumArm64,

  [string]$TemplateDir = '',

  [switch]$KeepWorkDirectory
)

$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrEmpty($TemplateDir)) {
  $TemplateDir = Join-Path (Split-Path -Parent $PSScriptRoot) 'tools'
}
if (-not (Test-Path -LiteralPath $TemplateDir)) {
  throw "Template directory '$TemplateDir' was not found."
}

$script:failures = 0
$script:checks = 0

$workDirectory = Join-Path $env:TEMP ('killport-choco-harness-' + [guid]::NewGuid().ToString('N'))
$fakeBinDirectory = Join-Path $workDirectory 'fake-chocolatey-bin'
New-Item -ItemType Directory -Force -Path $workDirectory, $fakeBinDirectory | Out-Null

$global:killportHarnessState = @{
  WebFile = @()
  Unzip = @()
  BinFile = @()
  UninstallBin = @()
  FakeBinDirectory = $fakeBinDirectory
}

function Write-Check {
  param([string]$Name, [bool]$Passed, [string]$Detail = '')

  $script:checks++
  if ($Passed) {
    Write-Host ("  PASS  {0}" -f $Name)
  } else {
    $script:failures++
    Write-Host ("  FAIL  {0}" -f $Name) -ForegroundColor Red
    if ($Detail -ne '') { Write-Host ("        {0}" -f $Detail) -ForegroundColor Red }
  }
}

function Render-Template {
  param([string]$Source, [string]$Destination)

  $content = Get-Content -LiteralPath $Source -Raw
  $content = $content.Replace('__VERSION__', $Version)
  $content = $content.Replace('__CHECKSUM_X64__', $ChecksumX64)
  $content = $content.Replace('__CHECKSUM_ARM64__', $ChecksumArm64)

  if ($content -match '__[A-Z0-9_]+__') {
    throw "Rendered '$Source' still contains a __TOKEN__ placeholder."
  }

  Set-Content -LiteralPath $Destination -Value $content -Encoding ASCII -NoNewline
  return $Destination
}

# Stubs for the Chocolatey helper functions the install scripts call. They
# record their arguments and simulate the side effects the assertions look at.
function Get-ChocolateyWebFile {
  param(
    [string]$PackageName,
    [string]$FileFullPath,
    [string]$Url,
    [string]$Checksum,
    [string]$ChecksumType
  )

  $global:killportHarnessState.WebFile += [pscustomobject]@{
    PackageName = $PackageName
    FileFullPath = $FileFullPath
    Url = $Url
    Checksum = $Checksum
    ChecksumType = $ChecksumType
  }
  Set-Content -LiteralPath $FileFullPath -Value 'stub archive' -Encoding ASCII
}

function Get-ChocolateyUnzip {
  param(
    [string]$FileFullPath,
    [string]$Destination,
    [string]$PackageName
  )

  $global:killportHarnessState.Unzip += [pscustomobject]@{
    FileFullPath = $FileFullPath
    Destination = $Destination
    PackageName = $PackageName
  }
  Set-Content -LiteralPath (Join-Path $Destination 'killport.exe') -Value 'stub executable' -Encoding ASCII
}

function Install-BinFile {
  param([string]$Name, [string]$Path)

  $global:killportHarnessState.BinFile += [pscustomobject]@{ Name = $Name; Path = $Path }
  Set-Content -LiteralPath (Join-Path $global:killportHarnessState.FakeBinDirectory ($Name + '.exe')) -Value 'stub shim' -Encoding ASCII
}

function Uninstall-BinFile {
  param([string]$Name)

  $global:killportHarnessState.UninstallBin += $Name
  $shim = Join-Path $global:killportHarnessState.FakeBinDirectory ($Name + '.exe')
  if (Test-Path -LiteralPath $shim) { Remove-Item -LiteralPath $shim -Force }
}

function Reset-Recorders {
  $global:killportHarnessState.WebFile = @()
  $global:killportHarnessState.Unzip = @()
  $global:killportHarnessState.BinFile = @()
  $global:killportHarnessState.UninstallBin = @()
}

function Set-TestArchitecture {
  param([string]$ProcessorArchitecture, [string]$ProcessorArchitectureW6432)

  $env:PROCESSOR_ARCHITECTURE = $ProcessorArchitecture
  if ([string]::IsNullOrEmpty($ProcessorArchitectureW6432)) {
    Remove-Item Env:\PROCESSOR_ARCHITEW6432 -ErrorAction SilentlyContinue
  } else {
    $env:PROCESSOR_ARCHITEW6432 = $ProcessorArchitectureW6432
  }
}

function Restore-Architecture {
  param([string]$SavedArchitecture, [string]$SavedArchitectureW6432)

  if ([string]::IsNullOrEmpty($SavedArchitecture)) {
    Remove-Item Env:\PROCESSOR_ARCHITECTURE -ErrorAction SilentlyContinue
  } else {
    $env:PROCESSOR_ARCHITECTURE = $SavedArchitecture
  }
  if ([string]::IsNullOrEmpty($SavedArchitectureW6432)) {
    Remove-Item Env:\PROCESSOR_ARCHITEW6432 -ErrorAction SilentlyContinue
  } else {
    $env:PROCESSOR_ARCHITEW6432 = $SavedArchitectureW6432
  }
}

function Invoke-InstallCase {
  param(
    [string]$Name,
    [string]$ProcessorArchitecture,
    [string]$ProcessorArchitectureW6432,
    [string]$ExpectedUrl,
    [string]$ExpectedChecksum,
    [switch]$ExpectThrow
  )

  Write-Host ("[{0}]" -f $Name)

  $savedArchitecture = $env:PROCESSOR_ARCHITECTURE
  $savedArchitectureW6432 = $env:PROCESSOR_ARCHITEW6432
  $caseDirectory = Join-Path $workDirectory ('case-' + ($Name -replace '[^A-Za-z0-9]+', '-'))
  New-Item -ItemType Directory -Force -Path $caseDirectory | Out-Null

  try {
    Set-TestArchitecture -ProcessorArchitecture $ProcessorArchitecture -ProcessorArchitectureW6432 $ProcessorArchitectureW6432
    Reset-Recorders

    $rendered = Render-Template -Source (Join-Path $TemplateDir 'chocolateyInstall.ps1') -Destination (Join-Path $caseDirectory 'chocolateyInstall.ps1')

    $threw = $false
    $thrownMessage = ''
    try {
      & $rendered
    } catch {
      $threw = $true
      $thrownMessage = $_.Exception.Message
    }

    $state = $global:killportHarnessState

    if ($ExpectThrow) {
      Write-Check -Name 'install script rejects the unsupported architecture' -Passed $threw -Detail 'Expected the script to throw.'
      Write-Check -Name 'error message names the supported architectures' -Passed ($thrownMessage -match '64-bit Windows') -Detail ('message was: ' + $thrownMessage)
      Write-Check -Name 'no download is attempted on an unsupported architecture' -Passed ($state.WebFile.Count -eq 0) -Detail ('Get-ChocolateyWebFile calls: ' + $state.WebFile.Count)
      return
    }

    Write-Check -Name 'install script runs without error' -Passed (-not $threw) -Detail $thrownMessage
    if ($threw) { return }

    Write-Check -Name 'exactly one download is requested' -Passed ($state.WebFile.Count -eq 1) -Detail ('Get-ChocolateyWebFile calls: ' + $state.WebFile.Count)
    if ($state.WebFile.Count -eq 1) {
      $download = $state.WebFile[0]
      Write-Check -Name 'download URL matches the release asset' -Passed ($download.Url -eq $ExpectedUrl) -Detail ("expected: $ExpectedUrl; actual: " + $download.Url)
      Write-Check -Name 'download uses the expected SHA256 checksum' -Passed ($download.Checksum -eq $ExpectedChecksum) -Detail ("expected: $ExpectedChecksum; actual: " + $download.Checksum)
      Write-Check -Name "download sets checksum type 'sha256'" -Passed ($download.ChecksumType -eq 'sha256') -Detail ('actual: ' + $download.ChecksumType)
      Write-Check -Name 'download URL contains no template token' -Passed ($download.Url -notmatch '__[A-Z0-9_]+__')
      Write-Check -Name 'download is saved with a .zip extension' -Passed ($download.FileFullPath -like '*.zip') -Detail $download.FileFullPath
      Write-Check -Name 'download is saved inside the package tools directory' -Passed ([System.IO.Path]::GetDirectoryName($download.FileFullPath) -eq $caseDirectory) -Detail $download.FileFullPath
      Write-Check -Name 'download file was created by the stub' -Passed (Test-Path -LiteralPath $download.FileFullPath)
    }

    Write-Check -Name 'archive is extracted exactly once' -Passed ($state.Unzip.Count -eq 1) -Detail ('Get-ChocolateyUnzip calls: ' + $state.Unzip.Count)
    if ($state.Unzip.Count -eq 1) {
      Write-Check -Name 'archive is extracted into $toolsDir' -Passed ($state.Unzip[0].Destination -eq $caseDirectory) -Detail $state.Unzip[0].Destination
      Write-Check -Name 'archive path matches the downloaded file' -Passed ($state.Unzip[0].FileFullPath -eq $state.WebFile[0].FileFullPath)
    }

    Write-Check -Name 'one killport shim is installed' -Passed ($state.BinFile.Count -eq 1) -Detail ('Install-BinFile calls: ' + $state.BinFile.Count)
    if ($state.BinFile.Count -eq 1) {
      Write-Check -Name "shim is named 'killport'" -Passed ($state.BinFile[0].Name -eq 'killport') -Detail $state.BinFile[0].Name
      Write-Check -Name 'shim points at the extracted killport.exe' -Passed ($state.BinFile[0].Path -eq (Join-Path $caseDirectory 'killport.exe')) -Detail $state.BinFile[0].Path
      Write-Check -Name 'shim file exists after install' -Passed (Test-Path -LiteralPath (Join-Path $fakeBinDirectory 'killport.exe'))
    }
  } finally {
    Restore-Architecture -SavedArchitecture $savedArchitecture -SavedArchitectureW6432 $savedArchitectureW6432
  }
}

function Invoke-UninstallCase {
  Write-Host '[uninstall]'

  $caseDirectory = Join-Path $workDirectory 'case-uninstall'
  New-Item -ItemType Directory -Force -Path $caseDirectory | Out-Null
  Reset-Recorders
  Set-Content -LiteralPath (Join-Path $fakeBinDirectory 'killport.exe') -Value 'stub shim' -Encoding ASCII

  $rendered = Render-Template -Source (Join-Path $TemplateDir 'chocolateyUninstall.ps1') -Destination (Join-Path $caseDirectory 'chocolateyUninstall.ps1')

  $threw = $false
  $thrownMessage = ''
  try {
    & $rendered
  } catch {
    $threw = $true
    $thrownMessage = $_.Exception.Message
  }

  $uninstallCalls = $global:killportHarnessState.UninstallBin

  Write-Check -Name 'uninstall script runs without error' -Passed (-not $threw) -Detail $thrownMessage
  Write-Check -Name 'uninstall removes the killport shim via Uninstall-BinFile' -Passed ($uninstallCalls.Count -eq 1 -and $uninstallCalls[0] -eq 'killport') -Detail ('Uninstall-BinFile calls: ' + ($uninstallCalls -join ', '))
  Write-Check -Name 'shim file is gone after uninstall' -Passed (-not (Test-Path -LiteralPath (Join-Path $fakeBinDirectory 'killport.exe')))
}

try {
  $releaseBase = 'https://github.com/igor-couto/kill-port/releases/download/v' + $Version
  $urlX64 = $releaseBase + '/killport-' + $Version + '-windows-x86_64.zip'
  $urlArm64 = $releaseBase + '/killport-' + $Version + '-windows-aarch64.zip'

  Write-Host ''
  Write-Host ('killport Chocolatey install script harness (version {0})' -f $Version)
  Write-Host ''

  Invoke-InstallCase -Name 'x64 / AMD64' -ProcessorArchitecture 'AMD64' -ProcessorArchitectureW6432 '' -ExpectedUrl $urlX64 -ExpectedChecksum $ChecksumX64
  Invoke-InstallCase -Name 'ARM64 / native' -ProcessorArchitecture 'ARM64' -ProcessorArchitectureW6432 '' -ExpectedUrl $urlArm64 -ExpectedChecksum $ChecksumArm64
  Invoke-InstallCase -Name 'x64 / 32-bit choco host (forcex86)' -ProcessorArchitecture 'x86' -ProcessorArchitectureW6432 'AMD64' -ExpectedUrl $urlX64 -ExpectedChecksum $ChecksumX64
  Invoke-InstallCase -Name 'ARM64 / x64-emulated host process' -ProcessorArchitecture 'AMD64' -ProcessorArchitectureW6432 'ARM64' -ExpectedUrl $urlArm64 -ExpectedChecksum $ChecksumArm64
  Invoke-InstallCase -Name 'unsupported 32-bit Windows' -ProcessorArchitecture 'x86' -ProcessorArchitectureW6432 '' -ExpectThrow
  Invoke-UninstallCase

  Write-Host ''
  if ($script:failures -eq 0) {
    Write-Host ("RESULT: PASS ({0} checks passed)" -f $script:checks) -ForegroundColor Green
    exit 0
  }

  Write-Host ("RESULT: FAIL ({0} of {1} checks failed)" -f $script:failures, $script:checks) -ForegroundColor Red
  exit 1
} finally {
  Remove-Variable -Name killportHarnessState -Scope Global -ErrorAction SilentlyContinue
  if (-not $KeepWorkDirectory) {
    Remove-Item -LiteralPath $workDirectory -Recurse -Force -ErrorAction SilentlyContinue
  } else {
    Write-Host ("Work directory kept at: {0}" -f $workDirectory)
  }
}
