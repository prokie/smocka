//! Bounded per-IP rate limiting for room creation and wrong-code guessing.

use std::collections::HashMap;
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// Default maximum `CreateRoom` requests accepted per source IP per minute.
pub const DEFAULT_CREATES_PER_MINUTE: usize = 12;

/// Default maximum wrong room codes per source IP per minute, before its joins are refused for the
/// rest of that minute. Plenty for typos, even from several players behind one router, but too few
/// to find a room by trying codes.
pub const DEFAULT_WRONG_CODES_PER_MINUTE: usize = 20;

/// How many IPs' room creations a relay remembers at once, so spoofed create packets cannot grow
/// `create_history` without bound.
pub(crate) const MAX_TRACKED_CREATORS: usize = 10_000;

/// How many IPs' wrong codes a relay keeps count of at once. Senders can make up their address, so
/// without a cap they could fill the relay's memory. IPs past it aren't limited, rather than kept
/// from joining.
pub(crate) const MAX_TRACKED_GUESSERS: usize = 10_000;

/// The minute that per-IP limits count over.
pub(crate) const RATE_WINDOW: Duration = Duration::from_secs(60);

/// The wrong room codes from one IP in the [`RATE_WINDOW`] that started with the first of them.
#[derive(Debug, Clone, Copy)]
struct WrongCodes {
    since: Instant,
    count: usize,
}

#[derive(Default)]
pub(crate) struct RateLimiter {
    create_history: HashMap<IpAddr, Vec<Instant>>,
    wrong_codes: HashMap<IpAddr, WrongCodes>,
}

impl RateLimiter {
    pub(crate) fn allow_create(&mut self, ip: IpAddr, now: Instant, limit: usize) -> bool {
        if limit == 0 {
            return true;
        }
        if !self.create_history.contains_key(&ip)
            && self.create_history.len() >= MAX_TRACKED_CREATORS
        {
            self.create_history.retain(|_, times| {
                times.retain(|&t| now.saturating_duration_since(t) < RATE_WINDOW);
                !times.is_empty()
            });
            if self.create_history.len() >= MAX_TRACKED_CREATORS {
                return false;
            }
        }
        let history = self.create_history.entry(ip).or_default();
        history.retain(|&t| now.saturating_duration_since(t) < RATE_WINDOW);
        if history.len() >= limit {
            return false;
        }
        history.push(now);
        true
    }

    /// Whether `ip` has used up its wrong room codes for now.
    pub(crate) fn is_blocked_guesser(&self, ip: IpAddr, now: Instant, limit: usize) -> bool {
        limit != 0
            && self.wrong_codes.get(&ip).is_some_and(|wrong| {
                wrong.count >= limit && now.saturating_duration_since(wrong.since) < RATE_WINDOW
            })
    }

    /// Record a wrong room code from `ip`. Returns `true` when `ip` hits `limit` for the first
    /// time in its window.
    pub(crate) fn count_wrong_code(&mut self, ip: IpAddr, now: Instant, limit: usize) -> bool {
        let full = self.wrong_codes.len() >= MAX_TRACKED_GUESSERS;
        if limit == 0 || (full && !self.wrong_codes.contains_key(&ip)) {
            return false;
        }
        let fresh = WrongCodes {
            since: now,
            count: 0,
        };
        let wrong = self.wrong_codes.entry(ip).or_insert(fresh);
        if now.saturating_duration_since(wrong.since) >= RATE_WINDOW {
            *wrong = fresh;
        }
        wrong.count += 1;
        wrong.count == limit
    }

    pub(crate) fn prune_expired(&mut self, now: Instant) {
        self.create_history.retain(|_, times| {
            times.retain(|&t| now.saturating_duration_since(t) < RATE_WINDOW);
            !times.is_empty()
        });
        self.wrong_codes
            .retain(|_, wrong| now.saturating_duration_since(wrong.since) < RATE_WINDOW);
    }

    #[cfg(test)]
    pub(crate) fn tracked_creators(&self) -> usize {
        self.create_history.len()
    }

    #[cfg(test)]
    pub(crate) fn tracked_guessers(&self) -> usize {
        self.wrong_codes.len()
    }
}
