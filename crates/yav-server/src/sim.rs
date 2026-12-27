//! Deterministic Simulation & Fault-Injection Adapters (`yav_server::sim`).
//!
//! Test retries, rollbacks, rate-limit windows, expiration, and atomic storage
//! guarantees deterministically without `sleep` or external mocking frameworks:
//! - [`SimClock`]: manually controllable clock implementing [`Clock`].
//! - [`SimRng`]: reproducible seeded PRNG (xorshift64*).
//! - [`FaultPlan`]: triggerable fault injector (`fail_at_call`, `fail_every`, `fail_always`).
//! - [`SimFs`]: in-memory atomic filesystem proving failed writes preserve prior data.
//! - [`FaultInjectingDatabase`], [`FaultInjectingCache`], [`FaultInjectingStorage`]:
//!   composable wrappers around `yav_server::async_adapters` traits.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::async_adapters::{
    AsyncCacheAdapter, AsyncDatabaseAdapter, AsyncStorageAdapter, AsyncTxSession, BoxAsync, SqlRow,
    SqlValue, StoredObject,
};
use crate::storage::ObjectMeta;

/// Clock abstraction enabling deterministic expiration and window tests.
pub trait Clock: Send + Sync {
    fn now_epoch_ms(&self) -> u64;

    fn now_epoch_secs(&self) -> u64 {
        self.now_epoch_ms() / 1000
    }
}

/// Real wall-clock backed by `std::time::SystemTime`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_epoch_ms(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// Manually controlled deterministic clock for unit and integration tests.
#[derive(Debug, Clone)]
pub struct SimClock {
    now_ms: Arc<AtomicU64>,
}

impl SimClock {
    #[must_use]
    pub fn new(initial_epoch_ms: u64) -> Self {
        Self {
            now_ms: Arc::new(AtomicU64::new(initial_epoch_ms)),
        }
    }

    #[must_use]
    pub fn epoch_zero() -> Self {
        Self::new(0)
    }

    pub fn advance(&self, delta: Duration) {
        self.now_ms
            .fetch_add(delta.as_millis() as u64, Ordering::SeqCst);
    }

    pub fn set_ms(&self, epoch_ms: u64) {
        self.now_ms.store(epoch_ms, Ordering::SeqCst);
    }
}

impl Default for SimClock {
    fn default() -> Self {
        Self::epoch_zero()
    }
}

impl Clock for SimClock {
    fn now_epoch_ms(&self) -> u64 {
        self.now_ms.load(Ordering::SeqCst)
    }
}

/// Reproducible deterministic PRNG (`xorshift64*`) for simulation and property tests.
#[derive(Debug, Clone)]
pub struct SimRng {
    state: u64,
}

impl SimRng {
    #[must_use]
    pub fn new(seed: u64) -> Self {
        let non_zero = if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        };
        Self { state: non_zero }
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn next_usize(&mut self, upper_exclusive: usize) -> usize {
        if upper_exclusive <= 1 {
            return 0;
        }
        (self.next_u64() as usize) % upper_exclusive
    }
}

#[derive(Debug, Clone)]
enum FaultRule {
    AtCall { call_number: usize, message: String },
    Every { period: usize, message: String },
    Always { message: String },
}

/// Thread-safe fault schedule shared across cloned simulation handles.
#[derive(Debug, Clone, Default)]
pub struct FaultPlan {
    calls: Arc<AtomicUsize>,
    rules: Arc<Mutex<Vec<FaultRule>>>,
}

impl FaultPlan {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Fail strictly on the 1-based `call_number` operation.
    pub fn fail_at_call(&self, call_number: usize, message: impl Into<String>) -> &Self {
        let mut guard = self.rules.lock().unwrap_or_else(|e| e.into_inner());
        guard.push(FaultRule::AtCall {
            call_number: call_number.max(1),
            message: message.into(),
        });
        self
    }

    /// Fail every `period` calls (1-based: fails on `period`, `2 * period`, ...).
    pub fn fail_every(&self, period: usize, message: impl Into<String>) -> &Self {
        let mut guard = self.rules.lock().unwrap_or_else(|e| e.into_inner());
        guard.push(FaultRule::Every {
            period: period.max(1),
            message: message.into(),
        });
        self
    }

    /// Fail every subsequent call until [`clear`](Self::clear) is called.
    pub fn fail_always(&self, message: impl Into<String>) -> &Self {
        let mut guard = self.rules.lock().unwrap_or_else(|e| e.into_inner());
        guard.push(FaultRule::Always {
            message: message.into(),
        });
        self
    }

    /// Remove all configured fault rules and reset the call counter.
    pub fn clear(&self) {
        self.calls.store(0, Ordering::SeqCst);
        let mut guard = self.rules.lock().unwrap_or_else(|e| e.into_inner());
        guard.clear();
    }

    /// Number of operations recorded so far.
    #[must_use]
    pub fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    /// Advance the call counter and return an injected error message if a rule triggers.
    pub fn check(&self) -> Result<(), String> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        let guard = self.rules.lock().unwrap_or_else(|e| e.into_inner());
        for rule in guard.iter() {
            match rule {
                FaultRule::AtCall {
                    call_number,
                    message,
                } if *call_number == n => return Err(message.clone()),
                FaultRule::Every { period, message } if n.is_multiple_of(*period) => {
                    return Err(message.clone());
                }
                FaultRule::Always { message } => return Err(message.clone()),
                _ => {}
            }
        }
        Ok(())
    }
}

/// In-memory atomic filesystem with injectable I/O faults for crash/rollback tests.
#[derive(Debug, Clone, Default)]
pub struct SimFs {
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    faults: FaultPlan,
}

impl SimFs {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn faults(&self) -> &FaultPlan {
        &self.faults
    }

    /// Write raw bytes to `path` (subject to [`FaultPlan`]).
    pub fn write(&self, path: impl Into<String>, bytes: &[u8]) -> Result<(), String> {
        self.faults.check()?;
        let mut map = self.files.lock().unwrap_or_else(|e| e.into_inner());
        map.insert(path.into(), bytes.to_vec());
        Ok(())
    }

    /// Atomically replace `path`: if the fault triggers during staging, any
    /// prior content at `path` remains completely intact.
    pub fn write_atomic(&self, path: impl Into<String>, bytes: &[u8]) -> Result<(), String> {
        let key = path.into();
        let mut staged = bytes.to_vec();
        // Inject fault before publishing staged data to the live map.
        self.faults.check()?;
        let mut map = self.files.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::swap(&mut staged, map.entry(key).or_default());
        Ok(())
    }

    pub fn read(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        self.faults.check()?;
        let map = self.files.lock().unwrap_or_else(|e| e.into_inner());
        Ok(map.get(path).cloned())
    }

    pub fn read_text(&self, path: &str) -> Result<Option<String>, String> {
        match self.read(path)? {
            Some(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|e| format!("invalid UTF-8 in SimFs '{path}': {e}")),
            None => Ok(None),
        }
    }

    pub fn delete(&self, path: &str) -> Result<bool, String> {
        self.faults.check()?;
        let mut map = self.files.lock().unwrap_or_else(|e| e.into_inner());
        Ok(map.remove(path).is_some())
    }

    #[must_use]
    pub fn exists(&self, path: &str) -> bool {
        let map = self.files.lock().unwrap_or_else(|e| e.into_inner());
        map.contains_key(path)
    }
}

/// Wrapper around any [`AsyncDatabaseAdapter`] injecting deterministic SQL faults.
pub struct FaultInjectingDatabase<A> {
    inner: Arc<A>,
    faults: FaultPlan,
}

impl<A> FaultInjectingDatabase<A> {
    #[must_use]
    pub fn new(inner: Arc<A>, faults: FaultPlan) -> Self {
        Self { inner, faults }
    }

    #[must_use]
    pub fn faults(&self) -> &FaultPlan {
        &self.faults
    }
}

struct FaultInjectingTx {
    inner: Box<dyn AsyncTxSession>,
    faults: FaultPlan,
}

impl AsyncTxSession for FaultInjectingTx {
    fn execute<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<u64, String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.execute(sql, params).await
        })
    }

    fn query<'a>(
        &'a mut self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<Vec<SqlRow>, String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.query(sql, params).await
        })
    }

    fn commit(self: Box<Self>) -> BoxAsync<'static, Result<(), String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.commit().await
        })
    }

    fn rollback(self: Box<Self>) -> BoxAsync<'static, Result<(), String>> {
        self.inner.rollback()
    }
}

impl<A: AsyncDatabaseAdapter + 'static> AsyncDatabaseAdapter for FaultInjectingDatabase<A> {
    fn execute<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<u64, String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.execute(sql, params).await
        })
    }

    fn query<'a>(
        &'a self,
        sql: &'a str,
        params: &'a [SqlValue],
    ) -> BoxAsync<'a, Result<Vec<SqlRow>, String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.query(sql, params).await
        })
    }

    fn health_check<'a>(&'a self) -> BoxAsync<'a, bool> {
        Box::pin(async move {
            if self.faults.check().is_err() {
                return false;
            }
            self.inner.health_check().await
        })
    }

    fn begin_tx<'a>(&'a self) -> BoxAsync<'a, Result<Box<dyn AsyncTxSession>, String>> {
        Box::pin(async move {
            self.faults.check()?;
            let tx = self.inner.begin_tx().await?;
            Ok(Box::new(FaultInjectingTx {
                inner: tx,
                faults: self.faults.clone(),
            }) as Box<dyn AsyncTxSession>)
        })
    }

    fn list_tables<'a>(&'a self) -> BoxAsync<'a, Result<Vec<String>, String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.list_tables().await
        })
    }
}

/// Wrapper around any [`AsyncCacheAdapter`] injecting deterministic cache faults.
pub struct FaultInjectingCache<A> {
    inner: Arc<A>,
    faults: FaultPlan,
}

impl<A> FaultInjectingCache<A> {
    #[must_use]
    pub fn new(inner: Arc<A>, faults: FaultPlan) -> Self {
        Self { inner, faults }
    }
}

impl<A: AsyncCacheAdapter + 'static> AsyncCacheAdapter for FaultInjectingCache<A> {
    fn get<'a>(&'a self, key: &'a str) -> BoxAsync<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.get(key).await
        })
    }

    fn set<'a>(
        &'a self,
        key: &'a str,
        value: &'a str,
        ttl: Duration,
        tags: &'a [&'a str],
    ) -> BoxAsync<'a, Result<(), String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.set(key, value, ttl, tags).await
        })
    }

    fn invalidate_key<'a>(&'a self, key: &'a str) -> BoxAsync<'a, Result<bool, String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.invalidate_key(key).await
        })
    }

    fn invalidate_tag<'a>(&'a self, tag: &'a str) -> BoxAsync<'a, Result<usize, String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.invalidate_tag(tag).await
        })
    }
}

/// Wrapper around any [`AsyncStorageAdapter`] injecting deterministic object-storage faults.
pub struct FaultInjectingStorage<A> {
    inner: Arc<A>,
    faults: FaultPlan,
}

impl<A> FaultInjectingStorage<A> {
    #[must_use]
    pub fn new(inner: Arc<A>, faults: FaultPlan) -> Self {
        Self { inner, faults }
    }
}

impl<A: AsyncStorageAdapter + 'static> AsyncStorageAdapter for FaultInjectingStorage<A> {
    fn put_object<'a>(
        &'a self,
        key: &'a str,
        content_type: &'a str,
        bytes: Vec<u8>,
    ) -> BoxAsync<'a, Result<ObjectMeta, String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.put_object(key, content_type, bytes).await
        })
    }

    fn get_object<'a>(
        &'a self,
        key: &'a str,
    ) -> BoxAsync<'a, Result<Option<StoredObject>, String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.get_object(key).await
        })
    }

    fn delete_object<'a>(&'a self, key: &'a str) -> BoxAsync<'a, Result<bool, String>> {
        Box::pin(async move {
            self.faults.check()?;
            self.inner.delete_object(key).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim_clock_and_rng_are_deterministic() {
        let clock = SimClock::new(1_000);
        assert_eq!(clock.now_epoch_secs(), 1);
        clock.advance(Duration::from_secs(59));
        assert_eq!(clock.now_epoch_secs(), 60);

        let mut a = SimRng::new(12345);
        let mut b = SimRng::new(12345);
        assert_eq!(a.next_u64(), b.next_u64());
        assert_eq!(a.next_usize(100), b.next_usize(100));
    }

    #[test]
    fn sim_fs_atomic_write_preserves_prior_content_on_fault() {
        let fs = SimFs::new();
        fs.write("/config.toml", b"version = 1").unwrap();
        fs.faults().fail_at_call(2, "simulated EIO");
        let err = fs.write_atomic("/config.toml", b"version = 2");
        assert!(err.is_err());
        assert_eq!(
            fs.read_text("/config.toml").unwrap().as_deref(),
            Some("version = 1")
        );
    }

    #[cfg(feature = "sqlite")]
    #[tokio::test]
    async fn fault_injecting_db_triggers_tx_rollback() {
        let db = Arc::new(
            crate::async_adapters::AsyncSqliteAdapter::connect("sqlite::memory:")
                .await
                .unwrap(),
        );
        db.execute(
            "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT)",
            &[],
        )
        .await
        .unwrap();
        let faults = FaultPlan::new();
        let wrapped = FaultInjectingDatabase::new(db.clone(), faults.clone());

        let mut tx = wrapped.begin_tx().await.unwrap();
        tx.execute(
            "INSERT INTO notes (id, body) VALUES ($1, $2)",
            &[SqlValue::I64(1), SqlValue::Text("first".into())],
        )
        .await
        .unwrap();
        // Fault the commit itself (call #3: begin_tx=1, execute=2, commit=3).
        faults.fail_at_call(3, "simulated disk full on commit");
        assert!(tx.commit().await.is_err());

        let rows = db.query("SELECT body FROM notes", &[]).await.unwrap();
        assert!(rows.is_empty());
    }
}
