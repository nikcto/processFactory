-- Manual rollback only. Keep the legacy marker and SQLx ledger consistent.
BEGIN;
SELECT pg_advisory_xact_lock(7130001);
LOCK TABLE shift_runs IN ACCESS EXCLUSIVE MODE;
DO $$
BEGIN
  IF (SELECT array_agg(version_num::text) FROM alembic_version) IS DISTINCT FROM ARRAY['0002']
      OR (SELECT array_agg(version ORDER BY version) FROM _sqlx_migrations) IS DISTINCT FROM ARRAY[1,2]::bigint[]
      OR EXISTS (SELECT FROM _sqlx_migrations WHERE NOT success) THEN
    RAISE EXCEPTION 'Expected complete baseline 0002';
  END IF;
  IF EXISTS (SELECT FROM shift_runs WHERE
    valid_output <> trunc(valid_output) OR valid_output NOT BETWEEN 0 AND 2147483647
    OR nzp_qty <> trunc(nzp_qty) OR nzp_qty NOT BETWEEN 0 AND 2147483647
    OR vpp_min <> trunc(vpp_min,2) OR vpp_min NOT BETWEEN 0 AND 99999999.99
    OR bottleneck_load_pct <> trunc(bottleneck_load_pct,2)
    OR bottleneck_load_pct NOT BETWEEN 0 AND 999999.99) THEN
    RAISE EXCEPTION 'Rollback would lose precision in stored facts';
  END IF;
END $$;
ALTER TABLE shift_runs
    ALTER COLUMN valid_output TYPE integer USING valid_output::integer,
    ALTER COLUMN nzp_qty TYPE integer USING nzp_qty::integer,
    ALTER COLUMN vpp_min TYPE numeric(10,2),
    ALTER COLUMN bottleneck_load_pct TYPE numeric(8,2);
UPDATE alembic_version SET version_num='0001';
DELETE FROM _sqlx_migrations WHERE version=2;
COMMIT;
