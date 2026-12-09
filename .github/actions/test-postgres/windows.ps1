$ErrorActionPreference = 'Stop'

# The runner supplies PostgreSQL 17; fail if it changes its major version.
# The service itself runs PostgreSQL 19 (the Compose stack's image and the
# native runtime's build), and the Linux jobs test against 19. This job stays
# on the runner's own 17 on purpose: Windows users run the service in the
# Linux container, so what this job checks is the client and the Rust code on
# Windows, not a PostgreSQL that anyone runs there.
# https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md
$pgConfig = Join-Path $env:PGBIN 'pg_config.exe'
$version = & $pgConfig --version
if ($LASTEXITCODE -ne 0 -or $version -notmatch '^PostgreSQL 17\.') {
    throw "Mash's history tests require PostgreSQL 17, found $version"
}
$service = @(Get-Service 'postgresql-*')
if ($service.Count -ne 1) { throw 'Expected one runner PostgreSQL service' }
if ($service[0].Status -ne 'Running') {
    Set-Service $service[0].Name -StartupType Manual
    Start-Service $service[0].Name
}

$psql = Join-Path $env:PGBIN 'psql.exe'
$env:PGPASSWORD = 'root'
& $psql -h 127.0.0.1 -U postgres -v ON_ERROR_STOP=1 -c "ALTER USER postgres PASSWORD 'mash-test-only'"
if ($LASTEXITCODE -ne 0) { throw 'PostgreSQL runner initialization failed' }
$env:PGPASSWORD = 'mash-test-only'
& "$env:PGBIN/createdb.exe" -h 127.0.0.1 -U postgres mash_test
if ($LASTEXITCODE -ne 0) { throw 'Cannot create disposable test database' }
& $psql -h 127.0.0.1 -U postgres -d mash_test -v ON_ERROR_STOP=1 -f "$PSScriptRoot/bootstrap.sql"
if ($LASTEXITCODE -ne 0) { throw 'Cannot initialize the analytical roles' }
'MASH_TEST_POSTGRES_URL=postgresql://postgres:mash-test-only@127.0.0.1:5432/mash_test' >> $env:GITHUB_ENV
'MASH_TEST_POSTGRES_ADMIN_URL=postgresql://postgres:mash-test-only@127.0.0.1:5432/mash_test' >> $env:GITHUB_ENV
'MASH_TEST_ANALYTICS_POSTGRES_URL=postgresql://mash_analytics_reader:mash-reader-test-only@127.0.0.1:5432/mash_test' >> $env:GITHUB_ENV
'MASH_TEST_SCHEMA_OWNER_URL=postgresql://mash:mash-owner-test-only@127.0.0.1:5432/mash_owner_test' >> $env:GITHUB_ENV
