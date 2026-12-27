//! Background Job Queue & Cron Task Scheduler (`yav::jobs` — Inngest / BullMQ equivalent).
//!
//! Provides asynchronous background task execution with automatic retry backoff, status tracking,
//! and recurring interval/cron jobs powered by Tokio.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, RwLock,
};
use std::time::Duration;

static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(1);

/// Unique identifier for a background job.
pub type JobId = u64;

/// Execution state of a background job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobStatus {
    Pending,
    Running { attempt: u32 },
    Completed,
    Failed { error: String, attempts: u32 },
}

/// Metadata record for a tracked background job.
#[derive(Debug, Clone)]
pub struct JobInfo {
    pub id: JobId,
    pub name: String,
    pub status: JobStatus,
}

/// Thread-safe background job queue and recurring scheduler.
#[derive(Clone, Default)]
pub struct JobQueue {
    jobs: Arc<RwLock<HashMap<JobId, JobInfo>>>,
}

impl JobQueue {
    /// Create a new background [`JobQueue`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueue a one-off background task that runs immediately on the Tokio runtime.
    pub fn enqueue<F, Fut>(&self, name: impl Into<String>, task: F) -> JobId
    where
        F: FnOnce() -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        let id = NEXT_JOB_ID.fetch_add(1, Ordering::Relaxed);
        let name_str = name.into();
        {
            const MAX_TRACKED_JOBS: usize = 50_000;
            let mut guard = self.jobs.write().unwrap_or_else(|e| e.into_inner());
            if guard.len() >= MAX_TRACKED_JOBS {
                if let Some(evict) = guard
                    .iter()
                    .find(|(_, j)| {
                        matches!(j.status, JobStatus::Completed | JobStatus::Failed { .. })
                    })
                    .map(|(k, _)| *k)
                {
                    guard.remove(&evict);
                }
            }
            guard.insert(
                id,
                JobInfo {
                    id,
                    name: name_str,
                    status: JobStatus::Pending,
                },
            );
        }

        let jobs_ref = self.jobs.clone();
        tokio::spawn(async move {
            if let Some(info) = jobs_ref
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(&id)
            {
                info.status = JobStatus::Running { attempt: 1 };
            }

            let res = task().await;
            if let Some(info) = jobs_ref
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(&id)
            {
                info.status = match res {
                    Ok(()) => JobStatus::Completed,
                    Err(err) => JobStatus::Failed {
                        error: err,
                        attempts: 1,
                    },
                };
            }
        });

        id
    }

    /// Enqueue a resilient background task with automatic exponential backoff retries.
    pub fn enqueue_with_retry<F, Fut>(
        &self,
        name: impl Into<String>,
        max_attempts: u32,
        base_backoff: Duration,
        mut task: F,
    ) -> JobId
    where
        F: FnMut(u32) -> Fut + Send + 'static,
        Fut: Future<Output = Result<(), String>> + Send + 'static,
    {
        let id = NEXT_JOB_ID.fetch_add(1, Ordering::Relaxed);
        let name_str = name.into();
        let max_tries = max_attempts.max(1);
        {
            const MAX_TRACKED_JOBS: usize = 50_000;
            let mut guard = self.jobs.write().unwrap_or_else(|e| e.into_inner());
            if guard.len() >= MAX_TRACKED_JOBS {
                if let Some(evict) = guard
                    .iter()
                    .find(|(_, j)| {
                        matches!(j.status, JobStatus::Completed | JobStatus::Failed { .. })
                    })
                    .map(|(k, _)| *k)
                {
                    guard.remove(&evict);
                }
            }
            guard.insert(
                id,
                JobInfo {
                    id,
                    name: name_str,
                    status: JobStatus::Pending,
                },
            );
        }

        let jobs_ref = self.jobs.clone();
        tokio::spawn(async move {
            let mut last_err = String::new();
            for attempt in 1..=max_tries {
                if let Some(info) = jobs_ref
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .get_mut(&id)
                {
                    info.status = JobStatus::Running { attempt };
                }

                match task(attempt).await {
                    Ok(()) => {
                        if let Some(info) = jobs_ref
                            .write()
                            .unwrap_or_else(|e| e.into_inner())
                            .get_mut(&id)
                        {
                            info.status = JobStatus::Completed;
                        }
                        return;
                    }
                    Err(e) => {
                        last_err = e;
                        if attempt < max_tries {
                            let shift = attempt.saturating_sub(1).min(10);
                            tokio::time::sleep(base_backoff.saturating_mul(1u32 << shift)).await;
                        }
                    }
                }
            }

            if let Some(info) = jobs_ref
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(&id)
            {
                info.status = JobStatus::Failed {
                    error: last_err,
                    attempts: max_tries,
                };
            }
        });

        id
    }

    /// Schedule a recurring task to run every `interval` in the background.
    pub fn schedule_interval<F, Fut>(&self, interval: Duration, mut task: F)
    where
        F: FnMut() -> Fut + Send + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            // Skip immediate first tick burst if desired, or run loop
            loop {
                ticker.tick().await;
                task().await;
            }
        });
    }

    /// Retrieve the current status of a job by [`JobId`].
    pub fn status(&self, id: JobId) -> Option<JobStatus> {
        self.jobs
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&id)
            .map(|j| j.status.clone())
    }
}

/// Persisted background job record stored in SQLite or PostgreSQL via [`DatabaseAdapter`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistentJobRecord {
    pub id: i64,
    pub name: String,
    pub payload: String,
    pub status: String,
    pub attempts: i64,
    pub max_attempts: i64,
    pub last_error: Option<String>,
}

/// Durable SQL-backed background job queue with retry & dead-letter (`dead_letter`) transitions.
#[derive(Clone)]
pub struct PersistentJobQueue {
    db: Arc<dyn crate::adapters::DatabaseAdapter>,
}

impl PersistentJobQueue {
    /// Wrap a database adapter (e.g. `SqliteDatabaseAdapter` or `PostgresDatabaseAdapter`).
    pub fn new(db: Arc<dyn crate::adapters::DatabaseAdapter>) -> Self {
        Self { db }
    }

    /// Create the `_yav_jobs` table if it does not already exist.
    pub fn init_schema(&self) -> Result<(), String> {
        self.db.execute(
            "CREATE TABLE IF NOT EXISTS _yav_jobs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                payload TEXT NOT NULL DEFAULT '{}',
                status TEXT NOT NULL DEFAULT 'pending',
                attempts INTEGER NOT NULL DEFAULT 0,
                max_attempts INTEGER NOT NULL DEFAULT 3,
                last_error TEXT
            )",
            &[],
        )?;
        Ok(())
    }

    /// Enqueue a durable job in `'pending'` status and return its row ID atomically.
    pub fn enqueue(
        &self,
        name: impl Into<String>,
        payload: impl Into<String>,
        max_attempts: i64,
    ) -> Result<i64, String> {
        let rows = self.db.query_rows(
            "INSERT INTO _yav_jobs (name, payload, status, attempts, max_attempts) VALUES (?1, ?2, 'pending', 0, ?3) RETURNING id",
            &[
                name.into(),
                payload.into(),
                max_attempts.max(1).to_string(),
            ],
        )?;
        rows.first()
            .and_then(|r| r.get("id"))
            .and_then(|s| s.parse::<i64>().ok())
            .ok_or_else(|| "Failed to retrieve inserted job id".to_string())
    }

    /// Claim the oldest `'pending'` job atomically via a conditional update to prevent double-claiming.
    pub fn claim_next(&self) -> Result<Option<PersistentJobRecord>, String> {
        let rows = self.db.query_rows(
            "UPDATE _yav_jobs
             SET status = 'running', attempts = attempts + 1
             WHERE id = (
                 SELECT id FROM _yav_jobs
                 WHERE status = 'pending'
                 ORDER BY id ASC
                 LIMIT 1
             ) AND status = 'pending'
             RETURNING id, name, payload, status, attempts, max_attempts, last_error",
            &[],
        )?;
        let Some(row) = rows.into_iter().next() else {
            return Ok(None);
        };
        let id = row
            .get("id")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        let attempts = row
            .get("attempts")
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(1);
        Ok(Some(PersistentJobRecord {
            id,
            name: row.get("name").cloned().unwrap_or_default(),
            payload: row.get("payload").cloned().unwrap_or_else(|| "{}".into()),
            status: "running".to_string(),
            attempts,
            max_attempts: row
                .get("max_attempts")
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(3),
            last_error: row.get("last_error").filter(|s| !s.is_empty()).cloned(),
        }))
    }

    /// Mark a job as `'completed'`.
    pub fn mark_completed(&self, id: i64) -> Result<(), String> {
        self.db.execute(
            "UPDATE _yav_jobs SET status = 'completed', last_error = NULL WHERE id = ?1",
            &[id.to_string()],
        )?;
        Ok(())
    }

    /// Record a job failure; returns `'pending'` while retries remain or `'dead_letter'` once exhausted.
    pub fn mark_failed(&self, id: i64, error: impl Into<String>) -> Result<String, String> {
        let rows = self.db.query_rows(
            "SELECT attempts, max_attempts FROM _yav_jobs WHERE id = ?1",
            &[id.to_string()],
        )?;
        let (attempts, max_attempts) = rows
            .first()
            .map(|r| {
                (
                    r.get("attempts")
                        .and_then(|s| s.parse::<i64>().ok())
                        .unwrap_or(1),
                    r.get("max_attempts")
                        .and_then(|s| s.parse::<i64>().ok())
                        .unwrap_or(3),
                )
            })
            .unwrap_or((1, 3));
        let next_status = if attempts < max_attempts {
            "pending"
        } else {
            "dead_letter"
        };
        self.db.execute(
            "UPDATE _yav_jobs SET status = ?1, last_error = ?2 WHERE id = ?3",
            &[next_status.to_string(), error.into(), id.to_string()],
        )?;
        Ok(next_status.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_job_queue_enqueue_and_retry() {
        let queue = JobQueue::new();
        let job_id = queue.enqueue("send_welcome_email", || async { Ok(()) });
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(queue.status(job_id), Some(JobStatus::Completed));

        let retry_id = queue.enqueue_with_retry(
            "flaky_webhook",
            3,
            Duration::from_millis(5),
            |attempt| async move {
                if attempt < 2 {
                    Err("temporary timeout".to_string())
                } else {
                    Ok(())
                }
            },
        );
        tokio::time::sleep(Duration::from_millis(40)).await;
        assert_eq!(queue.status(retry_id), Some(JobStatus::Completed));
    }

    #[cfg(feature = "sqlite")]
    #[test]
    fn test_persistent_job_queue_sqlite_retries_and_dead_letter() {
        let db = Arc::new(
            crate::roadmap::persistence::SqliteDatabaseAdapter::connect("sqlite::memory:")
                .expect("sqlite memory"),
        );
        let store = PersistentJobQueue::new(db);
        store.init_schema().expect("schema init");

        let id = store.enqueue("email_digest", r#"{"user":1}"#, 2).unwrap();
        let claimed1 = store.claim_next().unwrap().expect("first claim");
        assert_eq!(claimed1.id, id);
        assert_eq!(claimed1.attempts, 1);

        let st1 = store.mark_failed(id, "smtp timeout").unwrap();
        assert_eq!(st1, "pending");

        let claimed2 = store.claim_next().unwrap().expect("second claim");
        assert_eq!(claimed2.attempts, 2);
        let st2 = store.mark_failed(id, "smtp down").unwrap();
        assert_eq!(st2, "dead_letter");
        assert!(store.claim_next().unwrap().is_none());
    }
}
