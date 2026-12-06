$ErrorActionPreference = 'Stop'

# The runner supplies PostgreSQL 17 and OpenSSL 3. Pin the extension package
# independently and fail if the runner changes its PostgreSQL major version.
# https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md
$pgConfig = Join-Path $env:PGBIN 'pg_config.exe'
$version = & $pgConfig --version
if ($LASTEXITCODE -ne 0 -or $version -notmatch '^PostgreSQL 17\.') {
    throw "TimescaleDB test package requires PostgreSQL 17, found $version"
}
$libraryDirectory = & $pgConfig --pkglibdir
if ($LASTEXITCODE -ne 0) { throw 'Cannot locate PostgreSQL libraries' }
$shareDirectory = & $pgConfig --sharedir
if ($LASTEXITCODE -ne 0) { throw 'Cannot locate PostgreSQL extension files' }
$service = @(Get-Service 'postgresql-*')
if ($service.Count -ne 1) { throw 'Expected one runner PostgreSQL service' }

$packageDirectory = Join-Path $env:RUNNER_TEMP 'mash-timescaledb'
New-Item -ItemType Directory -Force $packageDirectory | Out-Null
$archive = Join-Path $packageDirectory 'timescaledb.zip'
$release = 'https://github.com/timescale/timescaledb/releases/download/2.32.2'
Invoke-WebRequest "$release/timescaledb-postgresql-17-windows-amd64.zip" -OutFile $archive
$expected = '5720fe928d8a5b4750e5a25c35e641a9d5f46117629b8bbb77ad31c5e65949c4'
if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne $expected) {
    throw 'TimescaleDB release checksum mismatch'
}
Expand-Archive $archive -DestinationPath $packageDirectory
$package = Join-Path $packageDirectory 'timescaledb'
if ($service[0].Status -ne 'Stopped') { Stop-Service $service[0].Name }
Copy-Item "$package/*.dll" $libraryDirectory
Copy-Item "$package/*.control" (Join-Path $shareDirectory 'extension')
Copy-Item "$package/*.sql" (Join-Path $shareDirectory 'extension')
Set-Service $service[0].Name -StartupType Manual
Start-Service $service[0].Name

$psql = Join-Path $env:PGBIN 'psql.exe'
$env:PGPASSWORD = 'root'
& $psql -h 127.0.0.1 -U postgres -v ON_ERROR_STOP=1 -c "ALTER USER postgres PASSWORD 'mash-test-only'"
if ($LASTEXITCODE -ne 0) { throw 'PostgreSQL runner initialization failed' }
$env:PGPASSWORD = 'mash-test-only'
$preload = & $psql -h 127.0.0.1 -U postgres -Atqc 'SHOW shared_preload_libraries'
if ($LASTEXITCODE -ne 0) { throw 'Cannot read PostgreSQL preload configuration' }
$libraries = @($preload -split ',' | Where-Object { $_ -ne '' }) + @('timescaledb')
$libraries = (($libraries | Select-Object -Unique) -join ',').Replace("'", "''")
foreach ($setting in @(
    "shared_preload_libraries = '$libraries'",
    "timescaledb.telemetry_level = 'off'",
    'max_worker_processes = 16',
    'timescaledb.max_background_workers = 4'
)) {
    & $psql -h 127.0.0.1 -U postgres -v ON_ERROR_STOP=1 -c "ALTER SYSTEM SET $setting"
    if ($LASTEXITCODE -ne 0) { throw "Cannot configure $setting" }
}
Restart-Service $service[0].Name
& "$env:PGBIN/createdb.exe" -h 127.0.0.1 -U postgres mash_test
if ($LASTEXITCODE -ne 0) { throw 'Cannot create disposable test database' }
& $psql -h 127.0.0.1 -U postgres -d mash_test -v ON_ERROR_STOP=1 -f "$PSScriptRoot/bootstrap.sql"
if ($LASTEXITCODE -ne 0) { throw 'Cannot initialize TimescaleDB and analytical roles' }
'MASH_TEST_POSTGRES_URL=postgresql://postgres:mash-test-only@127.0.0.1:5432/mash_test' >> $env:GITHUB_ENV
'MASH_TEST_POSTGRES_ADMIN_URL=postgresql://postgres:mash-test-only@127.0.0.1:5432/mash_test' >> $env:GITHUB_ENV
'MASH_TEST_ANALYTICS_POSTGRES_URL=postgresql://mash_analytics_reader:mash-reader-test-only@127.0.0.1:5432/mash_test' >> $env:GITHUB_ENV
'MASH_TEST_SCHEMA_OWNER_URL=postgresql://mash:mash-owner-test-only@127.0.0.1:5432/mash_owner_test' >> $env:GITHUB_ENV
