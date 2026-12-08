$ErrorActionPreference = 'Stop'

# The install script creates the killport shim with Install-BinFile, so the
# shim has to be removed here (CPMR0036). Chocolatey removes the rest of the
# package directory, including the downloaded archive and killport.exe.
Uninstall-BinFile -Name 'killport'
