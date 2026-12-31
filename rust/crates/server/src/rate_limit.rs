use crate::{
    config::Config,
    error::{ApiError, ApiResult},
};
use axum::http::HeaderValue;
use hmac::{Hmac, Mac};
use serde_json::json;
use sha2::Sha256;
use std::{
    collections::{HashMap, VecDeque},
    time::Instant,
};
#[derive(Default)]
pub struct RateLimiter {
    buckets: tokio::sync::Mutex<HashMap<String, VecDeque<Instant>>>,
}
impl RateLimiter {
    fn key(namespace: &str, value: &str, c: &Config) -> String {
        let secret = if c.rate_limit_secret.is_empty() {
            &c.jwt_secret
        } else {
            &c.rate_limit_secret
        };
        let mut h = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts key");
        h.update(format!("{namespace}:{value}").as_bytes());
        hex::encode(h.finalize().into_bytes())
    }
    fn reject(retry: u64) -> ApiError {
        let mut e = ApiError::new(
            429,
            "RATE_LIMIT_EXCEEDED",
            "Превышен лимит запросов. Повторите попытку позже.",
        );
        *e.meta = json!({"retry_after_sec":retry});
        if let Ok(v) = HeaderValue::from_str(&retry.to_string()) {
            e.headers.insert("retry-after", v);
        }
        e
    }
    async fn window(&self, key: String, limit: usize, seconds: u64, record: bool) -> ApiResult<()> {
        let mut all = self.buckets.lock().await;
        let now = Instant::now();
        if all.len() > 100_000 {
            all.retain(|_, v| {
                v.back()
                    .is_some_and(|i| now.duration_since(*i).as_secs() < 300)
            });
        }
        let q = all.entry(key).or_default();
        while q
            .front()
            .is_some_and(|t| now.duration_since(*t).as_secs() >= seconds)
        {
            q.pop_front();
        }
        if q.len() >= limit {
            return Err(Self::reject(seconds - now.duration_since(q[0]).as_secs()));
        }
        if record {
            q.push_back(now)
        }
        Ok(())
    }
    pub async fn check(&self, namespace: &str, client: &str, c: &Config) -> ApiResult<()> {
        if c.rate_limit_enabled {
            self.window(Self::key(namespace, client, c), 10, 60, true)
                .await?
        }
        Ok(())
    }
    pub async fn ensure_login(&self, login: &str, c: &Config) -> ApiResult<()> {
        self.window(Self::key("login_fail", login, c), 5, 300, false)
            .await
    }
    pub async fn failed_login(&self, login: &str, c: &Config) {
        let _ = self
            .window(Self::key("login_fail", login, c), usize::MAX, 300, true)
            .await;
    }
    pub async fn clear_login(&self, login: &str, c: &Config) {
        self.buckets
            .lock()
            .await
            .remove(&Self::key("login_fail", login, c));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn eleventh_request_is_limited() {
        let r = RateLimiter::default();
        let c = Config::from_lookup(|_| None).unwrap();
        for _ in 0..10 {
            r.check("login", "client", &c).await.unwrap()
        }
        let e = r.check("login", "client", &c).await.unwrap_err();
        assert_eq!(e.status, 429);
        assert!(e.headers.contains_key("retry-after"));
        r.check("refresh", "client", &c).await.unwrap();
    }
}
