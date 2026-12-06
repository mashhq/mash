CREATE ROLE mash_analytics_reader LOGIN PASSWORD 'mash-reader-test-only'
    NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;
GRANT mash_analytics_reader TO postgres WITH INHERIT TRUE, SET FALSE;
CREATE ROLE mash LOGIN PASSWORD 'mash-owner-test-only'
    NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS;
GRANT mash_analytics_reader TO mash WITH INHERIT TRUE, SET FALSE;

-- Migration tests create additional databases from this template.
\connect template1
\ir ../../../deployment/compose/timescaledb-init.sql
SELECT format('GRANT EXECUTE ON ROUTINE %s TO mash', procedure.oid::regprocedure)
FROM pg_catalog.pg_proc AS procedure
JOIN pg_catalog.pg_depend AS dependency
  ON dependency.classid = 'pg_catalog.pg_proc'::regclass
 AND dependency.objid = procedure.oid AND dependency.deptype = 'e'
JOIN pg_catalog.pg_extension AS extension
  ON dependency.refclassid = 'pg_catalog.pg_extension'::regclass
 AND dependency.refobjid = extension.oid
WHERE extension.extname = 'timescaledb'
\gexec
CREATE DATABASE mash_owner_test OWNER mash;

\connect mash_test
\ir ../../../deployment/compose/timescaledb-init.sql
