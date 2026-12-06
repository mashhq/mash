-- Run as the database administrator after creating mash_analytics_reader.
CREATE EXTENSION IF NOT EXISTS timescaledb VERSION '2.32.2';

-- Analytical SQL may reach extension routines through explicit qualification.
-- The application owner receives its administrative grants separately.
DO $hardening$
DECLARE routine record;
BEGIN
    FOR routine IN
        SELECT procedure.oid::regprocedure AS signature
        FROM pg_catalog.pg_proc AS procedure
        JOIN pg_catalog.pg_depend AS dependency
          ON dependency.classid = 'pg_catalog.pg_proc'::regclass
         AND dependency.objid = procedure.oid
         AND dependency.deptype = 'e'
        JOIN pg_catalog.pg_extension AS extension
          ON dependency.refclassid = 'pg_catalog.pg_extension'::regclass
         AND dependency.refobjid = extension.oid
        WHERE extension.extname = 'timescaledb'
    LOOP
        EXECUTE format('REVOKE EXECUTE ON ROUTINE %s FROM PUBLIC, mash_analytics_reader',
                       routine.signature);
    END LOOP;
END
$hardening$;
