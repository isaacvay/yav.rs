//! Native `async`, strongly-typed infrastructure adapters (`yav::async_adapters`).
//!
//! Replaces the legacy synchronous [`crate::adapters`] + hidden `block_on_shared`
//! runtime bridge for production workloads. Every method runs directly on the
//! caller's Tokio runtime with zero extra OS threads or `std::thread::scope`.
//!
//! Key improvements over `crate::adapters::DatabaseAdapter`:
//! - Preserves native SQL types (`Null` vs empty `Text`, `Bool`, `I64`, `F64`,
//!   `Bytes`, `Json`, `TimestampEpochMs`).
//! - Connection-bound transactions ([`AsyncTxSession`]) via `sqlx::Transaction`.
//! - First-class async traits for Cache, Distributed Locks, Object Storage, Mail, and LLM.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::ai::ChatMessage;
use crate::distributed_lock::DistributedLock;
use crate::email::EmailMessage;
use crate::storage::ObjectMeta;

/// Boxed `Send` future returned by object-safe async adapter traits.
pub type BoxAsync<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Strongly-typed SQL bind parameter or column value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum SqlValue {
    Null,
    Bool(bool),
    I64(i64),
    F64(f64),
    Text(String),
    Bytes(Vec<u8>),
    Json(serde_json::Value),
    TimestampEpochMs(i64),
}

impl SqlValue {
    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::I64(v) | Self::TimestampEpochMs(v) => Some(*v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }

    /// Render a human-readable string representation suitable for diagnostics or Studio grids.
    #[must_use]
    pub fn display_string(&self) -> String {
        match self {
            Self::Null => "NULL".to_string(),
            Self::Bool(b) => b.to_string(),
            Self::I64(n) => n.to_string(),
            Self::F64(f) => f.to_string(),
            Self::Text(s) => s.clone(),
            Self::Bytes(b) => {
                let mut hex = String::with_capacity(b.len() * 2 + 2);
                hex.push_str("0x");
                for byte in b {
                    use std::fmt::Write;
                    let _ = write!(&mut hex, "{byte:02x}");
                }
                hex
            }
            Self::Json(v) => v.to_string(),
            Self::TimestampEpochMs(ms) => ms.to_string(),
        }
    }
}

impl From<String> for SqlValue {
    fn from(s: String) -> Self {
        Self::Text(s)
    }
}
impl From<&str> for SqlValue {
    fn from(s: &str) -> Self {
        Self::Text(s.to_string())
    }
}
impl From<i64> for SqlValue {
    fn from(v: i64) -> Self {
        Self::I64(v)
    }
}
impl From<i32> for SqlValue {
    fn from(v: i32) -> Self {
        Self::I64(i64::from(v))
    }
}
impl From<f64> for SqlValue {
    fn from(v: f64) -> Self {
        Self::F64(v)
    }
}
impl From<bool> for SqlValue {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}
impl From<Vec<u8>> for SqlValue {
    fn from(v: Vec<u8>) -> Self {
        Self::Bytes(v)
    }
}
impl From<serde_json::Value> for SqlValue {
    fn from(v: serde_json::Value) -> Self {
        Self::Json(v)
    }
}
impl<T: Into<SqlValue>> From<Option<T>> for SqlValue {
    fn from(opt: Option<T>) -> Self {
        match opt {
            Some(v) => v.into(),
            None => Self::Null,
        }
    }
}

/// Ordered typed database row preserving column order and `NULL` distinction.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SqlRow {
    pub columns: BTreeMap<String, SqlValue>,
}

impl SqlRow {
    #[must_use]
    pub fn new(columns: BTreeMap<String, SqlValue>) -> Self {
        Self { columns }
    }

    #[must_use]
    pub fn get(&self, column: &str) -> Option<&SqlValue> {
        self.columns.get(column)
    }

    #[must_use]
    pub fn get_text(&self, column: &str) -> Option<&str> {
        self.columns.get(column).and_then(SqlValue::as_str)
    }

    #[must_use]
    pub fn get_i64(&self, column: &str) -> Option<i64> {
        self.columns.get(column).and_then(SqlValue::as_i64)
    }

    #[must_use]
    pub fn get_bool(&self, column: &str) -> Option<bool> {
        self.columns.get(column).and_then(SqlValue::as_bool)
    }

    #[must_use]
    pub fn column_names(&self) -> Vec<&str> {
        self.columns.keys().map(String::as_str).collect()
    }
}

/// Connection-bound asynchronous transaction handle.
pub trait AsyncTxSession: Send {
    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<u64, String>>;

    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<Vec<SqlRow>, String>>;

    fn commit(self: Box<Self>) -> BoxAsync<'static, Result<(), String>>;
    fn rollback(self: Box<Self>) -> BoxAsync<'static, Result<(), String>>;
}

/// Object-safe native async database driver trait.
pub trait AsyncDatabaseAdapter: Send + Sync {
    fn execute<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<u64, String>>;

    fn query<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<Vec<SqlRow>, String>>;

    fn health_check<'a>(&'a self) -> BoxAsync<'a, bool>;

    fn begin_tx<'a>(&'a self) -> BoxAsync<'a, Result<Box<dyn AsyncTxSession>, String>>;

    /// Optional table list probe used by `yav::studio`.
    fn list_tables<'a>(&'a self) -> BoxAsync<'a, Result<Vec<String>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// Object-safe native async cache backend (Redis, Valkey, Moka, etc.).
pub trait AsyncCacheAdapter: Send + Sync {
    fn get<'a>(&'a self, key: &'a str) -> BoxAsync<'a, Result<Option<String>, String>>;
    fn set<'a>(
        &'a self,
        key: &'a str,
        value: &'a str,
        ttl: Duration,
        tags: &'a [&'a str],
    ) -> BoxAsync<'a, Result<(), String>>;
    fn invalidate_key<'a>(&'a self, key: &'a str) -> BoxAsync<'a, Result<bool, String>>;
    fn invalidate_tag<'a>(&'a self, tag: &'a str) -> BoxAsync<'a, Result<usize, String>>;
}

/// Object-safe native async distributed lock backend.
pub trait AsyncLockBackend: Send + Sync {
    fn try_acquire<'a>(
        &'a self,
        resource: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> BoxAsync<'a, Result<Option<DistributedLock>, String>>;
    fn release<'a>(
        &'a self,
        resource: &'a str,
        token: &'a str,
    ) -> BoxAsync<'a, Result<bool, String>>;
    fn renew<'a>(
        &'a self,
        resource: &'a str,
        token: &'a str,
        ttl: Duration,
    ) -> BoxAsync<'a, Result<bool, String>>;
}

/// Object metadata paired with raw payload bytes returned by [`AsyncStorageAdapter::get_object`].
pub type StoredObject = (ObjectMeta, Vec<u8>);

/// Object-safe native async object storage backend (S3, R2, GCS, local).
pub trait AsyncStorageAdapter: Send + Sync {
    fn put_object<'a>(
        &'a self,
        key: &'a str,
        content_type: &'a str,
        bytes: Vec<u8>,
    ) -> BoxAsync<'a, Result<ObjectMeta, String>>;
    fn get_object<'a>(&'a self, key: &'a str)
        -> BoxAsync<'a, Result<Option<StoredObject>, String>>;
    fn delete_object<'a>(&'a self, key: &'a str) -> BoxAsync<'a, Result<bool, String>>;
}

/// Object-safe native async mail adapter.
pub trait AsyncMailAdapter: Send + Sync {
    fn send_email<'a>(&'a self, message: EmailMessage) -> BoxAsync<'a, Result<String, String>>;
}

/// Object-safe native async LLM & embedding adapter.
pub trait AsyncLlmAdapter: Send + Sync {
    fn complete<'a>(
        &'a self,
        model: &'a str,
        messages: &'a [ChatMessage],
    ) -> BoxAsync<'a, Result<String, String>>;
    fn embed<'a>(&'a self, model: &'a str, text: &'a str)
        -> BoxAsync<'a, Result<Vec<f32>, String>>;
}

// ─────────────────────────────────────────────────────────────────────────────
// Native SQLx SQLite adapter (runs directly on caller's Tokio runtime)
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "sqlite")]
pub struct AsyncSqliteAdapter {
    pool: sqlx::SqlitePool,
}

#[cfg(feature = "sqlite")]
impl AsyncSqliteAdapter {
    pub async fn connect(url: &str) -> Result<Self, String> {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(16)
            .connect(url)
            .await
            .map_err(|e| format!("SQLite connect failed: {e}"))?;
        Ok(Self { pool })
    }

    #[must_use]
    pub fn from_pool(pool: sqlx::SqlitePool) -> Self {
        Self { pool }
    }

    #[must_use]
    pub fn pool(&self) -> &sqlx::SqlitePool {
        &self.pool
    }
}

#[cfg(feature = "sqlite")]
fn bind_sqlite<'q>(
    mut q: sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>,
    params: &'q [SqlValue],
) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments> {
    for p in params {
        q = match p {
            SqlValue::Null => q.bind(Option::<String>::None),
            SqlValue::Bool(b) => q.bind(*b),
            SqlValue::I64(n) | SqlValue::TimestampEpochMs(n) => q.bind(*n),
            SqlValue::F64(f) => q.bind(*f),
            SqlValue::Text(s) => q.bind(s.clone()),
            SqlValue::Bytes(b) => q.bind(b.clone()),
            SqlValue::Json(v) => q.bind(v.to_string()),
        };
    }
    q
}

#[cfg(feature = "sqlite")]
fn sqlite_row_to_typed(row: &sqlx::sqlite::SqliteRow) -> SqlRow {
    use sqlx::{Column, Row, TypeInfo, ValueRef};
    let mut columns = BTreeMap::new();
    for col in row.columns() {
        let name = col.name().to_string();
        let val = match row.try_get_raw(col.ordinal()) {
            Ok(raw) if raw.is_null() => SqlValue::Null,
            Ok(_) => match col.type_info().name() {
                "BOOLEAN" | "BOOL" => row
                    .try_get::<bool, _>(col.ordinal())
                    .map(SqlValue::Bool)
                    .unwrap_or(SqlValue::Null),
                "INTEGER" | "INT" | "BIGINT" => row
                    .try_get::<i64, _>(col.ordinal())
                    .map(SqlValue::I64)
                    .unwrap_or(SqlValue::Null),
                "REAL" | "FLOAT" | "DOUBLE" => row
                    .try_get::<f64, _>(col.ordinal())
                    .map(SqlValue::F64)
                    .unwrap_or(SqlValue::Null),
                "BLOB" => row
                    .try_get::<Vec<u8>, _>(col.ordinal())
                    .map(SqlValue::Bytes)
                    .unwrap_or(SqlValue::Null),
                _ => row
                    .try_get::<String, _>(col.ordinal())
                    .map(SqlValue::Text)
                    .or_else(|_| row.try_get::<i64, _>(col.ordinal()).map(SqlValue::I64))
                    .or_else(|_| row.try_get::<f64, _>(col.ordinal()).map(SqlValue::F64))
                    .or_else(|_| {
                        row.try_get::<Vec<u8>, _>(col.ordinal())
                            .map(SqlValue::Bytes)
                    })
                    .unwrap_or(SqlValue::Null),
            },
            Err(_) => SqlValue::Null,
        };
        columns.insert(name, val);
    }
    SqlRow::new(columns)
}

#[cfg(feature = "sqlite")]
pub struct AsyncSqliteTx {
    tx: sqlx::Transaction<'static, sqlx::Sqlite>,
}

#[cfg(feature = "sqlite")]
impl AsyncTxSession for AsyncSqliteTx {
    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<u64, String>> {
        Box::pin(async move {
            let q = bind_sqlite(sqlx::query(sqlx::AssertSqlSafe(sql)), params);
            q.execute(&mut *self.tx)
                .await
                .map(|r| r.rows_affected())
                .map_err(|e| format!("SQLite tx execute failed: {e}"))
        })
    }

    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<Vec<SqlRow>, String>> {
        Box::pin(async move {
            let q = bind_sqlite(sqlx::query(sqlx::AssertSqlSafe(sql)), params);
            let rows = q
                .fetch_all(&mut *self.tx)
                .await
                .map_err(|e| format!("SQLite tx query failed: {e}"))?;
            Ok(rows.iter().map(sqlite_row_to_typed).collect())
        })
    }

    fn commit(self: Box<Self>) -> BoxAsync<'static, Result<(), String>> {
        Box::pin(async move {
            self.tx
                .commit()
                .await
                .map_err(|e| format!("SQLite tx commit failed: {e}"))
        })
    }

    fn rollback(self: Box<Self>) -> BoxAsync<'static, Result<(), String>> {
        Box::pin(async move {
            self.tx
                .rollback()
                .await
                .map_err(|e| format!("SQLite tx rollback failed: {e}"))
        })
    }
}

#[cfg(feature = "sqlite")]
impl AsyncDatabaseAdapter for AsyncSqliteAdapter {
    fn execute<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<u64, String>> {
        Box::pin(async move {
            let q = bind_sqlite(sqlx::query(sqlx::AssertSqlSafe(sql)), params);
            q.execute(&self.pool)
                .await
                .map(|r| r.rows_affected())
                .map_err(|e| format!("SQLite execute failed: {e}"))
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<Vec<SqlRow>, String>> {
        Box::pin(async move {
            let q = bind_sqlite(sqlx::query(sqlx::AssertSqlSafe(sql)), params);
            let rows = q
                .fetch_all(&self.pool)
                .await
                .map_err(|e| format!("SQLite query failed: {e}"))?;
            Ok(rows.iter().map(sqlite_row_to_typed).collect())
        })
    }

    fn health_check<'a>(&'a self) -> BoxAsync<'a, bool> {
        Box::pin(async move { sqlx::query("SELECT 1").execute(&self.pool).await.is_ok() })
    }

    fn begin_tx<'a>(&'a self) -> BoxAsync<'a, Result<Box<dyn AsyncTxSession>, String>> {
        Box::pin(async move {
            let tx = self
                .pool
                .begin()
                .await
                .map_err(|e| format!("SQLite begin_tx failed: {e}"))?;
            Ok(Box::new(AsyncSqliteTx { tx }) as Box<dyn AsyncTxSession>)
        })
    }

    fn list_tables<'a>(&'a self) -> BoxAsync<'a, Result<Vec<String>, String>> {
        Box::pin(async move {
            let rows = self
                .query(
                    "SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
                    &[],
                )
                .await?;
            Ok(rows
                .into_iter()
                .filter_map(|r| r.get_text("name").map(str::to_string))
                .collect())
        })
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Native SQLx PostgreSQL adapter
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "postgres")]
pub struct AsyncPostgresAdapter {
    pool: sqlx::PgPool,
}

#[cfg(feature = "postgres")]
impl AsyncPostgresAdapter {
    pub async fn connect(url: &str) -> Result<Self, String> {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(32)
            .connect(url)
            .await
            .map_err(|e| format!("PostgreSQL connect failed: {e}"))?;
        Ok(Self { pool })
    }

    #[must_use]
    pub fn from_pool(pool: sqlx::PgPool) -> Self {
        Self { pool }
    }

    #[must_use]
    pub fn pool(&self) -> &sqlx::PgPool {
        &self.pool
    }
}

#[cfg(feature = "postgres")]
fn bind_pg<'q>(
    mut q: sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments>,
    params: &'q [SqlValue],
) -> sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments> {
    for p in params {
        q = match p {
            SqlValue::Null => q.bind(Option::<String>::None),
            SqlValue::Bool(b) => q.bind(*b),
            SqlValue::I64(n) | SqlValue::TimestampEpochMs(n) => q.bind(*n),
            SqlValue::F64(f) => q.bind(*f),
            SqlValue::Text(s) => q.bind(s.clone()),
            SqlValue::Bytes(b) => q.bind(b.clone()),
            SqlValue::Json(v) => q.bind(sqlx::types::Json(v.clone())),
        };
    }
    q
}

#[cfg(feature = "postgres")]
fn pg_row_to_typed(row: &sqlx::postgres::PgRow) -> SqlRow {
    use sqlx::{Column, Row, TypeInfo, ValueRef};
    let mut columns = BTreeMap::new();
    for col in row.columns() {
        let name = col.name().to_string();
        let val = match row.try_get_raw(col.ordinal()) {
            Ok(raw) if raw.is_null() => SqlValue::Null,
            Ok(_) => match col.type_info().name() {
                "BOOL" => row
                    .try_get::<bool, _>(col.ordinal())
                    .map(SqlValue::Bool)
                    .unwrap_or(SqlValue::Null),
                "INT2" => row
                    .try_get::<i16, _>(col.ordinal())
                    .map(|v| SqlValue::I64(i64::from(v)))
                    .unwrap_or(SqlValue::Null),
                "INT4" => row
                    .try_get::<i32, _>(col.ordinal())
                    .map(|v| SqlValue::I64(i64::from(v)))
                    .unwrap_or(SqlValue::Null),
                "INT8" => row
                    .try_get::<i64, _>(col.ordinal())
                    .map(SqlValue::I64)
                    .unwrap_or(SqlValue::Null),
                "FLOAT4" => row
                    .try_get::<f32, _>(col.ordinal())
                    .map(|v| SqlValue::F64(f64::from(v)))
                    .unwrap_or(SqlValue::Null),
                "FLOAT8" => row
                    .try_get::<f64, _>(col.ordinal())
                    .map(SqlValue::F64)
                    .unwrap_or(SqlValue::Null),
                "BYTEA" => row
                    .try_get::<Vec<u8>, _>(col.ordinal())
                    .map(SqlValue::Bytes)
                    .unwrap_or(SqlValue::Null),
                "JSON" | "JSONB" => row
                    .try_get::<sqlx::types::Json<serde_json::Value>, _>(col.ordinal())
                    .map(|j| SqlValue::Json(j.0))
                    .unwrap_or(SqlValue::Null),
                _ => row
                    .try_get::<String, _>(col.ordinal())
                    .map(SqlValue::Text)
                    .unwrap_or(SqlValue::Null),
            },
            Err(_) => SqlValue::Null,
        };
        columns.insert(name, val);
    }
    SqlRow::new(columns)
}

#[cfg(feature = "postgres")]
pub struct AsyncPgTx {
    tx: sqlx::Transaction<'static, sqlx::Postgres>,
}

#[cfg(feature = "postgres")]
impl AsyncTxSession for AsyncPgTx {
    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<u64, String>> {
        Box::pin(async move {
            let q = bind_pg(sqlx::query(sqlx::AssertSqlSafe(sql)), params);
            q.execute(&mut *self.tx)
                .await
                .map(|r| r.rows_affected())
                .map_err(|e| format!("PostgreSQL tx execute failed: {e}"))
        })
    }

    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<Vec<SqlRow>, String>> {
        Box::pin(async move {
            let q = bind_pg(sqlx::query(sqlx::AssertSqlSafe(sql)), params);
            let rows = q
                .fetch_all(&mut *self.tx)
                .await
                .map_err(|e| format!("PostgreSQL tx query failed: {e}"))?;
            Ok(rows.iter().map(pg_row_to_typed).collect())
        })
    }

    fn commit(self: Box<Self>) -> BoxAsync<'static, Result<(), String>> {
        Box::pin(async move {
            self.tx
                .commit()
                .await
                .map_err(|e| format!("PostgreSQL tx commit failed: {e}"))
        })
    }

    fn rollback(self: Box<Self>) -> BoxAsync<'static, Result<(), String>> {
        Box::pin(async move {
            self.tx
                .rollback()
                .await
                .map_err(|e| format!("PostgreSQL tx rollback failed: {e}"))
        })
    }
}

#[cfg(feature = "postgres")]
impl AsyncDatabaseAdapter for AsyncPostgresAdapter {
    fn execute<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<u64, String>> {
        Box::pin(async move {
            let q = bind_pg(sqlx::query(sqlx::AssertSqlSafe(sql)), params);
            q.execute(&self.pool)
                .await
                .map(|r| r.rows_affected())
                .map_err(|e| format!("PostgreSQL execute failed: {e}"))
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<Vec<SqlRow>, String>> {
        Box::pin(async move {
            let q = bind_pg(sqlx::query(sqlx::AssertSqlSafe(sql)), params);
            let rows = q
                .fetch_all(&self.pool)
                .await
                .map_err(|e| format!("PostgreSQL query failed: {e}"))?;
            Ok(rows.iter().map(pg_row_to_typed).collect())
        })
    }

    fn health_check<'a>(&'a self) -> BoxAsync<'a, bool> {
        Box::pin(async move { sqlx::query("SELECT 1").execute(&self.pool).await.is_ok() })
    }

    fn begin_tx<'a>(&'a self) -> BoxAsync<'a, Result<Box<dyn AsyncTxSession>, String>> {
        Box::pin(async move {
            let tx = self
                .pool
                .begin()
                .await
                .map_err(|e| format!("PostgreSQL begin_tx failed: {e}"))?;
            Ok(Box::new(AsyncPgTx { tx }) as Box<dyn AsyncTxSession>)
        })
    }

    fn list_tables<'a>(&'a self) -> BoxAsync<'a, Result<Vec<String>, String>> {
        Box::pin(async move {
            let rows = self
                .query(
                    "SELECT tablename AS name FROM pg_tables WHERE schemaname = 'public' ORDER BY tablename",
                    &[],
                )
                .await?;
            Ok(rows
                .into_iter()
                .filter_map(|r| r.get_text("name").map(str::to_string))
                .collect())
        })
    }
}

/// Split a SQL section into individual statements while respecting `'...'` string
/// literals, `"..."` quoted identifiers, PostgreSQL `$tag$...$tag$` dollar-quoting,
/// `CREATE TRIGGER/FUNCTION/PROCEDURE ... BEGIN ... END;` blocks, `--` line comments,
/// and `/* ... */` blocks.
pub fn split_sql_statements(sql: &str) -> Vec<String> {
    let mut statements = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;
    let mut dollar_tag: Option<Vec<char>> = None;
    let mut compound_depth: usize = 0;

    fn extract_dollar_tag(chars: &[char], start: usize) -> Option<(String, usize)> {
        if chars.get(start) != Some(&'$') {
            return None;
        }
        let mut j = start + 1;
        while j < chars.len() {
            let c = chars[j];
            if c == '$' {
                let tag: String = chars[start..=j].iter().collect();
                return Some((tag, j + 1));
            }
            if !(c.is_ascii_alphanumeric() || c == '_') {
                return None;
            }
            j += 1;
        }
        None
    }

    fn is_ident_char(c: char) -> bool {
        c.is_ascii_alphanumeric() || c == '_'
    }

    fn current_defines_routine(buf: &str) -> bool {
        let lower = buf.to_ascii_lowercase();
        let trimmed = lower.trim_start();
        trimmed.starts_with("create")
            && (trimmed.contains("trigger")
                || trimmed.contains("function")
                || trimmed.contains("procedure"))
    }

    while i < chars.len() {
        let ch = chars[i];
        let next = chars.get(i + 1).copied();

        if in_line_comment {
            if ch == '\n' {
                in_line_comment = false;
                current.push('\n');
            }
            i += 1;
            continue;
        }
        if in_block_comment {
            if ch == '*' && next == Some('/') {
                in_block_comment = false;
                i += 2;
            } else {
                i += 1;
            }
            continue;
        }
        if let Some(ref tag_chars) = dollar_tag {
            if i + tag_chars.len() <= chars.len() && chars[i..i + tag_chars.len()] == tag_chars[..]
            {
                for &tc in tag_chars {
                    current.push(tc);
                }
                i += tag_chars.len();
                dollar_tag = None;
                continue;
            }
            current.push(ch);
            i += 1;
            continue;
        }
        if in_single {
            current.push(ch);
            if ch == '\'' {
                if next == Some('\'') {
                    current.push('\'');
                    i += 2;
                    continue;
                }
                in_single = false;
            }
            i += 1;
            continue;
        }
        if in_double {
            current.push(ch);
            if ch == '"' {
                if next == Some('"') {
                    current.push('"');
                    i += 2;
                    continue;
                }
                in_double = false;
            }
            i += 1;
            continue;
        }

        if ch == '-' && next == Some('-') {
            in_line_comment = true;
            i += 2;
            continue;
        }
        if ch == '/' && next == Some('*') {
            in_block_comment = true;
            i += 2;
            continue;
        }
        if ch == '\'' {
            in_single = true;
            current.push(ch);
            i += 1;
            continue;
        }
        if ch == '"' {
            in_double = true;
            current.push(ch);
            i += 1;
            continue;
        }
        if ch == '$' {
            if let Some((tag, next_i)) = extract_dollar_tag(&chars, i) {
                current.push_str(&tag);
                dollar_tag = Some(tag.chars().collect());
                i = next_i;
                continue;
            }
        }

        // Track compound BEGIN/CASE ... END blocks inside CREATE TRIGGER/FUNCTION/PROCEDURE
        if is_ident_char(ch) && (i == 0 || !is_ident_char(chars[i - 1])) {
            let mut end_idx = i + 1;
            while end_idx < chars.len() && is_ident_char(chars[end_idx]) {
                end_idx += 1;
            }
            let word: String = chars[i..end_idx].iter().collect();
            if current_defines_routine(&current) {
                if word.eq_ignore_ascii_case("begin") || word.eq_ignore_ascii_case("case") {
                    compound_depth += 1;
                } else if word.eq_ignore_ascii_case("end") {
                    compound_depth = compound_depth.saturating_sub(1);
                }
            }
            current.push_str(&word);
            i = end_idx;
            continue;
        }

        if ch == ';' && compound_depth == 0 {
            let trimmed = current.trim().to_string();
            if !trimmed.is_empty() {
                statements.push(trimmed);
            }
            current.clear();
            i += 1;
            continue;
        }
        current.push(ch);
        i += 1;
    }

    let trimmed = current.trim().to_string();
    if !trimmed.is_empty() {
        statements.push(trimmed);
    }
    statements
}

/// Apply all pending SQL migrations asynchronously inside real connection-bound transactions.
///
/// Uses an advisory lock when `postgres_advisory_lock_id` is supplied (PostgreSQL multi-replica safety).
pub async fn run_migrations_async(
    migrator: &crate::db::Migrator,
    db: &dyn AsyncDatabaseAdapter,
    postgres_advisory_lock_id: Option<i64>,
) -> Result<Vec<String>, String> {
    if let Some(lock_id) = postgres_advisory_lock_id {
        db.execute("SELECT pg_advisory_lock($1)", &[SqlValue::I64(lock_id)])
            .await?;
    }
    let result = run_migrations_async_inner(migrator, db).await;
    if let Some(lock_id) = postgres_advisory_lock_id {
        let _ = db
            .execute("SELECT pg_advisory_unlock($1)", &[SqlValue::I64(lock_id)])
            .await;
    }
    result
}

async fn run_migrations_async_inner(
    migrator: &crate::db::Migrator,
    db: &dyn AsyncDatabaseAdapter,
) -> Result<Vec<String>, String> {
    db.execute(
        "CREATE TABLE IF NOT EXISTS _yav_migrations (version TEXT PRIMARY KEY, checksum TEXT NOT NULL, applied_at_epoch BIGINT NOT NULL)",
        &[],
    )
    .await?;

    let existing_rows = db
        .query("SELECT version, checksum FROM _yav_migrations", &[])
        .await?;
    let mut existing = std::collections::HashMap::new();
    for r in existing_rows {
        if let (Some(v), Some(c)) = (r.get_text("version"), r.get_text("checksum")) {
            existing.insert(v.to_string(), c.to_string());
        }
    }

    let discovered = migrator.discover()?;
    let mut newly_applied = Vec::new();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    for m in discovered {
        if let Some(saved_sum) = existing.get(&m.version) {
            if saved_sum != &m.checksum {
                return Err(format!(
                    "Checksum mismatch for already-applied migration '{}'",
                    m.version
                ));
            }
            continue;
        }
        let stmts = split_sql_statements(&m.up_sql);
        let mut tx = db.begin_tx().await?;
        let mut err_opt = None;
        for stmt in &stmts {
            if let Err(e) = tx.execute(stmt, &[]).await {
                err_opt = Some(e);
                break;
            }
        }
        if err_opt.is_none() {
            if let Err(e) = tx
                .execute(
                    "INSERT INTO _yav_migrations (version, checksum, applied_at_epoch) VALUES ($1, $2, $3)",
                    &[
                        SqlValue::Text(m.version.clone()),
                        SqlValue::Text(m.checksum.clone()),
                        SqlValue::I64(now),
                    ],
                )
                .await
            {
                err_opt = Some(e);
            }
        }
        if let Some(err) = err_opt {
            let _ = tx.rollback().await;
            return Err(err);
        }
        tx.commit().await?;
        newly_applied.push(m.version);
    }
    Ok(newly_applied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sql_value_preserves_null_vs_empty_text() {
        assert!(SqlValue::Null.is_null());
        assert_eq!(SqlValue::Null.display_string(), "NULL");
        assert!(!SqlValue::Text(String::new()).is_null());
        assert_eq!(SqlValue::Text(String::new()).as_str(), Some(""));
        assert_eq!(SqlValue::I64(42).as_i64(), Some(42));
        assert_eq!(SqlValue::Bytes(vec![0xde, 0xad]).display_string(), "0xdead");
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn test_async_sqlite_typed_roundtrip_and_tx_rollback() {
        let db = AsyncSqliteAdapter::connect("sqlite::memory:")
            .await
            .unwrap();
        assert!(db.health_check().await);
        db.execute(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT, note TEXT, score REAL)",
            &[],
        )
        .await
        .unwrap();
        db.execute(
            "INSERT INTO items (id, name, note, score) VALUES ($1, $2, $3, $4)",
            &[
                SqlValue::I64(1),
                SqlValue::Text("alpha".into()),
                SqlValue::Null,
                SqlValue::F64(9.5),
            ],
        )
        .await
        .unwrap();

        // Roll back second row inside real connection-bound transaction.
        let mut tx = db.begin_tx().await.unwrap();
        tx.execute(
            "INSERT INTO items (id, name, note, score) VALUES ($1, $2, $3, $4)",
            &[
                SqlValue::I64(2),
                SqlValue::Text("rolled-back".into()),
                SqlValue::Text(String::new()),
                SqlValue::F64(1.0),
            ],
        )
        .await
        .unwrap();
        tx.rollback().await.unwrap();

        let rows = db
            .query("SELECT id, name, note, score FROM items", &[])
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get_i64("id"), Some(1));
        assert_eq!(rows[0].get_text("name"), Some("alpha"));
        assert_eq!(rows[0].get("note"), Some(&SqlValue::Null));

        let tables = db.list_tables().await.unwrap();
        assert_eq!(tables, vec!["items".to_string()]);
    }
}
