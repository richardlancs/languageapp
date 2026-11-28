//! Postgres persistence for Clearspeak.
//!
//! Owns: sqlx repositories and the schema migrations in `crates/store/migrations`.
//! Migrations are embedded ([`MIGRATOR`]) and applied by the api-gateway on start
//! (or with `sqlx migrate run --source crates/store/migrations`).
//! The ER diagram lives in `docs/03-database-schema.md`.
//!
//! Repositories are free functions over any [`sqlx::PgExecutor`], so callers pass
//! either the pool or `&mut *tx` inside a transaction. Queries are runtime-checked
//! (`sqlx::query_as`) and covered by the integration tests in `tests/`; domain-typed
//! columns are cast to `text` / `text[]` in SQL so they decode as plain strings.

#![forbid(unsafe_code)]

pub mod repo;

pub use sqlx::{PgPool, Postgres, Transaction};

/// The embedded schema migrations.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// Errors from the store.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// A unique constraint was violated (constraint name, if known).
    #[error("unique violation on {0}")]
    UniqueViolation(String),
    /// Any other database error.
    #[error(transparent)]
    Db(sqlx::Error),
    /// Migration failure.
    #[error(transparent)]
    Migrate(#[from] sqlx::migrate::MigrateError),
    /// A stored JSON document did not decode.
    #[error("corrupt stored json: {0}")]
    Json(#[from] serde_json::Error),
}

impl From<sqlx::Error> for StoreError {
    fn from(e: sqlx::Error) -> Self {
        if let sqlx::Error::Database(db) = &e {
            if db.code().as_deref() == Some("23505") {
                return StoreError::UniqueViolation(db.constraint().unwrap_or_default().to_owned());
            }
        }
        StoreError::Db(e)
    }
}

/// Result alias for store calls.
pub type StoreResult<T> = Result<T, StoreError>;

/// Connect a pool to `database_url`.
pub async fn connect(database_url: &str, max_connections: u32) -> StoreResult<PgPool> {
    Ok(sqlx::postgres::PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect(database_url)
        .await?)
}

/// Apply all pending migrations.
pub async fn migrate(pool: &PgPool) -> StoreResult<()> {
    MIGRATOR.run(pool).await?;
    Ok(())
}
