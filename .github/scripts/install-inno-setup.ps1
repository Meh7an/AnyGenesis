# Installs Inno Setup 7.1.0 for the current user, where `cargo xtask release` looks for it; the
# runner image only carries an older 6.x. The download is checked against the SHA-256 GitHub
# publishes for the release asset.
$ErrorActionPreference = 'Stop'
$installer = Join-Path $env:RUNNER_TEMP 'innosetup-7.1.0-x64.exe'
Invoke-WebRequest -OutFile $installer `
    https://github.com/jrsoftware/issrc/releases/download/is-7_1_0/innosetup-7.1.0-x64.exe
$hash = (Get-FileHash $installer -Algorithm SHA256).Hash.ToLower()
if ($hash -ne '0362a383ed217d4c4239b5933866dd96d3eb2102737da92f80f6057a4b40df2f') {
    throw "the Inno Setup installer has SHA-256 $hash"
}
$process = Start-Process $installer -Wait -PassThru -ArgumentList `
    '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CURRENTUSER', '/SP-'
if ($process.ExitCode -ne 0) {
    throw "the Inno Setup install exited with $($process.ExitCode)"
}
