#Requires -Version 5.1
<#
.SYNOPSIS
  End-to-end local validation of the killport Chocolatey package templates.

.DESCRIPTION
  Renders packaging/chocolatey for a published killport release, then validates
  the result the way the publish workflow does:

    1. Downloads the Windows release ZIPs (or reuses -AssetsDirectory) and
       computes their SHA256 with Get-FileHash.
    2. Renders killport.nuspec and tools/*.ps1 into a temporary build directory,
       replacing __VERSION__, __CHECKSUM_X64__ and __CHECKSUM_ARM64__ and
       failing if any __TOKEN__ is left behind.
    3. Parses every rendered script with the PowerShell parser.
    4. Runs the stubbed install/uninstall harness (Test-InstallScript.ps1).
    5. Runs `choco pack` and inspects the .nupkg contents and nuspec metadata.

  Installing the package system-wide (`choco install`) needs administrator
  rights, so this script does not do that; the publish workflow's dry-run mode
  performs the real install/uninstall check on an elevated GitHub runner.

  Windows PowerShell 5.1 compatible. Exits 0 on success, 1 on any failure.

.PARAMETER Version
  Release version without the leading "v", e.g. 0.1.0.

.PARAMETER ReleaseBaseUrl
  Base URL of the GitHub release downloads.

.PARAMETER AssetsDirectory
  Directory that already contains the two Windows ZIP assets. When supplied the
  assets are not downloaded again.

.PARAMETER KeepBuildDirectory
  Keep the temporary build directory for inspection.

.EXAMPLE
  .\Test-Package.ps1 -Version 0.1.0
  .\Test-Package.ps1 -Version 0.1.0 -AssetsDirectory C:\temp\release-assets
#>
[CmdletBinding()]
param(
  [string]$Version = '0.1.0',

  [string]$ReleaseBaseUrl = 'https://github.com/igor-couto/kill-port/releases/download',

  [string]$AssetsDirectory = '',

  [switch]$KeepBuildDirectory
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$script:failures = 0
$script:checks = 0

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

function Assert-FileExists {
  param([string]$Path, [string]$Name)

  Write-Check -Name $Name -Passed (Test-Path -LiteralPath $Path) -Detail $Path
}

function Get-ZipEntryText {
  param([string]$NupkgPath, [string]$EntryName)

  Add-Type -AssemblyName System.IO.Compression.FileSystem -ErrorAction SilentlyContinue
  $archive = [System.IO.Compression.ZipFile]::OpenRead($NupkgPath)
  try {
    $entry = $archive.Entries | Where-Object { $_.FullName -eq $EntryName }
    if (-not $entry) { return $null }
    $reader = New-Object System.IO.StreamReader($entry.Open())
    try {
      return $reader.ReadToEnd()
    } finally {
      $reader.Close()
    }
  } finally {
    $archive.Dispose()
  }
}

function Get-ZipEntryNames {
  param([string]$NupkgPath)

  Add-Type -AssemblyName System.IO.Compression.FileSystem -ErrorAction SilentlyContinue
  $archive = [System.IO.Compression.ZipFile]::OpenRead($NupkgPath)
  try {
    return @($archive.Entries | ForEach-Object { $_.FullName })
  } finally {
    $archive.Dispose()
  }
}

$repoRoot = Split-Path -Parent (Split-Path -Parent (Split-Path -Parent $PSScriptRoot))
$templateRoot = Split-Path -Parent $PSScriptRoot
$toolsTemplateDirectory = Join-Path $templateRoot 'tools'
$nuspecTemplate = Join-Path $templateRoot 'killport.nuspec'
$harness = Join-Path $PSScriptRoot 'Test-InstallScript.ps1'

$workDirectory = Join-Path $env:TEMP ('killport-choco-validation-' + [guid]::NewGuid().ToString('N'))
$assetsPath = Join-Path $workDirectory 'assets'
$buildPath = Join-Path $workDirectory 'build'

Write-Host ''
Write-Host ('killport Chocolatey package validation (version {0})' -f $Version)
Write-Host ('Repository root: {0}' -f $repoRoot)
Write-Host ''

try {
  New-Item -ItemType Directory -Force -Path $workDirectory, $assetsPath, $buildPath, (Join-Path $buildPath 'tools') | Out-Null

  Write-Host '[1/6] Release assets and checksums'
  $x64Name = 'killport-' + $Version + '-windows-x86_64.zip'
  $arm64Name = 'killport-' + $Version + '-windows-aarch64.zip'
  $releaseUrl = $ReleaseBaseUrl.TrimEnd('/') + '/v' + $Version + '/'

  if ([string]::IsNullOrEmpty($AssetsDirectory)) {
    foreach ($assetName in @($x64Name, $arm64Name)) {
      $url = $releaseUrl + $assetName
      $destination = Join-Path $assetsPath $assetName
      Write-Host ("  downloading {0}" -f $url)
      Invoke-WebRequest -Uri $url -OutFile $destination -UseBasicParsing
    }
  } else {
    if (-not (Test-Path -LiteralPath $AssetsDirectory)) { throw "AssetsDirectory '$AssetsDirectory' was not found." }
    Copy-Item -LiteralPath (Join-Path $AssetsDirectory $x64Name) -Destination (Join-Path $assetsPath $x64Name) -Force
    Copy-Item -LiteralPath (Join-Path $AssetsDirectory $arm64Name) -Destination (Join-Path $assetsPath $arm64Name) -Force
  }

  $x64Path = Join-Path $assetsPath $x64Name
  $arm64Path = Join-Path $assetsPath $arm64Name
  Assert-FileExists -Path $x64Path -Name ('release asset {0} exists' -f $x64Name)
  Assert-FileExists -Path $arm64Path -Name ('release asset {0} exists' -f $arm64Name)

  $checksumX64 = (Get-FileHash -LiteralPath $x64Path -Algorithm SHA256).Hash
  $checksumArm64 = (Get-FileHash -LiteralPath $arm64Path -Algorithm SHA256).Hash
  Write-Check -Name 'x64 asset SHA256 is 64 hex characters' -Passed ($checksumX64 -match '^[A-F0-9]{64}$') -Detail $checksumX64
  Write-Check -Name 'ARM64 asset SHA256 is 64 hex characters' -Passed ($checksumArm64 -match '^[A-F0-9]{64}$') -Detail $checksumArm64
  Write-Host ("  SHA256 x64:   {0}" -f $checksumX64)
  Write-Host ("  SHA256 ARM64: {0}" -f $checksumArm64)

  Write-Host '[2/6] Template rendering'
  $replacements = @{
    '__VERSION__' = $Version
    '__CHECKSUM_X64__' = $checksumX64
    '__CHECKSUM_ARM64__' = $checksumArm64
  }
  $templates = @(
    @{ Source = $nuspecTemplate; Destination = (Join-Path $buildPath 'killport.nuspec') },
    @{ Source = (Join-Path $toolsTemplateDirectory 'chocolateyInstall.ps1'); Destination = (Join-Path $buildPath 'tools\chocolateyInstall.ps1') },
    @{ Source = (Join-Path $toolsTemplateDirectory 'chocolateyUninstall.ps1'); Destination = (Join-Path $buildPath 'tools\chocolateyUninstall.ps1') }
  )
  foreach ($template in $templates) {
    Assert-FileExists -Path $template.Source -Name ('template exists: {0}' -f (Split-Path -Leaf $template.Source))
    $content = Get-Content -LiteralPath $template.Source -Raw
    foreach ($key in $replacements.Keys) {
      $content = $content.Replace($key, $replacements[$key])
    }
    Write-Check -Name ('no __TOKEN__ placeholder remains in {0}' -f (Split-Path -Leaf $template.Destination)) -Passed ($content -notmatch '__[A-Z0-9_]+__')
    Set-Content -LiteralPath $template.Destination -Value $content -Encoding utf8 -NoNewline
    Write-Host ("  rendered {0}" -f $template.Destination)
  }

  Write-Host '[3/6] PowerShell parser checks'
  foreach ($scriptPath in @(
    (Join-Path $buildPath 'tools\chocolateyInstall.ps1'),
    (Join-Path $buildPath 'tools\chocolateyUninstall.ps1')
  )) {
    $tokens = $null
    $parseErrors = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile($scriptPath, [ref]$tokens, [ref]$parseErrors)
    Write-Check -Name ('no parse errors in {0}' -f (Split-Path -Leaf $scriptPath)) -Passed ($parseErrors.Count -eq 0) -Detail (($parseErrors | ForEach-Object { $_.Message }) -join '; ')
  }

  Write-Host '[4/6] Install/uninstall harness with stubbed Chocolatey helpers'
  & $harness -Version $Version -ChecksumX64 $checksumX64 -ChecksumArm64 $checksumArm64 -TemplateDir (Join-Path $buildPath 'tools')
  $harnessExitCode = $LASTEXITCODE
  if ($null -eq $harnessExitCode) { $harnessExitCode = if ($?) { 0 } else { 1 } }
  Write-Check -Name 'install/uninstall harness passed' -Passed ($harnessExitCode -eq 0) -Detail ('exit code: ' + $harnessExitCode)

  Write-Host '[5/6] choco pack'
  $choco = Get-Command choco -ErrorAction SilentlyContinue
  if (-not $choco) {
    Write-Check -Name 'choco is available' -Passed $false -Detail 'Install Chocolatey CLI to run the pack validation.'
  } else {
    $output = & choco pack (Join-Path $buildPath 'killport.nuspec') --output-directory $buildPath --version $Version 2>&1
    $packExitCode = $LASTEXITCODE
    $output | ForEach-Object { Write-Host ("  {0}" -f $_) }
    Write-Check -Name 'choco pack succeeded' -Passed ($packExitCode -eq 0) -Detail ('exit code: ' + $packExitCode)
  }

  $nupkg = Join-Path $buildPath ('killport.' + $Version + '.nupkg')
  Write-Host '[6/6] Package inspection'
  Assert-FileExists -Path $nupkg -Name ('package created: killport.{0}.nupkg' -f $Version)

  if (Test-Path -LiteralPath $nupkg) {
    $entries = Get-ZipEntryNames -NupkgPath $nupkg
    Write-Host '  package entries:'
    foreach ($entry in $entries) { Write-Host ('    {0}' -f $entry) }

    Write-Check -Name 'package contains killport.nuspec' -Passed ($entries -contains 'killport.nuspec')
    Write-Check -Name 'package contains tools/chocolateyInstall.ps1' -Passed ($entries -contains 'tools/chocolateyInstall.ps1')
    Write-Check -Name 'package contains tools/chocolateyUninstall.ps1' -Passed ($entries -contains 'tools/chocolateyUninstall.ps1')
    Write-Check -Name 'package does not embed any executable or archive' -Passed (-not ($entries | Where-Object { $_ -match '\.(exe|zip|dll|msi)$' }))
    Write-Check -Name 'package does not contain repository files' -Passed (-not ($entries | Where-Object { $_ -match '(^|/)README|(^|/)tests/|(^|/)\.github/' }))

    $nuspecText = Get-ZipEntryText -NupkgPath $nupkg -EntryName 'killport.nuspec'
    Write-Check -Name 'packed nuspec was found' -Passed (-not [string]::IsNullOrEmpty($nuspecText))
    if (-not [string]::IsNullOrEmpty($nuspecText)) {
      Write-Check -Name 'packed nuspec has no __TOKEN__ placeholder' -Passed ($nuspecText -notmatch '__[A-Z0-9_]+__')
      Write-Check -Name 'packed nuspec has no $version$ token' -Passed ($nuspecText -notmatch '\$version\$')
      Write-Check -Name 'packed nuspec contains no email address' -Passed ($nuspecText -notmatch '@')

      [xml]$nuspec = $nuspecText
      $metadata = $nuspec.package.metadata
      $title = [string]$metadata.title
      $description = [string]$metadata.description
      $tags = [string]$metadata.tags

      Write-Check -Name "packed version is $Version" -Passed ([string]$metadata.version -eq $Version) -Detail ([string]$metadata.version)
      Write-Check -Name "package id is 'killport'" -Passed ([string]$metadata.id -eq 'killport') -Detail ([string]$metadata.id)
      Write-Check -Name 'title is set and does not equal the package id' -Passed (-not [string]::IsNullOrEmpty($title) -and $title -ne 'killport') -Detail $title
      Write-Check -Name "authors is 'Igor Couto'" -Passed ([string]$metadata.authors -eq 'Igor Couto') -Detail ([string]$metadata.authors)
      Write-Check -Name "owners is 'Igor Couto'" -Passed ([string]$metadata.owners -eq 'Igor Couto') -Detail ([string]$metadata.owners)
      Write-Check -Name 'projectUrl is set' -Passed ([string]$metadata.projectUrl -eq 'https://github.com/igor-couto/kill-port') -Detail ([string]$metadata.projectUrl)
      Write-Check -Name 'packageSourceUrl is set' -Passed ([string]$metadata.packageSourceUrl -eq 'https://github.com/igor-couto/kill-port/tree/main/packaging/chocolatey') -Detail ([string]$metadata.packageSourceUrl)
      Write-Check -Name 'projectSourceUrl differs from projectUrl' -Passed ([string]$metadata.projectSourceUrl -ne [string]$metadata.projectUrl) -Detail ([string]$metadata.projectSourceUrl)
      Write-Check -Name 'docsUrl is set' -Passed (-not [string]::IsNullOrEmpty([string]$metadata.docsUrl))
      Write-Check -Name 'licenseUrl points at the MIT license' -Passed ([string]$metadata.licenseUrl -eq 'https://github.com/igor-couto/kill-port/blob/main/LICENSE') -Detail ([string]$metadata.licenseUrl)
      Write-Check -Name 'licenseUrl differs from projectUrl' -Passed ([string]$metadata.licenseUrl -ne [string]$metadata.projectUrl)
      Write-Check -Name 'requireLicenseAcceptance is false' -Passed ([string]$metadata.requireLicenseAcceptance -eq 'false') -Detail ([string]$metadata.requireLicenseAcceptance)
      Write-Check -Name 'summary is set' -Passed (-not [string]::IsNullOrEmpty([string]$metadata.summary))
      Write-Check -Name 'description is between 30 and 4000 characters' -Passed ($description.Length -ge 30 -and $description.Length -le 4000) -Detail ('length: ' + $description.Length)
      Write-Check -Name 'description documents the usage line' -Passed ($description -match 'killport \[OPTIONS\]') -Detail 'Usage block missing from description.'
      Write-Check -Name 'description documents the elevation requirement' -Passed ($description -match 'elevated') -Detail 'Elevation note missing from description.'
      Write-Check -Name 'releaseNotes links to the release page' -Passed ([string]$metadata.releaseNotes -match ('/releases/tag/v' + [regex]::Escape($Version))) -Detail ([string]$metadata.releaseNotes)
      Write-Check -Name 'copyright is at least 4 characters' -Passed (([string]$metadata.copyright).Length -ge 4) -Detail ([string]$metadata.copyright)
      Write-Check -Name 'tags are space separated and do not contain commas or chocolatey' -Passed (-not ($tags -match ',') -and -not ($tags -match '(^|\s)chocolatey(\s|$)')) -Detail $tags
      Write-Check -Name 'tags are present' -Passed (-not [string]::IsNullOrWhiteSpace($tags)) -Detail $tags

      Write-Host ''
      Write-Host '  packed package metadata:'
      Write-Host ('    id:          {0}' -f $metadata.id)
      Write-Host ('    version:     {0}' -f $metadata.version)
      Write-Host ('    title:       {0}' -f $metadata.title)
      Write-Host ('    authors:     {0}' -f $metadata.authors)
      Write-Host ('    owners:      {0}' -f $metadata.owners)
      Write-Host ('    licenseUrl:  {0}' -f $metadata.licenseUrl)
      Write-Host ('    releaseNotes:{0}' -f $metadata.releaseNotes)
      Write-Host ('    tags:        {0}' -f $metadata.tags)
    }
  }

  Write-Host ''
  if ($script:failures -eq 0) {
    Write-Host ("RESULT: PASS ({0} checks passed)" -f $script:checks) -ForegroundColor Green
    Write-Host 'Note: `choco install` requires administrator rights and was not run locally; the publish workflow dry-run covers it on an elevated runner.'
    exit 0
  }

  Write-Host ("RESULT: FAIL ({0} of {1} checks failed)" -f $script:failures, $script:checks) -ForegroundColor Red
  exit 1
} finally {
  if ($KeepBuildDirectory) {
    Write-Host ("Work directory kept at: {0}" -f $workDirectory)
  } else {
    Remove-Item -LiteralPath $workDirectory -Recurse -Force -ErrorAction SilentlyContinue
  }
}
