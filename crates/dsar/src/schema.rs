//! Live-schema introspection: which tables exist and how a row belongs to a learner.

use std::collections::{BTreeMap, BTreeSet};

use sqlx::PgConnection;

use crate::DsarError;

/// How a table's rows are tied to one learner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The `users` table itself (`id`).
    UserId,
    /// A `user_id` column.
    UserColumn,
    /// An `attempt_id` column (rows of the learner's attempts).
    Attempt,
    /// A `conversation_id` column (rows of the learner's conversations).
    Conversation,
}

impl Scope {
    /// SQL predicate. Binds: `$1` user id, `$2` attempt ids, `$3` conversation ids
    /// (all three are always referenced so one bind list fits every table).
    pub(crate) fn predicate(self) -> &'static str {
        match self {
            Scope::UserId => {
                "id = $1::uuid AND cardinality($2::uuid[]) >= 0 AND cardinality($3::uuid[]) >= 0"
            }
            Scope::UserColumn => {
                "user_id = $1::uuid AND cardinality($2::uuid[]) >= 0 AND cardinality($3::uuid[]) >= 0"
            }
            Scope::Attempt => {
                "attempt_id = ANY($2::uuid[]) AND $1::uuid IS NOT NULL AND cardinality($3::uuid[]) >= 0"
            }
            Scope::Conversation => {
                "conversation_id = ANY($3::uuid[]) AND $1::uuid IS NOT NULL AND cardinality($2::uuid[]) >= 0"
            }
        }
    }
}

/// Columns of every table in the current schema.
#[derive(Debug, Default)]
pub(crate) struct Schema {
    cols: BTreeMap<String, BTreeSet<String>>,
}

impl Schema {
    pub(crate) async fn load(conn: &mut PgConnection) -> Result<Self, DsarError> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT c.table_name::text, c.column_name::text
               FROM information_schema.columns c
               JOIN information_schema.tables t
                 ON t.table_schema = c.table_schema AND t.table_name = c.table_name
              WHERE c.table_schema = current_schema() AND t.table_type = 'BASE TABLE'",
        )
        .fetch_all(conn)
        .await
        .map_err(crate::repo::db)?;
        let mut cols: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (t, c) in rows {
            cols.entry(t).or_default().insert(c);
        }
        Ok(Self { cols })
    }

    pub(crate) fn has_table(&self, t: &str) -> bool {
        self.cols.contains_key(t)
    }

    pub(crate) fn has_column(&self, t: &str, c: &str) -> bool {
        self.cols.get(t).is_some_and(|s| s.contains(c))
    }

    /// How `table` is tied to a learner, or `None` when it cannot be (no known column).
    pub(crate) fn scope(&self, table: &str) -> Option<Scope> {
        if table == "users" {
            return Some(Scope::UserId);
        }
        if self.has_column(table, "user_id") {
            Some(Scope::UserColumn)
        } else if self.has_column(table, "attempt_id") {
            Some(Scope::Attempt)
        } else if self.has_column(table, "conversation_id") {
            Some(Scope::Conversation)
        } else {
            None
        }
    }

    /// Every table with a column called `col`.
    pub(crate) fn tables_with(&self, col: &str) -> Vec<String> {
        self.cols
            .iter()
            .filter(|(_, c)| c.contains(col))
            .map(|(t, _)| t.clone())
            .collect()
    }

    /// Table names (for tests).
    #[allow(dead_code)]
    pub(crate) fn tables(&self) -> impl Iterator<Item = &String> {
        self.cols.keys()
    }
}

/// The ids that child-table scopes bind: attempts and conversations of the learner.
#[derive(Debug, Default, Clone)]
pub(crate) struct Ids {
    pub attempts: Vec<uuid::Uuid>,
    pub conversations: Vec<uuid::Uuid>,
}

impl Ids {
    pub(crate) async fn load(
        conn: &mut PgConnection,
        schema: &Schema,
        user: uuid::Uuid,
    ) -> Result<Self, DsarError> {
        let mut ids = Ids::default();
        if schema.has_table("attempts") {
            ids.attempts = sqlx::query_scalar("SELECT id FROM attempts WHERE user_id = $1")
                .bind(user)
                .fetch_all(&mut *conn)
                .await
                .map_err(crate::repo::db)?;
        }
        if schema.has_table("conversations") && schema.has_column("conversations", "user_id") {
            ids.conversations =
                sqlx::query_scalar("SELECT id FROM conversations WHERE user_id = $1")
                    .bind(user)
                    .fetch_all(&mut *conn)
                    .await
                    .map_err(crate::repo::db)?;
        }
        Ok(ids)
    }
}
