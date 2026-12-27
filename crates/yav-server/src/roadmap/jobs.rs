//! Durable background jobs backed by a real [`DatabaseAdapter`] (feature `durable-jobs`).
//!
//! Unlike the in-memory [`crate::jobs::JobQueue`], every state transition here
//! is a SQL statement. No method reports success unless the underlying adapter
//! confirms the write. All columns are `TEXT` and bind parameters are strings,
//! so the same schema works on both SQLite and PostgreSQL.

#![cfg(feature = "durable-jobs")]

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crate::adapters::DatabaseAdapter;

static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(1);

fn now_epoch() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn new_job_id() -> String {
    format!(
        "job_{}_{}",
        now_epoch(),
        NEXT_JOB_ID.fetch_add(1, Ordering::Relaxed)
    )
}

/// A row claimed by a worker from `yav_jobs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DurableJob {
    pub id: String,
    pub name: String,
    pub payload: String,
    /// Attempt number of this claim (1-based).
    pub attempts: u32,
}

/// Durable FIFO job queue on top of `yav_jobs`.
///
/// Claiming is optimistic: a job is selected, then claimed with a conditional
/// `UPDATE ... WHERE status = 'pending'`. If another worker won the race, the
/// queue re-selects; a bounded number of retries keeps this lock-free and
/// portable across SQL backends (no `RETURNING` / transaction requirement).
pub struct SqliteJobQueue {
    adapter: Arc<dyn DatabaseAdapter>,
}

impl SqliteJobQueue {
    pub fn new(adapter: Arc<dyn DatabaseAdapter>) -> Self {
        Self { adapter }
    }

    /// Create the `yav_jobs` table if it does not exist yet.
    pub fn ensure_schema(&self) -> Result<(), String> {
        self.adapter.execute(
            "CREATE TABLE IF NOT EXISTS yav_jobs (\
             id TEXT PRIMARY KEY, \
             name TEXT NOT NULL, \
             payload TEXT NOT NULL, \
             status TEXT NOT NULL, \
             attempts TEXT NOT NULL, \
             run_at TEXT NOT NULL, \
             claimed_by TEXT NOT NULL, \
             updated_at TEXT NOT NULL\
             )",
            &[],
        )?;
        Ok(())
    }

    /// Insert a new pending job and return its generated id.
    pub fn enqueue(
        &self,
        name: impl Into<String>,
        payload: impl Into<String>,
    ) -> Result<String, String> {
        let id = new_job_id();
        let now = now_epoch().to_string();
        let name = name.into();
        let payload = payload.into();
        self.adapter.execute(
            "INSERT INTO yav_jobs \
             (id, name, payload, status, attempts, run_at, claimed_by, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            &[
                id.clone(),
                name,
                payload,
                "pending".to_string(),
                "0".to_string(),
                now.clone(),
                String::new(),
                now,
            ],
        )?;
        Ok(id)
    }

    /// Claim the next runnable job, propagating any SQL error.
    ///
    /// This is the honest counterpart of [`Self::claim`]: callers that need to
    /// distinguish "no job available" from "database failed" should use it.
    pub fn try_claim(&self, worker_id: &str) -> Result<Option<DurableJob>, String> {
        const MAX_RACES: usize = 8;
        let now = now_epoch();

        for _ in 0..MAX_RACES {
            let rows = self.adapter.query_rows(
                "SELECT id, name, payload, attempts FROM yav_jobs \
                 WHERE status = 'pending' AND run_at <= $1 \
                 ORDER BY run_at ASC LIMIT 1",
                &[now.to_string()],
            )?;

            let Some(row) = rows.into_iter().next() else {
                return Ok(None);
            };
            let id = row.get("id").cloned().unwrap_or_default();
            if id.is_empty() {
                return Err("yav_jobs row is missing an id".to_string());
            }
            let name = row.get("name").cloned().unwrap_or_default();
            let payload = row.get("payload").cloned().unwrap_or_default();
            let attempts = row
                .get("attempts")
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(0)
                .saturating_add(1);

            let affected = self.adapter.execute(
                "UPDATE yav_jobs \
                 SET status = 'running', claimed_by = $1, attempts = $2, updated_at = $3 \
                 WHERE id = $4 AND status = 'pending'",
                &[
                    worker_id.to_string(),
                    attempts.to_string(),
                    now.to_string(),
                    id.clone(),
                ],
            )?;

            if affected == 1 {
                return Ok(Some(DurableJob {
                    id,
                    name,
                    payload,
                    attempts,
                }));
            }
            // Another worker claimed this row first: re-select on the next pass.
        }

        Ok(None)
    }

    /// Claim the next runnable job.
    ///
    /// Convenience wrapper around [`Self::try_claim`]. A SQL error is logged
    /// and surfaces as `None`; use `try_claim` when the distinction matters.
    pub fn claim(&self, worker_id: &str) -> Option<DurableJob> {
        match self.try_claim(worker_id) {
            Ok(job) => job,
            Err(err) => {
                tracing::error!(error = %err, "SqliteJobQueue::claim failed");
                None
            }
        }
    }

    /// Acknowledge a completed job by deleting it.
    ///
    /// Deletion is idempotent: acknowledging an already-gone job is `Ok(())`.
    pub fn ack(&self, id: &str) -> Result<(), String> {
        self.adapter
            .execute("DELETE FROM yav_jobs WHERE id = $1", &[id.to_string()])?;
        Ok(())
    }

    /// Requeue a failed job with a delay (in seconds) before it is claimable again.
    ///
    /// Returns an error if the job id does not exist rather than claiming success.
    pub fn retry(&self, id: &str, delay_secs: u64) -> Result<(), String> {
        let run_at = now_epoch().saturating_add(delay_secs).to_string();
        let affected = self.adapter.execute(
            "UPDATE yav_jobs \
             SET status = 'pending', claimed_by = $1, run_at = $2, updated_at = $3 \
             WHERE id = $4",
            &[
                String::new(),
                run_at,
                now_epoch().to_string(),
                id.to_string(),
            ],
        )?;
        if affected == 0 {
            return Err(format!("cannot retry unknown job '{id}'"));
        }
        Ok(())
    }
}

/// A job moved to the dead-letter queue (`yav_jobs_dlq`) after exhausting retries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeadLetterJob {
    pub id: String,
    pub name: String,
    pub payload: String,
    pub attempts: u32,
    pub last_error: String,
    pub failed_at: u64,
}

/// Queue depth snapshot rendered by [`render_jobs_dashboard_html`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct JobQueueStats {
    pub pending: usize,
    pub running: usize,
    pub dlq: usize,
}

/// PostgreSQL durable job queue using atomic `FOR UPDATE SKIP LOCKED` claiming,
/// delayed scheduling (`enqueue_at`), dead-letter queue (`yav_jobs_dlq`), and
/// replay support.
pub struct PgJobQueue {
    adapter: Arc<dyn DatabaseAdapter>,
}

impl PgJobQueue {
    pub fn new(adapter: Arc<dyn DatabaseAdapter>) -> Self {
        Self { adapter }
    }

    /// Create `yav_jobs`, its scheduling index, and `yav_jobs_dlq`.
    pub fn ensure_schema(&self) -> Result<(), String> {
        self.adapter.execute(
            "CREATE TABLE IF NOT EXISTS yav_jobs (\
             id TEXT PRIMARY KEY, \
             name TEXT NOT NULL, \
             payload TEXT NOT NULL, \
             status TEXT NOT NULL, \
             attempts TEXT NOT NULL, \
             run_at TEXT NOT NULL, \
             claimed_by TEXT NOT NULL, \
             updated_at TEXT NOT NULL\
             )",
            &[],
        )?;
        self.adapter.execute(
            "CREATE INDEX IF NOT EXISTS idx_yav_jobs_claimable ON yav_jobs (status, run_at)",
            &[],
        )?;
        // Functional BIGINT index for PostgreSQL `try_claim` queries (ignores error on SQLite).
        let _ = self.adapter.execute(
            "CREATE INDEX IF NOT EXISTS idx_yav_jobs_pg_claimable ON yav_jobs (status, CAST(run_at AS BIGINT))",
            &[],
        );
        self.adapter.execute(
            "CREATE TABLE IF NOT EXISTS yav_jobs_dlq (\
             id TEXT PRIMARY KEY, \
             name TEXT NOT NULL, \
             payload TEXT NOT NULL, \
             attempts TEXT NOT NULL, \
             last_error TEXT NOT NULL, \
             failed_at TEXT NOT NULL\
             )",
            &[],
        )?;
        Ok(())
    }

    /// Insert a pending job scheduled to execute at `run_at_epoch` (Unix seconds).
    pub fn enqueue_at(
        &self,
        name: impl Into<String>,
        payload: impl Into<String>,
        run_at_epoch: u64,
    ) -> Result<String, String> {
        let id = new_job_id();
        let now = now_epoch().to_string();
        self.adapter.execute(
            "INSERT INTO yav_jobs \
             (id, name, payload, status, attempts, run_at, claimed_by, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            &[
                id.clone(),
                name.into(),
                payload.into(),
                "pending".to_string(),
                "0".to_string(),
                run_at_epoch.to_string(),
                String::new(),
                now,
            ],
        )?;
        Ok(id)
    }

    /// Insert an immediately runnable job.
    pub fn enqueue(
        &self,
        name: impl Into<String>,
        payload: impl Into<String>,
    ) -> Result<String, String> {
        self.enqueue_at(name, payload, now_epoch())
    }

    /// Atomically claim the earliest runnable job using PostgreSQL `FOR UPDATE SKIP LOCKED`.
    pub fn try_claim(&self, worker_id: &str) -> Result<Option<DurableJob>, String> {
        let now = now_epoch().to_string();
        let rows = self.adapter.query_rows(
            "UPDATE yav_jobs \
             SET status = 'running', claimed_by = $1, \
                 attempts = CAST(CAST(attempts AS INTEGER) + 1 AS TEXT), updated_at = $2 \
             WHERE id = (\
                 SELECT id FROM yav_jobs \
                 WHERE status = 'pending' AND CAST(run_at AS BIGINT) <= CAST($2 AS BIGINT) \
                 ORDER BY CAST(run_at AS BIGINT) ASC \
                 FOR UPDATE SKIP LOCKED LIMIT 1\
             ) \
             RETURNING id, name, payload, attempts",
            &[worker_id.to_string(), now],
        )?;
        let Some(row) = rows.into_iter().next() else {
            return Ok(None);
        };
        let id = row.get("id").cloned().unwrap_or_default();
        if id.is_empty() {
            return Err("yav_jobs returned row missing id".to_string());
        }
        let name = row.get("name").cloned().unwrap_or_default();
        let payload = row.get("payload").cloned().unwrap_or_default();
        let attempts = row
            .get("attempts")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(1);
        Ok(Some(DurableJob {
            id,
            name,
            payload,
            attempts,
        }))
    }

    /// Delete a completed job.
    pub fn ack(&self, id: &str) -> Result<(), String> {
        self.adapter
            .execute("DELETE FROM yav_jobs WHERE id = $1", &[id.to_string()])?;
        Ok(())
    }

    /// Requeue `job` with exponential backoff, or move it into `yav_jobs_dlq` once
    /// `job.attempts >= max_attempts`. Returns `true` if moved to the DLQ.
    pub fn retry_or_dlq(
        &self,
        job: &DurableJob,
        max_attempts: u32,
        base_delay_secs: u64,
        last_error: &str,
    ) -> Result<bool, String> {
        if job.attempts >= max_attempts.max(1) {
            self.adapter.execute(
                "INSERT INTO yav_jobs_dlq (id, name, payload, attempts, last_error, failed_at) \
                 VALUES ($1, $2, $3, $4, $5, $6)",
                &[
                    job.id.clone(),
                    job.name.clone(),
                    job.payload.clone(),
                    job.attempts.to_string(),
                    last_error.to_string(),
                    now_epoch().to_string(),
                ],
            )?;
            self.ack(&job.id)?;
            return Ok(true);
        }

        let exp = job.attempts.saturating_sub(1).min(10);
        let delay = base_delay_secs.saturating_mul(1u64 << exp);
        let run_at = now_epoch().saturating_add(delay).to_string();
        let affected = self.adapter.execute(
            "UPDATE yav_jobs \
             SET status = 'pending', claimed_by = $1, run_at = $2, updated_at = $3 \
             WHERE id = $4",
            &[
                String::new(),
                run_at,
                now_epoch().to_string(),
                job.id.clone(),
            ],
        )?;
        if affected == 0 {
            return Err(format!("cannot retry unknown job '{}'", job.id));
        }
        Ok(false)
    }

    /// Query current pending, running, and dead-letter counts.
    pub fn stats(&self) -> Result<JobQueueStats, String> {
        let count_status = |sql: &str, params: &[String]| -> Result<usize, String> {
            let rows = self.adapter.query_rows(sql, params)?;
            Ok(rows
                .first()
                .and_then(|r| r.get("cnt"))
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0))
        };
        Ok(JobQueueStats {
            pending: count_status(
                "SELECT CAST(COUNT(*) AS TEXT) AS cnt FROM yav_jobs WHERE status = 'pending'",
                &[],
            )?,
            running: count_status(
                "SELECT CAST(COUNT(*) AS TEXT) AS cnt FROM yav_jobs WHERE status = 'running'",
                &[],
            )?,
            dlq: count_status(
                "SELECT CAST(COUNT(*) AS TEXT) AS cnt FROM yav_jobs_dlq",
                &[],
            )?,
        })
    }

    /// List up to `limit` dead-lettered jobs ordered newest first.
    pub fn list_dlq(&self, limit: usize) -> Result<Vec<DeadLetterJob>, String> {
        let cap = limit.clamp(1, 500).to_string();
        let rows = self.adapter.query_rows(
            "SELECT id, name, payload, attempts, last_error, failed_at \
             FROM yav_jobs_dlq ORDER BY failed_at DESC LIMIT $1",
            &[cap],
        )?;
        Ok(rows
            .into_iter()
            .map(|r| DeadLetterJob {
                id: r.get("id").cloned().unwrap_or_default(),
                name: r.get("name").cloned().unwrap_or_default(),
                payload: r.get("payload").cloned().unwrap_or_default(),
                attempts: r
                    .get("attempts")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(0),
                last_error: r.get("last_error").cloned().unwrap_or_default(),
                failed_at: r
                    .get("failed_at")
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0),
            })
            .collect())
    }

    /// Replay a dead-lettered job back into `yav_jobs` as immediately pending.
    pub fn replay_dlq(&self, id: &str) -> Result<(), String> {
        let rows = self.adapter.query_rows(
            "SELECT name, payload FROM yav_jobs_dlq WHERE id = $1",
            &[id.to_string()],
        )?;
        let row = rows
            .into_iter()
            .next()
            .ok_or_else(|| format!("dead-letter job '{id}' not found"))?;
        let name = row.get("name").cloned().unwrap_or_default();
        let payload = row.get("payload").cloned().unwrap_or_default();
        self.enqueue(name, payload)?;
        self.adapter
            .execute("DELETE FROM yav_jobs_dlq WHERE id = $1", &[id.to_string()])?;
        Ok(())
    }
}

/// Native strongly-typed durable job queue backed by [`crate::async_adapters::AsyncDatabaseAdapter`].
///
/// Uses native `BIGINT` (`run_at`, `updated_at`, `failed_at`) and `INTEGER` (`attempts`)
/// columns so PostgreSQL and SQLite B-tree indexes `(status, run_at)` are used directly
/// with zero `CAST(...)` overhead or lexicographical comparison bugs.
pub struct AsyncJobQueue {
    db: Arc<dyn crate::async_adapters::AsyncDatabaseAdapter>,
    postgres_mode: bool,
}

impl AsyncJobQueue {
    #[must_use]
    pub fn sqlite(db: Arc<dyn crate::async_adapters::AsyncDatabaseAdapter>) -> Self {
        Self {
            db,
            postgres_mode: false,
        }
    }

    #[must_use]
    pub fn postgres(db: Arc<dyn crate::async_adapters::AsyncDatabaseAdapter>) -> Self {
        Self {
            db,
            postgres_mode: true,
        }
    }

    pub async fn ensure_schema(&self) -> Result<(), String> {
        self.db
            .execute(
                "CREATE TABLE IF NOT EXISTS yav_jobs_v2 (\
                 id TEXT PRIMARY KEY, \
                 name TEXT NOT NULL, \
                 payload TEXT NOT NULL, \
                 status TEXT NOT NULL, \
                 attempts INTEGER NOT NULL DEFAULT 0, \
                 run_at BIGINT NOT NULL, \
                 claimed_by TEXT NOT NULL DEFAULT '', \
                 updated_at BIGINT NOT NULL\
                 )",
                &[],
            )
            .await?;
        self.db
            .execute(
                "CREATE INDEX IF NOT EXISTS idx_yav_jobs_v2_claimable ON yav_jobs_v2 (status, run_at)",
                &[],
            )
            .await?;
        self.db
            .execute(
                "CREATE TABLE IF NOT EXISTS yav_jobs_v2_dlq (\
                 id TEXT PRIMARY KEY, \
                 name TEXT NOT NULL, \
                 payload TEXT NOT NULL, \
                 attempts INTEGER NOT NULL, \
                 last_error TEXT NOT NULL, \
                 failed_at BIGINT NOT NULL\
                 )",
                &[],
            )
            .await?;
        Ok(())
    }

    pub async fn enqueue_at(
        &self,
        name: impl Into<String>,
        payload: impl Into<String>,
        run_at_epoch: i64,
    ) -> Result<String, String> {
        use crate::async_adapters::SqlValue;
        let id = new_job_id();
        let now = now_epoch() as i64;
        self.db
            .execute(
                "INSERT INTO yav_jobs_v2 \
                 (id, name, payload, status, attempts, run_at, claimed_by, updated_at) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
                &[
                    SqlValue::Text(id.clone()),
                    SqlValue::Text(name.into()),
                    SqlValue::Text(payload.into()),
                    SqlValue::Text("pending".into()),
                    SqlValue::I64(0),
                    SqlValue::I64(run_at_epoch),
                    SqlValue::Text(String::new()),
                    SqlValue::I64(now),
                ],
            )
            .await?;
        Ok(id)
    }

    pub async fn enqueue(
        &self,
        name: impl Into<String>,
        payload: impl Into<String>,
    ) -> Result<String, String> {
        self.enqueue_at(name, payload, now_epoch() as i64).await
    }

    pub async fn try_claim(&self, worker_id: &str) -> Result<Option<DurableJob>, String> {
        use crate::async_adapters::SqlValue;
        let now = now_epoch() as i64;
        if self.postgres_mode {
            let rows = self
                .db
                .query(
                    "UPDATE yav_jobs_v2 \
                     SET status = 'running', claimed_by = $1, attempts = attempts + 1, updated_at = $2 \
                     WHERE id = (\
                         SELECT id FROM yav_jobs_v2 \
                         WHERE status = 'pending' AND run_at <= $2 \
                         ORDER BY run_at ASC \
                         FOR UPDATE SKIP LOCKED LIMIT 1\
                     ) \
                     RETURNING id, name, payload, attempts",
                    &[SqlValue::Text(worker_id.into()), SqlValue::I64(now)],
                )
                .await?;
            let Some(row) = rows.into_iter().next() else {
                return Ok(None);
            };
            return Ok(Some(DurableJob {
                id: row.get_text("id").unwrap_or_default().to_string(),
                name: row.get_text("name").unwrap_or_default().to_string(),
                payload: row.get_text("payload").unwrap_or_default().to_string(),
                attempts: row.get_i64("attempts").unwrap_or(1).max(0) as u32,
            }));
        }

        for _ in 0..8 {
            let rows = self
                .db
                .query(
                    "SELECT id, name, payload, attempts FROM yav_jobs_v2 \
                     WHERE status = 'pending' AND run_at <= $1 \
                     ORDER BY run_at ASC LIMIT 1",
                    &[SqlValue::I64(now)],
                )
                .await?;
            let Some(row) = rows.into_iter().next() else {
                return Ok(None);
            };
            let id = row.get_text("id").unwrap_or_default().to_string();
            let name = row.get_text("name").unwrap_or_default().to_string();
            let payload = row.get_text("payload").unwrap_or_default().to_string();
            let attempts = row
                .get_i64("attempts")
                .unwrap_or(0)
                .saturating_add(1)
                .max(1) as u32;
            let affected = self
                .db
                .execute(
                    "UPDATE yav_jobs_v2 \
                     SET status = 'running', claimed_by = $1, attempts = $2, updated_at = $3 \
                     WHERE id = $4 AND status = 'pending'",
                    &[
                        SqlValue::Text(worker_id.into()),
                        SqlValue::I64(i64::from(attempts)),
                        SqlValue::I64(now),
                        SqlValue::Text(id.clone()),
                    ],
                )
                .await?;
            if affected == 1 {
                return Ok(Some(DurableJob {
                    id,
                    name,
                    payload,
                    attempts,
                }));
            }
        }
        Ok(None)
    }

    pub async fn ack(&self, id: &str) -> Result<(), String> {
        self.db
            .execute(
                "DELETE FROM yav_jobs_v2 WHERE id = $1",
                &[crate::async_adapters::SqlValue::Text(id.into())],
            )
            .await?;
        Ok(())
    }

    pub async fn retry_or_dlq(
        &self,
        job: &DurableJob,
        max_attempts: u32,
        base_delay_secs: u64,
        last_error: &str,
    ) -> Result<bool, String> {
        use crate::async_adapters::SqlValue;
        let now = now_epoch() as i64;
        if job.attempts >= max_attempts.max(1) {
            self.db
                .execute(
                    "INSERT INTO yav_jobs_v2_dlq (id, name, payload, attempts, last_error, failed_at) \
                     VALUES ($1, $2, $3, $4, $5, $6)",
                    &[
                        SqlValue::Text(job.id.clone()),
                        SqlValue::Text(job.name.clone()),
                        SqlValue::Text(job.payload.clone()),
                        SqlValue::I64(i64::from(job.attempts)),
                        SqlValue::Text(last_error.into()),
                        SqlValue::I64(now),
                    ],
                )
                .await?;
            self.ack(&job.id).await?;
            return Ok(true);
        }
        let exp = job.attempts.saturating_sub(1).min(10);
        let delay = base_delay_secs.saturating_mul(1u64 << exp) as i64;
        self.db
            .execute(
                "UPDATE yav_jobs_v2 \
                 SET status = 'pending', claimed_by = '', run_at = $1, updated_at = $2 \
                 WHERE id = $3",
                &[
                    SqlValue::I64(now.saturating_add(delay)),
                    SqlValue::I64(now),
                    SqlValue::Text(job.id.clone()),
                ],
            )
            .await?;
        Ok(false)
    }
}

/// Pure-Rust 5-field UTC cron schedule parser (`minute hour dom month dow`).
///
/// Supports `*`, numeric literals, ranges (`a-b`), steps (`*/n` or `a-b/n`),
/// comma-separated lists (`a,b,c`), and Sunday as `0` or `7`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CronSchedule {
    minutes: [bool; 60],
    hours: [bool; 24],
    dom: [bool; 32],
    months: [bool; 13],
    dow: [bool; 7],
}

fn parse_cron_field(
    field: &str,
    min: usize,
    max: usize,
    wrap_seven: bool,
) -> Result<Vec<usize>, String> {
    if field.is_empty() {
        return Err("empty cron field".to_string());
    }
    let mut values = Vec::new();
    for part in field.split(',') {
        let (range_part, step) = match part.split_once('/') {
            Some((r, s)) => {
                let st = s
                    .parse::<usize>()
                    .map_err(|_| format!("invalid cron step '{s}'"))?;
                if st == 0 {
                    return Err("cron step cannot be zero".to_string());
                }
                (r, st)
            }
            None => (part, 1),
        };
        let (start, end) = if range_part == "*" {
            (min, max)
        } else if let Some((a, b)) = range_part.split_once('-') {
            let sa = a
                .parse::<usize>()
                .map_err(|_| format!("invalid cron range start '{a}'"))?;
            let sb = b
                .parse::<usize>()
                .map_err(|_| format!("invalid cron range end '{b}'"))?;
            if sa > sb {
                return Err(format!("cron range start {sa} > end {sb}"));
            }
            (sa, sb)
        } else {
            let v = range_part
                .parse::<usize>()
                .map_err(|_| format!("invalid cron value '{range_part}'"))?;
            (v, v)
        };
        let allowed_max = if wrap_seven { max + 1 } else { max };
        if start < min || end > allowed_max {
            return Err(format!(
                "cron value {start}-{end} out of bounds [{min}..={allowed_max}]"
            ));
        }
        let mut cur = start;
        while cur <= end {
            values.push(if wrap_seven && cur == 7 { 0 } else { cur });
            cur = cur.saturating_add(step);
        }
    }
    if values.is_empty() {
        return Err(format!("cron field '{field}' matched no values"));
    }
    Ok(values)
}

fn utc_components(epoch_secs: u64) -> (i64, usize, usize, usize, usize, usize) {
    let days = (epoch_secs / 86_400) as i64;
    let sod = (epoch_secs % 86_400) as usize;
    let dow = ((days + 4).rem_euclid(7)) as usize; // 1970-01-01 was Thursday (4)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as usize;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as usize;
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m, d, dow, sod / 3600, (sod % 3600) / 60)
}

impl CronSchedule {
    /// Parse a standard 5-field cron expression (`min hour dom month dow`, UTC).
    pub fn parse(expr: &str) -> Result<Self, String> {
        let fields: Vec<&str> = expr.split_whitespace().collect();
        if fields.len() != 5 {
            return Err("cron expression must contain exactly 5 fields".to_string());
        }
        let mut minutes = [false; 60];
        let mut hours = [false; 24];
        let mut dom = [false; 32];
        let mut months = [false; 13];
        let mut dow = [false; 7];

        for v in parse_cron_field(fields[0], 0, 59, false)? {
            minutes[v] = true;
        }
        for v in parse_cron_field(fields[1], 0, 23, false)? {
            hours[v] = true;
        }
        for v in parse_cron_field(fields[2], 1, 31, false)? {
            dom[v] = true;
        }
        for v in parse_cron_field(fields[3], 1, 12, false)? {
            months[v] = true;
        }
        for v in parse_cron_field(fields[4], 0, 6, true)? {
            dow[v] = true;
        }

        Ok(Self {
            minutes,
            hours,
            dom,
            months,
            dow,
        })
    }

    /// Check whether `epoch_secs` (truncated to UTC minute) matches this schedule.
    #[must_use]
    pub fn matches_epoch(&self, epoch_secs: u64) -> bool {
        let (_y, month, day, weekday, hour, minute) = utc_components(epoch_secs);
        self.months[month]
            && self.dom[day]
            && self.dow[weekday]
            && self.hours[hour]
            && self.minutes[minute]
    }

    /// Find the next matching UTC Unix timestamp strictly after `epoch_secs`
    /// (aligned to `:00` seconds), searching up to 366 days ahead.
    #[must_use]
    pub fn next_run_after(&self, epoch_secs: u64) -> Option<u64> {
        let mut candidate = ((epoch_secs / 60) + 1) * 60;
        let limit = candidate.saturating_add(366 * 86_400);
        while candidate <= limit {
            let (_y, month, day, weekday, hour, minute) = utc_components(candidate);
            if !self.months[month] || !self.dom[day] || !self.dow[weekday] {
                // Skip to start of the next UTC day.
                candidate = ((candidate / 86_400) + 1) * 86_400;
                continue;
            }
            if !self.hours[hour] {
                // Skip to start of the next UTC hour.
                candidate = ((candidate / 3600) + 1) * 3600;
                continue;
            }
            if !self.minutes[minute] {
                candidate += 60;
                continue;
            }
            return Some(candidate);
        }
        None
    }
}

/// Render a zero-CDN, CSP-safe HTML operational dashboard for `/_yav/jobs`.
#[must_use]
pub fn render_jobs_dashboard_html(stats: &JobQueueStats, dlq_items: &[DeadLetterJob]) -> String {
    let mut rows = String::new();
    for item in dlq_items {
        rows.push_str(&format!(
            "<tr><td><code>{}</code></td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            yav_core::escape_html(&item.id),
            yav_core::escape_html(&item.name),
            item.attempts,
            item.failed_at,
            yav_core::escape_html(&item.last_error),
        ));
    }
    if rows.is_empty() {
        rows.push_str("<tr><td colspan=\"5\">No failed jobs in dead-letter queue.</td></tr>");
    }
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>Yav Jobs Dashboard</title>
<style>
:root {{ color-scheme: light dark; font-family: system-ui, sans-serif; }}
body {{ margin: 0; padding: 2rem; }}
main {{ max-width: 64rem; margin: 0 auto; }}
.grid {{ display: grid; grid-template-columns: repeat(3, 1fr); gap: 1rem; margin: 1.5rem 0; }}
.card {{ border: 1px solid rgba(127,127,127,.3); border-radius: .5rem; padding: 1rem; }}
.val {{ font-size: 2rem; font-weight: 700; margin-top: .25rem; }}
table {{ width: 100%; border-collapse: collapse; margin-top: 1rem; }}
th, td {{ text-align: left; padding: .5rem; border-bottom: 1px solid rgba(127,127,127,.25); }}
</style>
</head>
<body>
<main>
<h1>Background Jobs</h1>
<div class="grid">
  <div class="card"><div>Pending</div><div class="val">{pending}</div></div>
  <div class="card"><div>Running</div><div class="val">{running}</div></div>
  <div class="card"><div>Dead-Letter Queue</div><div class="val">{dlq}</div></div>
</div>
<h2>Dead-Letter Queue</h2>
<table>
<thead><tr><th>ID</th><th>Job</th><th>Attempts</th><th>Failed At</th><th>Error</th></tr></thead>
<tbody>{rows}</tbody>
</table>
</main>
</body>
</html>"#,
        pending = stats.pending,
        running = stats.running,
        dlq = stats.dlq,
    )
}

/// Content-negotiated Axum response for `/_yav/jobs` (JSON when `wants_json` is true, else HTML).
pub fn jobs_dashboard_response(
    stats: &JobQueueStats,
    dlq_items: &[DeadLetterJob],
    wants_json: bool,
) -> axum::response::Response {
    use axum::http::{header, StatusCode};
    use axum::response::{Html, IntoResponse};
    if wants_json {
        let dlq_json: Vec<serde_json::Value> = dlq_items
            .iter()
            .map(|d| {
                serde_json::json!({
                    "id": d.id,
                    "name": d.name,
                    "attempts": d.attempts,
                    "last_error": d.last_error,
                    "failed_at": d.failed_at,
                })
            })
            .collect();
        let body = serde_json::json!({
            "pending": stats.pending,
            "running": stats.running,
            "dlq": stats.dlq,
            "dead_letters": dlq_json,
        })
        .to_string();
        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            body,
        )
            .into_response();
    }
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        Html(render_jobs_dashboard_html(stats, dlq_items)),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct StubAdapter {
        executed: Mutex<Vec<String>>,
        rows: Vec<HashMap<String, String>>,
        fail: bool,
    }

    impl DatabaseAdapter for StubAdapter {
        fn execute(&self, sql: &str, _params: &[String]) -> Result<u64, String> {
            if self.fail {
                return Err("stub SQL failure".to_string());
            }
            self.executed
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(sql.to_string());
            Ok(1)
        }

        fn query_rows(
            &self,
            _sql: &str,
            _params: &[String],
        ) -> Result<Vec<HashMap<String, String>>, String> {
            if self.fail {
                return Err("stub SQL failure".to_string());
            }
            Ok(self.rows.clone())
        }
    }

    fn queue(adapter: Arc<StubAdapter>) -> SqliteJobQueue {
        SqliteJobQueue::new(adapter)
    }

    #[test]
    fn test_schema_enqueue_and_ack_issue_real_sql() {
        let adapter = Arc::new(StubAdapter::default());
        let jobs = queue(adapter.clone());

        jobs.ensure_schema().unwrap();
        let id = jobs
            .enqueue("send_email", "{\"to\":\"dev@yav.rs\"}")
            .unwrap();
        assert!(id.starts_with("job_"));
        jobs.ack(&id).unwrap();

        let executed = adapter.executed.lock().unwrap();
        assert!(executed[0].contains("CREATE TABLE IF NOT EXISTS yav_jobs"));
        assert!(executed[1].contains("INSERT INTO yav_jobs"));
        assert!(executed[2].contains("DELETE FROM yav_jobs"));
    }

    #[test]
    fn test_claim_returns_none_when_no_row_and_propagates_errors() {
        let jobs = queue(Arc::new(StubAdapter::default()));
        assert!(jobs.try_claim("worker-1").unwrap().is_none());

        let jobs = queue(Arc::new(StubAdapter {
            fail: true,
            ..Default::default()
        }));
        assert!(jobs.try_claim("worker-1").is_err());
        assert!(jobs.ensure_schema().is_err());
        assert!(jobs.enqueue("x", "y").is_err());
        assert!(jobs.retry("job_missing", 5).is_err());
        // The Option-returning wrapper never fabricates a job.
        assert!(jobs.claim("worker-1").is_none());
    }

    #[test]
    fn test_claim_constructs_durable_job_from_row() {
        let mut row = HashMap::new();
        row.insert("id".to_string(), "job_1".to_string());
        row.insert("name".to_string(), "resize".to_string());
        row.insert("payload".to_string(), "{\"k\":1}".to_string());
        row.insert("attempts".to_string(), "2".to_string());
        let jobs = queue(Arc::new(StubAdapter {
            rows: vec![row],
            ..Default::default()
        }));

        let claimed = jobs
            .try_claim("worker-2")
            .unwrap()
            .expect("one job claimed");
        assert_eq!(claimed.id, "job_1");
        assert_eq!(claimed.name, "resize");
        assert_eq!(claimed.payload, "{\"k\":1}");
        assert_eq!(claimed.attempts, 3);
    }

    #[test]
    fn test_cron_schedule_parse_and_next_run() {
        let every_15 = CronSchedule::parse("*/15 9-17 * * 1-5").unwrap();
        // 2026-01-05 09:00:00 UTC is a Monday
        let base = 1_767_603_600_u64;
        assert!(every_15.matches_epoch(base));
        assert_eq!(every_15.next_run_after(base), Some(base + 15 * 60));
        assert!(CronSchedule::parse("0 0 * * 7").is_ok());
        assert!(CronSchedule::parse("*/0 * * * *").is_err());
        assert!(CronSchedule::parse("0 25 * * *").is_err());
    }

    #[test]
    fn test_pg_job_queue_dlq_and_dashboard_escaping() {
        let adapter = Arc::new(StubAdapter::default());
        let pg = PgJobQueue::new(adapter.clone());
        pg.ensure_schema().unwrap();
        let job = DurableJob {
            id: "job_99".to_string(),
            name: "webhook".to_string(),
            payload: "{}".to_string(),
            attempts: 3,
        };
        assert!(pg.retry_or_dlq(&job, 3, 5, "<script>bad</script>").unwrap());
        let sqls = adapter.executed.lock().unwrap();
        assert!(sqls.iter().any(|s| s.contains("yav_jobs_dlq")));
        assert!(sqls.iter().any(|s| s.contains("DELETE FROM yav_jobs")));

        let stats = JobQueueStats {
            pending: 2,
            running: 1,
            dlq: 1,
        };
        let html = render_jobs_dashboard_html(
            &stats,
            &[DeadLetterJob {
                id: "job_99".to_string(),
                name: "webhook".to_string(),
                payload: "{}".to_string(),
                attempts: 3,
                last_error: "<script>bad</script>".to_string(),
                failed_at: 100,
            }],
        );
        assert!(!html.contains("<script>bad</script>"));
        assert!(html.contains("&lt;script&gt;bad&lt;/script&gt;"));
    }
}
