//! Rate limits, kept in memory: so many calls per key in a window of time.
//! A restart forgets them, which is fine for what they protect: sign-in
//! attempts, filings and drafts.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The most keys one limiter remembers. Past it the expired ones go, and
/// if that is not enough, all of them: a flood of new keys must not grow
/// the memory without end.
const MAX_KEYS: usize = 50_000;

/// So many calls in a window of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rate {
    /// The most calls in one window.
    pub max: u32,
    /// How long a window lasts.
    pub per: Duration,
}

/// The limits of the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rates {
    /// Sign-in attempts (starting one, and coming back from GitHub), per
    /// client address.
    pub sign_in: Rate,
    /// Decisions filed, drafts confirmed among them, per device or person.
    pub filings: Rate,
    /// Inbox drafts filed, per device or person.
    pub drafts: Rate,
}

impl Default for Rates {
    fn default() -> Self {
        Self {
            sign_in: Rate {
                max: 20,
                per: Duration::from_secs(10 * 60),
            },
            filings: Rate {
                max: 120,
                per: Duration::from_secs(60 * 60),
            },
            drafts: Rate {
                max: 300,
                per: Duration::from_secs(60 * 60),
            },
        }
    }
}

/// One limit, counted per key.
#[derive(Debug)]
pub struct Limiter {
    rate: Rate,
    windows: Mutex<HashMap<String, (Instant, u32)>>,
}

impl Limiter {
    /// A limiter for `rate`.
    pub fn new(rate: Rate) -> Self {
        Self {
            rate,
            windows: Mutex::new(HashMap::new()),
        }
    }

    /// Counts one call for `key` at `now`. `Err` with the seconds to wait
    /// when the key has used its window up.
    pub fn check(&self, key: &str, now: Instant) -> Result<(), u32> {
        let mut windows = self.windows.lock().unwrap_or_else(PoisonError::into_inner);
        if windows.len() >= MAX_KEYS && !windows.contains_key(key) {
            windows.retain(|_, (start, _)| now.duration_since(*start) < self.rate.per);
            if windows.len() >= MAX_KEYS {
                windows.clear();
            }
        }
        let window = windows.entry(key.to_owned()).or_insert((now, 0));
        if now.duration_since(window.0) >= self.rate.per {
            *window = (now, 0);
        }
        if window.1 >= self.rate.max {
            let left = self.rate.per.saturating_sub(now.duration_since(window.0));
            let seconds = u32::try_from(left.as_secs()).unwrap_or(u32::MAX);
            return Err(seconds.saturating_add(1));
        }
        window.1 += 1;
        Ok(())
    }
}

/// The key a client address is counted under. One IPv6 customer holds a
/// whole /64, so those are counted together.
pub fn address_key(address: IpAddr) -> String {
    match address {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => {
                let [a, b, c, d, ..] = v6.segments();
                format!("{a:x}:{b:x}:{c:x}:{d:x}::/64")
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limiter(max: u32, seconds: u64) -> Limiter {
        Limiter::new(Rate {
            max,
            per: Duration::from_secs(seconds),
        })
    }

    #[test]
    fn should_allow_the_limit_and_then_say_how_long_to_wait() {
        let limiter = limiter(2, 60);
        let start = Instant::now();
        assert_eq!(limiter.check("a", start), Ok(()));
        assert_eq!(limiter.check("a", start + Duration::from_secs(10)), Ok(()));
        assert_eq!(limiter.check("a", start + Duration::from_secs(20)), Err(41));
        // Another key has its own count.
        assert_eq!(limiter.check("b", start + Duration::from_secs(20)), Ok(()));
        // A refused call is not counted, and a new window starts clean.
        assert_eq!(limiter.check("a", start + Duration::from_secs(59)), Err(2));
        assert_eq!(limiter.check("a", start + Duration::from_secs(60)), Ok(()));
        assert_eq!(limiter.check("a", start + Duration::from_secs(61)), Ok(()));
        assert!(limiter.check("a", start + Duration::from_secs(62)).is_err());
    }

    #[test]
    fn should_forget_keys_when_there_are_too_many() {
        let limiter = limiter(1, 60);
        let start = Instant::now();
        for n in 0..MAX_KEYS {
            assert_eq!(limiter.check(&n.to_string(), start), Ok(()));
        }
        // Still inside the window, so nothing has expired: everything
        // goes, and counting starts again.
        assert_eq!(limiter.check("one more", start), Ok(()));
        assert_eq!(limiter.windows.lock().unwrap().len(), 1);
    }

    #[test]
    fn should_count_an_ipv6_network_as_one_client() {
        let a: IpAddr = "2001:db8:1:2:aaaa::1".parse().unwrap();
        let b: IpAddr = "2001:db8:1:2:bbbb::2".parse().unwrap();
        let other: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        assert_eq!(address_key(a), address_key(b));
        assert_ne!(address_key(a), address_key(other));
        assert_eq!(address_key("203.0.113.9".parse().unwrap()), "203.0.113.9");
        assert_eq!(
            address_key("::ffff:203.0.113.9".parse().unwrap()),
            "203.0.113.9"
        );
    }
}
