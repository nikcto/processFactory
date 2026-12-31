-- Capture the 0002 contract with psql -XAt -f catalog.sql on an empty,
-- migrated database. Only compare application tables in the current schema.
WITH tables AS (
    SELECT oid, relname FROM pg_class
    WHERE relnamespace = current_schema()::regnamespace AND relkind = 'r'
      AND relname IN ('teams','users','invites','refresh_tokens','projects',
                      'project_sheets','shift_runs','loss_cases','acceptance_checks','seed_history')
), definitions AS (
    SELECT t.relname || '.' || a.attname || ' ' || format_type(a.atttypid, a.atttypmod)
        || CASE WHEN a.attnotnull THEN ' NOT NULL' ELSE '' END
        || COALESCE(' DEFAULT ' || pg_get_expr(d.adbin, d.adrelid), '') AS definition
    FROM tables t JOIN pg_attribute a ON a.attrelid = t.oid
    LEFT JOIN pg_attrdef d ON d.adrelid = t.oid AND d.adnum = a.attnum
    WHERE a.attnum > 0 AND NOT a.attisdropped
    UNION ALL
    SELECT t.relname || ' ' || pg_get_constraintdef(c.oid)
    FROM tables t JOIN pg_constraint c ON c.conrelid = t.oid
    WHERE c.contype IN ('c','u','f','p') AND c.convalidated
    UNION ALL
    SELECT t.relname || ' INDEX ' || split_part(pg_get_indexdef(i.indexrelid), ' USING ', 2)
    FROM tables t JOIN pg_index i ON i.indrelid = t.oid
    WHERE i.indisvalid AND NOT i.indisunique
)
SELECT definition FROM definitions ORDER BY definition COLLATE "C";
