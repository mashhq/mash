#!/usr/bin/env bash
# PostgreSQL runs this once when it initializes the stack's history volume.
set -euo pipefail
psql --set ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" <<'SQL'
\getenv reader_password MASH_ANALYTICS_POSTGRES_PASSWORD
\getenv writer_name POSTGRES_USER
CREATE ROLE mash_analytics_reader LOGIN PASSWORD :'reader_password'
    NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;
GRANT mash_analytics_reader TO :"writer_name" WITH INHERIT TRUE, SET FALSE;
\i /etc/mash/timescaledb-init.sql
SQL
