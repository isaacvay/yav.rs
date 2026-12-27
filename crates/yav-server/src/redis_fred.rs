//! Production Redis adapter backed by [`fred`] (`feature = "redis-fred"`).
//!
//! Complements the zero-dependency pure-Rust [`crate::redis::RedisClient`] with
//! `fred`'s battle-tested connection pooling, cluster/sentinel routing, RESP3
//! support, automatic reconnection, and `rustls` TLS.

#![cfg(feature = "redis-fred")]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fred::prelude::*;

use crate::async_adapters::{AsyncCacheAdapter, AsyncLockBackend, BoxAsync};
use crate::distributed_lock::DistributedLock;

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn generate_lock_token() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).map_err(|e| format!("OS CSPRNG unavailable: {e}"))?;
    let mut out = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    Ok(out)
}

/// Pooled Redis adapter wrapping [`fred::clients::Pool`] and implementing
/// [`AsyncCacheAdapter`] and [`AsyncLockBackend`].
#[derive(Clone)]
pub struct FredRedisAdapter {
    pool: Pool,
}

impl std::fmt::Debug for FredRedisAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FredRedisAdapter")
            .field("pool_size", &self.pool.size())
            .finish()
    }
}

impl FredRedisAdapter {
    /// Connect to Redis from a `redis://` or `rediss://` URL using a pool of `pool_size` connections.
    pub async fn connect_url(url: &str, pool_size: usize) -> Result<Self, String> {
        let config = Config::from_url(url).map_err(|e| format!("Invalid Redis URL: {e}"))?;
        let pool = Pool::new(config, None, None, None, pool_size.max(1))
            .map_err(|e| format!("Failed creating fred pool: {e}"))?;
        pool.init()
            .await
            .map_err(|e| format!("Failed connecting fred pool: {e}"))?;
        Ok(Self { pool })
    }

    /// Wrap an already-initialized [`Pool`].
    #[must_use]
    pub fn from_pool(pool: Pool) -> Self {
        Self { pool }
    }

    /// Access the underlying [`Pool`] for cluster/stream/advanced commands.
    #[must_use]
    pub fn pool(&self) -> &Pool {
        &self.pool
    }

    /// Execute `PING` and verify connectivity.
    pub async fn ping(&self) -> Result<String, String> {
        self.pool
            .ping(None)
            .await
            .map_err(|e| format!("fred PING failed: {e}"))
    }

    /// Publish a message onto a Redis Pub/Sub channel.
    pub async fn publish(&self, channel: &str, message: &str) -> Result<i64, String> {
        self.pool
            .next()
            .publish(channel, message)
            .await
            .map_err(|e| format!("fred PUBLISH failed: {e}"))
    }
}

impl AsyncCacheAdapter for FredRedisAdapter {
    fn get<'a>(&'a self, key: &'a str) -> BoxAsync<'a, Result<Option<String>, String>> {
        Box::pin(async move {
            self.pool
                .get(key)
                .await
                .map_err(|e| format!("fred GET failed: {e}"))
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
            let exp = Expiration::PX(ttl.as_millis().max(1) as i64);
            self.pool
                .set::<(), _, _>(key, value, Some(exp), None, false)
                .await
                .map_err(|e| format!("fred SET failed: {e}"))?;
            for tag in tags {
                let tag_key = format!("yav:tag:{tag}");
                let _: i64 = self
                    .pool
                    .sadd(&tag_key, key)
                    .await
                    .map_err(|e| format!("fred SADD failed: {e}"))?;
            }
            Ok(())
        })
    }

    fn invalidate_key<'a>(&'a self, key: &'a str) -> BoxAsync<'a, Result<bool, String>> {
        Box::pin(async move {
            let deleted: i64 = self
                .pool
                .del(key)
                .await
                .map_err(|e| format!("fred DEL failed: {e}"))?;
            Ok(deleted > 0)
        })
    }

    fn invalidate_tag<'a>(&'a self, tag: &'a str) -> BoxAsync<'a, Result<usize, String>> {
        Box::pin(async move {
            let tag_key = format!("yav:tag:{tag}");
            let members: Vec<String> = self
                .pool
                .smembers(&tag_key)
                .await
                .map_err(|e| format!("fred SMEMBERS failed: {e}"))?;
            let count = members.len();
            if !members.is_empty() {
                let _: i64 = self
                    .pool
                    .del(members)
                    .await
                    .map_err(|e| format!("fred DEL tag members failed: {e}"))?;
            }
            let _: i64 = self
                .pool
                .del(&tag_key)
                .await
                .map_err(|e| format!("fred DEL tag set failed: {e}"))?;
            Ok(count)
        })
    }
}

impl AsyncLockBackend for FredRedisAdapter {
    fn try_acquire<'a>(
        &'a self,
        resource: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> BoxAsync<'a, Result<Option<DistributedLock>, String>> {
        Box::pin(async move {
            let token = generate_lock_token()?;
            let lock_key = format!("yav:lock:{resource}");
            let exp = Expiration::PX(ttl.as_millis().max(1) as i64);
            let res: Option<String> = self
                .pool
                .set(
                    &lock_key,
                    token.as_str(),
                    Some(exp),
                    Some(SetOptions::NX),
                    false,
                )
                .await
                .map_err(|e| format!("fred SET NX failed: {e}"))?;
            if res.is_some() {
                Ok(Some(DistributedLock {
                    resource: resource.to_string(),
                    owner: owner.to_string(),
                    token,
                    expires_at_ms: now_epoch_ms().saturating_add(ttl.as_millis() as u64),
                }))
            } else {
                Ok(None)
            }
        })
    }

    fn release<'a>(
        &'a self,
        resource: &'a str,
        token: &'a str,
    ) -> BoxAsync<'a, Result<bool, String>> {
        Box::pin(async move {
            const LUA: &str = "if redis.call('GET', KEYS[1]) == ARGV[1] then return redis.call('DEL', KEYS[1]) else return 0 end";
            let lock_key = format!("yav:lock:{resource}");
            let deleted: i64 = self
                .pool
                .eval(LUA, vec![lock_key], vec![token.to_string()])
                .await
                .map_err(|e| format!("fred EVAL release failed: {e}"))?;
            Ok(deleted > 0)
        })
    }

    fn renew<'a>(
        &'a self,
        resource: &'a str,
        token: &'a str,
        ttl: Duration,
    ) -> BoxAsync<'a, Result<bool, String>> {
        Box::pin(async move {
            const LUA: &str = "if redis.call('GET', KEYS[1]) == ARGV[1] then return redis.call('PEXPIRE', KEYS[1], ARGV[2]) else return 0 end";
            let lock_key = format!("yav:lock:{resource}");
            let ms = ttl.as_millis().max(1).to_string();
            let renewed: i64 = self
                .pool
                .eval(LUA, vec![lock_key], vec![token.to_string(), ms])
                .await
                .map_err(|e| format!("fred EVAL renew failed: {e}"))?;
            Ok(renewed > 0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fred_config_rejects_invalid_url() {
        assert!(Config::from_url("not-a-redis-url").is_err());
    }
}
