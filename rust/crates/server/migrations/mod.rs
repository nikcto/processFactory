//! One transaction owns both the baseline decision and SQLx bookkeeping.
use sqlx::{
    Error, PgConnection, PgPool, SqlStr,
    migrate::{Migrate, Migration, MigrationType},
};

const HISTORY: &str = "_sqlx_migrations";
const BASELINE: usize = 2;
const REVISIONS: &[(&str, &str)] = &[
    ("initial schema", include_str!("0001_initial_schema.sql")),
    (
        "fractional run facts",
        include_str!("0002_fractional_run_facts.sql"),
    ),
];
const STAMP: &str = "CREATE TABLE alembic_version(version_num varchar(32) PRIMARY KEY);
                     INSERT INTO alembic_version VALUES ('0002');";

fn revisions() -> Vec<Migration> {
    REVISIONS
        .iter()
        .enumerate()
        .map(|(i, &(name, sql))| {
            Migration::new(
                i as i64 + 1,
                name.into(),
                MigrationType::Simple,
                SqlStr::from_static(sql),
                false,
            )
        })
        .collect()
}

// Replaying pg_get_constraintdef (as pg_dump does) can move the text[] cast
// to each varchar element. Derive the only permitted alternate spelling from
// the bundled catalog, never by simplifying untrusted database expressions.
fn restored_check(expected: &str) -> Option<String> {
    let (prefix, values) = expected.split_once(" = ANY ((ARRAY[")?;
    let values = values.strip_suffix("])::text[])))")?;
    let elements = values
        .split(", ")
        .map(|value| format!("({value})::text"))
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!("{prefix} = ANY (ARRAY[{elements}])))"))
}

async fn verify_baseline(conn: &mut PgConnection) -> Result<(), Error> {
    let definitions: Vec<String> = sqlx::query_scalar(include_str!("catalog.sql"))
        .fetch_all(conn)
        .await?;
    let expected_catalog = include_str!("0002.catalog");
    // Columns alone use a table.column prefix. Additional indexes are harmless,
    // but an unrecognized required column can make every application insert fail.
    let column = |line: &str| {
        line.split(' ')
            .next()
            .is_some_and(|name| name.contains('.'))
    };
    if definitions.iter().filter(|line| column(line)).count()
        != expected_catalog.lines().filter(|line| column(line)).count()
    {
        return Err(Error::Protocol("Unexpected 0002 column set".into()));
    }
    let contains = |expected: &str| {
        definitions
            .binary_search_by(|line| line.as_str().cmp(expected))
            .is_ok()
    };
    for expected in expected_catalog.lines() {
        if !contains(expected) && !restored_check(expected).as_deref().is_some_and(contains) {
            return Err(Error::Protocol(format!(
                "Incomplete 0002 schema, expected {expected}"
            )));
        }
    }
    Ok(())
}

pub async fn migrate(pool: &PgPool, lock: i64) -> Result<(), Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(lock)
        .execute(&mut *tx)
        .await?;
    let legacy:bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM pg_class WHERE relnamespace=current_schema()::regnamespace AND relname='alembic_version')").fetch_one(&mut *tx).await?;
    if legacy {
        let versions: Vec<String> =
            sqlx::query_scalar("SELECT version_num FROM alembic_version LIMIT 2")
                .fetch_all(&mut *tx)
                .await?;
        if versions != ["0002"] {
            return Err(Error::Protocol("Expected one Alembic revision 0002".into()));
        }
    }
    let revisions = revisions();
    tx.ensure_migrations_table(HISTORY).await?;
    let applied = tx.list_applied_migrations(HISTORY).await?;
    if !legacy && !applied.is_empty() {
        return Err(Error::Protocol(
            "Missing Alembic marker for SQLx history".into(),
        ));
    }
    if tx.dirty_version(HISTORY).await?.is_some()
        || applied.len() > revisions.len()
        || (!applied.is_empty() && applied.len() < BASELINE)
        || applied
            .iter()
            .zip(&revisions)
            .any(|(a, r)| a.version != r.version || a.checksum != r.checksum)
    {
        return Err(Error::Protocol(
            "Unknown, incomplete or modified SQLx history".into(),
        ));
    }
    if applied.is_empty() {
        if legacy {
            verify_baseline(&mut tx).await?;
            for revision in &revisions[..BASELINE] {
                tx.skip(HISTORY, revision).await?;
            }
        } else {
            let occupied:bool=sqlx::query_scalar("SELECT EXISTS(SELECT FROM pg_class WHERE relnamespace=current_schema()::regnamespace AND relname IN ('teams','users','invites','refresh_tokens','projects','project_sheets','shift_runs','loss_cases','acceptance_checks','seed_history'))").fetch_one(&mut *tx).await?;
            if occupied {
                return Err(Error::Protocol("Unversioned application tables".into()));
            }
            for revision in &revisions[..BASELINE] {
                tx.apply(HISTORY, revision).await?;
            }
            verify_baseline(&mut tx).await?;
            // A rollback to the legacy API must also recognize a fresh SQLx installation.
            sqlx::raw_sql(STAMP).execute(&mut *tx).await?;
        }
    } else if applied.len() == BASELINE {
        verify_baseline(&mut tx).await?;
    }
    for revision in &revisions[applied.len().max(BASELINE)..] {
        tx.apply(HISTORY, revision).await?;
    }
    tx.commit().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::{AssertSqlSafe, postgres::PgConnectOptions};

    #[test]
    fn restored_spelling_only_for_the_four_enum_checks() {
        let restored: Vec<_> = include_str!("0002.catalog")
            .lines()
            .filter_map(restored_check)
            .collect();
        assert_eq!(restored.len(), 4);
        assert_eq!(
            restored[1],
            "loss_cases CHECK (((status)::text = ANY (ARRAY[('draft'::character varying)::text, ('applied'::character varying)::text])))"
        );
    }

    #[tokio::test]
    #[ignore = "requires PF_MIGRATION_TEST_URL with permission to create a disposable schema"]
    async fn postgres_baseline() -> Result<(), Error> {
        let options = std::env::var("PF_MIGRATION_TEST_URL")
            .unwrap()
            .parse::<PgConnectOptions>()?;
        let admin = PgPool::connect_with(options.clone()).await?;
        let schema = format!("pf_migrate_{}", uuid::Uuid::new_v4().simple());
        sqlx::query(AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
            .execute(&admin)
            .await?;
        let pool = PgPool::connect_with(options.options([("search_path", &schema)])).await?;
        let lock = 7130001;
        tokio::try_join!(migrate(&pool, lock), migrate(&pool, lock))?;
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
            .fetch_one(&pool)
            .await?;
        assert_eq!(count, 2);
        sqlx::query("DELETE FROM alembic_version")
            .execute(&pool)
            .await?;
        assert!(migrate(&pool, lock).await.is_err());
        sqlx::query("DROP TABLE alembic_version")
            .execute(&pool)
            .await?;
        assert!(migrate(&pool, lock).await.is_err());
        sqlx::raw_sql(STAMP).execute(&pool).await?;
        const DOWN2: &str = include_str!("rollback/0002_fractional_run_facts.sql");
        const DOWN1: &str = include_str!("rollback/0001_initial_schema.sql");
        sqlx::raw_sql(DOWN2).execute(&pool).await?;
        assert!(migrate(&pool, lock).await.is_err());
        sqlx::raw_sql(DOWN1).execute(&pool).await?;
        // Legacy installation with a real fractional fact and no SQLx history.
        for (_, ddl) in REVISIONS.iter().take(BASELINE) {
            sqlx::raw_sql(*ddl).execute(&pool).await?;
        }
        sqlx::raw_sql(STAMP).execute(&pool).await?;
        sqlx::query("ALTER TABLE projects ADD COLUMN external_id text NOT NULL")
            .execute(&pool)
            .await?;
        assert!(migrate(&pool, lock).await.is_err());
        sqlx::query("ALTER TABLE projects DROP COLUMN external_id")
            .execute(&pool)
            .await?;
        sqlx::raw_sql("INSERT INTO teams (id,code,title) VALUES(gen_random_uuid(),'code','title');
          INSERT INTO projects(id,team_id,name,template_code,active_sheet_id) SELECT gen_random_uuid(),id,'p','empty','s' FROM teams;
          INSERT INTO shift_runs(id,project_id,sheet_key,project_version,engine_version,schema_version,input_hash,input_snapshot_jsonb,valid_output,nzp_qty,nzp_rub,total_cost_rub,revenue_rub,profit_rub,marks_jsonb,summary_jsonb)
          SELECT gen_random_uuid(),id,'s',1,'x',2,'h','{}',1.000000000000000001,0,0,0,0,0,'[]','{}' FROM projects;
          ALTER TABLE users RENAME COLUMN login TO missing_login;").execute(&pool).await?;
        assert!(migrate(&pool, lock).await.is_err());
        let empty: bool = sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NULL")
            .fetch_one(&pool)
            .await?;
        assert!(empty);
        sqlx::query("ALTER TABLE users RENAME COLUMN missing_login TO login")
            .execute(&pool)
            .await?;
        // The original DDL passed on fresh installation above. Reparse the
        // same four definitions exactly as a PostgreSQL archive restore does.
        sqlx::raw_sql(
            "DO $$ DECLARE item record; BEGIN
                FOR item IN SELECT conrelid::regclass AS tbl, conname, pg_get_constraintdef(oid) AS ddl
                    FROM pg_constraint WHERE connamespace = current_schema()::regnamespace
                    AND contype = 'c' AND pg_get_constraintdef(oid) LIKE '% = ANY (%'
                LOOP
                    EXECUTE format('ALTER TABLE %s DROP CONSTRAINT %I, ADD CONSTRAINT %I %s',
                        item.tbl, item.conname, item.conname, item.ddl);
                END LOOP;
            END $$;",
        )
        .execute(&pool)
        .await?;
        let restored: Vec<String> = sqlx::query_scalar(include_str!("catalog.sql"))
            .fetch_all(&pool)
            .await?;
        for check in include_str!("0002.catalog")
            .lines()
            .filter_map(restored_check)
        {
            assert!(restored.contains(&check), "expected restored {check}");
        }
        let mut drift = pool.begin().await?;
        sqlx::query("ALTER TABLE loss_cases DROP CONSTRAINT loss_cases_status_check,
            ADD CHECK (status::text = ANY (ARRAY[('draft'::varchar)::text, ('applied'::varchar)::text, ('archived'::varchar)::text]))")
            .execute(&mut *drift).await?;
        assert!(
            matches!(verify_baseline(&mut drift).await, Err(Error::Protocol(message))
            if message.contains("expected loss_cases CHECK"))
        );
        drift.rollback().await?;
        migrate(&pool, lock).await?;
        migrate(&pool, lock).await?;
        let mut conn = pool.acquire().await?;
        assert!(sqlx::raw_sql(DOWN2).execute(&mut *conn).await.is_err());
        sqlx::query("ROLLBACK").execute(&mut *conn).await?;
        let fact: String = sqlx::query_scalar("SELECT valid_output::text FROM shift_runs")
            .fetch_one(&mut *conn)
            .await?;
        assert_eq!(fact, "1.000000000000000001");
        drop(conn);
        sqlx::query("UPDATE _sqlx_migrations SET success=false WHERE version=2")
            .execute(&pool)
            .await?;
        assert!(migrate(&pool, lock).await.is_err());
        pool.close().await;
        sqlx::query(AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
            .execute(&admin)
            .await?;
        Ok(())
    }
}
