//! In-process fixed-window rate limiter (single gateway instance in Phase 1;
//! moves to Redis when the gateway scales out).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Counts hits per key in fixed windows.
#[derive(Debug)]
pub struct RateLimiter {
    window: Duration,
    max: u32,
    state: Mutex<HashMap<String, (Instant, u32)>>,
}

impl RateLimiter {
    /// At most `max` hits per `window` per key.
    pub fn new(max: u32, window: Duration) -> Self {
        RateLimiter {
            window,
            max,
            state: Mutex::new(HashMap::new()),
        }
    }

    /// `Err(retry_after_secs)` if the key is over its limit. Does not count a hit.
    pub fn check(&self, key: &str) -> Result<(), u64> {
        let now = Instant::now();
        let Ok(map) = self.state.lock() else {
            return Ok(());
        };
        match map.get(key) {
            Some((start, n)) if now.duration_since(*start) < self.window && *n >= self.max => {
                Err(self
                    .window
                    .saturating_sub(now.duration_since(*start))
                    .as_secs()
                    .max(1))
            }
            _ => Ok(()),
        }
    }

    /// Count one hit.
    pub fn hit(&self, key: &str) {
        let now = Instant::now();
        let Ok(mut map) = self.state.lock() else {
            return;
        };
        if map.len() > 50_000 {
            let w = self.window;
            map.retain(|_, (start, _)| now.duration_since(*start) < w);
        }
        let e = map.entry(key.to_owned()).or_insert((now, 0));
        if now.duration_since(e.0) >= self.window {
            *e = (now, 0);
        }
        e.1 = e.1.saturating_add(1);
    }

    /// Check, then count.
    pub fn allow(&self, key: &str) -> Result<(), u64> {
        self.check(key)?;
        self.hit(key);
        Ok(())
    }

    /// Forget a key (after a successful login).
    pub fn reset(&self, key: &str) {
        if let Ok(mut map) = self.state.lock() {
            map.remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_after_max_hits_and_resets() {
        let l = RateLimiter::new(2, Duration::from_secs(60));
        assert!(l.allow("a").is_ok());
        assert!(l.allow("a").is_ok());
        let retry = l.allow("a").unwrap_err();
        assert!((1..=60).contains(&retry));
        assert!(l.allow("b").is_ok());
        l.reset("a");
        assert!(l.check("a").is_ok());
    }

    #[test]
    fn window_expires() {
        let l = RateLimiter::new(1, Duration::from_millis(20));
        l.hit("k");
        assert!(l.check("k").is_err());
        std::thread::sleep(Duration::from_millis(30));
        assert!(l.allow("k").is_ok());
    }
}
