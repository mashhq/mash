param(
    [ValidateSet('debug', 'release')][string] $Profile = 'release',
    [string] $Config,
    [switch] $Sign
)
$ErrorActionPreference = 'Stop'

Push-Location $PSScriptRoot
try {
    $build = @('build', '--manifest-path', 'src-tauri/Cargo.toml', '--locked',
        '--lib', '--features', 'tauri/custom-protocol', '--message-format', 'json-render-diagnostics')
    if ($Profile -eq 'release') { $build += '--release' }
    if ($Config) { $env:TAURI_CONFIG = Get-Content -Raw -LiteralPath $Config }
    $distribution = $null
    $library = $null
    cargo @build | ForEach-Object {
        $event = ConvertFrom-Json $_
        if ($event.reason -eq 'compiler-message') {
            [Console]::Error.Write($event.message.rendered)
        }
        if ($event.reason -eq 'build-script-executed') {
            foreach ($linked in $event.linked_paths) {
                if (!$linked.StartsWith('native=')) { continue }
                $candidate = $linked.Substring(7)
                if ((Test-Path -LiteralPath (Join-Path $candidate 'libcef.dll')) -and
                    (Test-Path -LiteralPath (Join-Path $candidate 'bootstrap.exe'))) {
                    $distribution = $candidate
                }
            }
        }
        if ($event.reason -eq 'compiler-artifact' -and $event.target.name -eq 'mash_desktop') {
            $library = $event.filenames | Where-Object { $_ -like '*mash_desktop.dll' } |
                Select-Object -First 1
        }
    }
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    if (!$distribution -or !$library) { throw 'Cargo did not report the CEF distribution and desktop DLL.' }

    $env:CEF_PATH = $distribution
    $launcher = Join-Path (Split-Path -Parent $library) 'mash-desktop.exe'
    $module = Join-Path $PSScriptRoot 'src-tauri/binaries/mash-desktop.dll'
    Copy-Item -LiteralPath (Join-Path $distribution 'bootstrap.exe') -Destination $launcher -Force
    Copy-Item -LiteralPath $library -Destination $module -Force

    # CEF requires matching signatures when either member of the pair is signed.
    # Tauri must keep the staged executable bytes intact while bundling.
    $bundle = @('exec', 'tauri', 'bundle', '--ci', '--bundles', 'nsis', '--no-binary-patching')
    if ($Profile -eq 'debug') { $bundle += '--debug' }
    if ($Config) { $bundle += @('--config', $Config) }
    if ($Sign) {
        $signer = Join-Path $PSScriptRoot '../.github/scripts/windows-sign.ps1'
        pwsh -NoProfile -File $signer $launcher $module
        if ($LASTEXITCODE) { exit $LASTEXITCODE }
        $launcherSignature = Get-AuthenticodeSignature -LiteralPath $launcher
        $moduleSignature = Get-AuthenticodeSignature -LiteralPath $module
        if ($launcherSignature.Status -ne 'Valid' -or $moduleSignature.Status -ne 'Valid' -or
            $launcherSignature.SignerCertificate.Thumbprint -ne $moduleSignature.SignerCertificate.Thumbprint) {
            throw 'The CEF launcher and desktop DLL must have the same valid signing certificate.'
        }
        $sign = @{ bundle = @{ windows = @{ signCommand = @{
            cmd = 'pwsh'; args = @('-NoProfile', '-File', $signer, '-PreserveValidSignature', '%1')
        } } } } | ConvertTo-Json -Compress -Depth 8
        $signConfig = Join-Path (Split-Path -Parent $library) 'mash-windows-sign.json'
        [IO.File]::WriteAllText($signConfig, $sign)
        $bundle += @('--config', $signConfig)
    }
    pnpm @bundle
    exit $LASTEXITCODE
} finally {
    Pop-Location
}
