-- Exact legacy Alembic revision 0002; preserves submitted facts without rounding.
ALTER TABLE shift_runs
    ALTER COLUMN valid_output TYPE NUMERIC(38,18) USING valid_output::numeric(38,18),
    ALTER COLUMN nzp_qty TYPE NUMERIC(38,18) USING nzp_qty::numeric(38,18),
    ALTER COLUMN vpp_min TYPE NUMERIC(38,18) USING vpp_min::numeric(38,18),
    ALTER COLUMN bottleneck_load_pct TYPE NUMERIC(38,18) USING bottleneck_load_pct::numeric(38,18);
