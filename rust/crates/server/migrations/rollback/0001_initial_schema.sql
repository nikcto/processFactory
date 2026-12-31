-- Manual teardown only for an empty installation after reverting revision 0002.
BEGIN;
SELECT pg_advisory_xact_lock(7130001);
LOCK TABLE teams, users, invites, refresh_tokens, projects, project_sheets,
    shift_runs, loss_cases, acceptance_checks, seed_history IN ACCESS EXCLUSIVE MODE;
DO $$
BEGIN
    IF (SELECT array_agg(version_num::text) FROM alembic_version) IS DISTINCT FROM ARRAY['0001']
        OR (SELECT array_agg(version) FROM _sqlx_migrations) IS DISTINCT FROM ARRAY[1]::bigint[]
        OR EXISTS (SELECT FROM teams) OR EXISTS (SELECT FROM seed_history) THEN
        RAISE EXCEPTION 'Only empty baseline 0001 may be removed';
    END IF;
END $$;
DROP TABLE seed_history, acceptance_checks, loss_cases, shift_runs, project_sheets,
    projects, refresh_tokens, invites, users, teams, alembic_version, _sqlx_migrations;
COMMIT;
