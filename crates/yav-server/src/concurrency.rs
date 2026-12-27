//! Structured concurrency helpers for SSR fan-out, federation slots, replicas, and LLM fallbacks.
//!
//! All combinators enforce cancellation on drop (losing/cancelled futures stop
//! executing immediately at their next `.await` point) and optional timeouts.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::{FuturesUnordered, StreamExt};
use tokio::sync::Semaphore;

/// Execute `fut` bounded by `timeout`. Returns an explicit timeout error on expiry.
pub async fn with_timeout<T, E>(
    timeout: Duration,
    fut: impl Future<Output = Result<T, E>>,
) -> Result<T, String>
where
    E: std::fmt::Display,
{
    match tokio::time::timeout(timeout, fut).await {
        Ok(Ok(val)) => Ok(val),
        Ok(Err(err)) => Err(err.to_string()),
        Err(_) => Err(format!(
            "operation timed out after {} ms",
            timeout.as_millis()
        )),
    }
}

/// Run all `futures` concurrently while capping active tasks at `max_concurrency`,
/// returning outputs in the **original input order**.
pub async fn all_bounded<F, T>(
    futures: impl IntoIterator<Item = F>,
    max_concurrency: usize,
) -> Vec<T>
where
    F: Future<Output = T>,
{
    let items: Vec<F> = futures.into_iter().collect();
    if items.is_empty() {
        return Vec::new();
    }
    let sem = Arc::new(Semaphore::new(max_concurrency.max(1)));
    let mut results: Vec<Option<T>> = (0..items.len()).map(|_| None).collect();
    let mut futs = FuturesUnordered::new();

    for (idx, fut) in items.into_iter().enumerate() {
        let sem = Arc::clone(&sem);
        futs.push(async move {
            let _permit = sem.acquire_owned().await.ok();
            (idx, fut.await)
        });
    }

    while let Some((idx, val)) = futs.next().await {
        results[idx] = Some(val);
    }

    results.into_iter().flatten().collect()
}

/// Run `futures` with at most `max_concurrency` in flight, returning outputs in
/// input order or stopping and dropping all remaining futures on the first `Err`.
pub async fn try_all_bounded<F, T, E>(
    futures: impl IntoIterator<Item = F>,
    max_concurrency: usize,
) -> Result<Vec<T>, E>
where
    F: Future<Output = Result<T, E>>,
{
    let items: Vec<F> = futures.into_iter().collect();
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let sem = Arc::new(Semaphore::new(max_concurrency.max(1)));
    let mut results: Vec<Option<T>> = (0..items.len()).map(|_| None).collect();
    let mut futs = FuturesUnordered::new();

    for (idx, fut) in items.into_iter().enumerate() {
        let sem = Arc::clone(&sem);
        futs.push(async move {
            let _permit = sem.acquire_owned().await.ok();
            (idx, fut.await)
        });
    }

    while let Some((idx, res)) = futs.next().await {
        match res {
            Ok(val) => results[idx] = Some(val),
            Err(err) => {
                // Dropping `futs` cancels every pending future immediately.
                drop(futs);
                return Err(err);
            }
        }
    }

    Ok(results.into_iter().flatten().collect())
}

/// Boxed `Send` future returning a `Result`, shared by [`race_ok`].
pub type BoxResultFuture<T, E> = Pin<Box<dyn Future<Output = Result<T, E>> + Send>>;

/// Race `futures` concurrently and return the **first `Ok`** result, ignoring
/// earlier errors and immediately cancelling all remaining tasks once one succeeds.
///
/// If `per_task_timeout` is provided, each future is bounded individually.
/// If every task fails, returns all collected error strings in completion order.
pub async fn race_ok<T, E>(
    futures: Vec<BoxResultFuture<T, E>>,
    per_task_timeout: Option<Duration>,
) -> Result<T, Vec<String>>
where
    E: std::fmt::Display,
{
    if futures.is_empty() {
        return Err(vec!["race_ok called with zero futures".to_string()]);
    }
    let mut pool = FuturesUnordered::new();
    for fut in futures {
        pool.push(async move {
            if let Some(limit) = per_task_timeout {
                with_timeout(limit, fut).await
            } else {
                fut.await.map_err(|e| e.to_string())
            }
        });
    }

    let mut errors = Vec::new();
    while let Some(res) = pool.next().await {
        match res {
            Ok(val) => {
                drop(pool);
                return Ok(val);
            }
            Err(err) => errors.push(err),
        }
    }
    Err(errors)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    #[tokio::test]
    async fn all_bounded_respects_limit_and_preserves_order() {
        let active = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let futs = (0..6).map(|i| {
            let active = Arc::clone(&active);
            let max_seen = Arc::clone(&max_seen);
            async move {
                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                max_seen.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(15)).await;
                active.fetch_sub(1, Ordering::SeqCst);
                i * 10
            }
        });
        let out = all_bounded(futs, 2).await;
        assert_eq!(out, vec![0, 10, 20, 30, 40, 50]);
        assert!(max_seen.load(Ordering::SeqCst) <= 2);
    }

    #[tokio::test]
    async fn try_all_bounded_fails_fast_and_cancels_siblings() {
        let completed_slow = Arc::new(AtomicBool::new(false));
        let slow_flag = Arc::clone(&completed_slow);
        let futs: Vec<BoxResultFuture<(), &'static str>> = vec![
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
                Err("boom")
            }),
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(200)).await;
                slow_flag.store(true, Ordering::SeqCst);
                Ok(())
            }),
        ];
        let res = try_all_bounded(futs, 2).await;
        assert_eq!(res, Err("boom"));
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!completed_slow.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn race_ok_ignores_early_error_and_cancels_slow_loser() {
        let slow_finished = Arc::new(AtomicBool::new(false));
        let slow_flag = Arc::clone(&slow_finished);
        let futs: Vec<BoxResultFuture<&'static str, &'static str>> = vec![
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(5)).await;
                Err("east down")
            }),
            Box::pin(async {
                tokio::time::sleep(Duration::from_millis(20)).await;
                Ok("eu")
            }),
            Box::pin(async move {
                tokio::time::sleep(Duration::from_millis(250)).await;
                slow_flag.store(true, Ordering::SeqCst);
                Ok("slow")
            }),
        ];
        let winner = race_ok(futs, Some(Duration::from_secs(1))).await.unwrap();
        assert_eq!(winner, "eu");
        assert!(!slow_finished.load(Ordering::SeqCst));
    }
}
