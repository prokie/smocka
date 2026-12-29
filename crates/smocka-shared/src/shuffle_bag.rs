//! Non-repeating randomized selection bag ([`ShuffleBag`]).
//!
//! Draws every item in a pool in a random order before refilling, and avoids repeating the
//! immediately preceding draw across a refill boundary whenever the pool has at least two distinct
//! items.

use rand::Rng;
use rand::seq::SliceRandom;

/// A randomized bag that cycles through all items in a pool before repeating any.
#[derive(Debug, Clone)]
pub struct ShuffleBag<T> {
    pool: Vec<T>,
    remaining: Vec<T>,
    last: Option<T>,
}

impl<T> Default for ShuffleBag<T> {
    fn default() -> Self {
        Self {
            pool: Vec::new(),
            remaining: Vec::new(),
            last: None,
        }
    }
}

impl<T: Clone + PartialEq> ShuffleBag<T> {
    /// Create a bag backed by `pool`. Items are shuffled lazily on the first draw.
    pub fn new(pool: Vec<T>) -> Self {
        Self {
            pool,
            remaining: Vec::new(),
            last: None,
        }
    }

    /// Whether the underlying pool is empty.
    pub fn is_empty(&self) -> bool {
        self.pool.is_empty()
    }

    /// How many undrawn items remain in the current cycle.
    pub fn remaining(&self) -> usize {
        self.remaining.len()
    }

    /// Update the backing pool while preserving still-valid undrawn items and adding any newly
    /// enabled items into the current cycle.
    pub fn sync_pool(&mut self, pool: &[T]) {
        if self.pool == pool {
            return;
        }
        let previous = std::mem::replace(&mut self.pool, pool.to_vec());
        self.remaining.retain(|item| self.pool.contains(item));
        if !self.remaining.is_empty() {
            for item in &self.pool {
                if !previous.contains(item) && !self.remaining.contains(item) {
                    self.remaining.push(item.clone());
                }
            }
        }
    }

    /// Draw the next random item from the bag, refilling and shuffling when exhausted.
    pub fn draw(&mut self, rng: &mut impl Rng) -> Option<T> {
        self.draw_matching(|_| true, rng)
    }

    /// Draw the next random item satisfying `predicate`, refilling the bag if no currently
    /// remaining item matches. Returns `None` if no item in the pool matches.
    pub fn draw_matching(
        &mut self,
        mut predicate: impl FnMut(&T) -> bool,
        rng: &mut impl Rng,
    ) -> Option<T> {
        if !self.pool.iter().any(&mut predicate) {
            return None;
        }
        if !self.remaining.iter().any(&mut predicate) {
            self.refill(rng);
        }
        // Scan from the back (pop order) to pick the first matching item.
        let index = self
            .remaining
            .iter()
            .rposition(&mut predicate)
            .expect("refilled bag contains at least one matching item");
        let picked = self.remaining.remove(index);
        self.last = Some(picked.clone());
        Some(picked)
    }

    /// Pick up to `count` distinct items matching `predicate`, preferring items not yet drawn in
    /// the current cycle and avoiding `avoid` whenever other matching items exist. Does **not**
    /// consume any item from the bag; call [`consume`](Self::consume) once one is actually played.
    pub fn sample_candidates(
        &mut self,
        count: usize,
        mut predicate: impl FnMut(&T) -> bool,
        avoid: Option<&T>,
        rng: &mut impl Rng,
    ) -> Vec<T> {
        if count == 0 {
            return Vec::new();
        }
        let mut matching = Vec::new();
        for item in &self.pool {
            if predicate(item) && !matching.contains(item) {
                matching.push(item.clone());
            }
        }
        if matching.is_empty() {
            return Vec::new();
        }
        let mut eligible: Vec<T> = matching
            .iter()
            .filter(|item| avoid != Some(*item))
            .cloned()
            .collect();
        if eligible.is_empty() {
            eligible = matching;
        }
        let target = count.min(eligible.len());
        if !self.remaining.iter().any(|item| eligible.contains(item)) {
            self.refill(rng);
        }

        let mut picked = Vec::with_capacity(target);
        for item in self.remaining.iter().rev() {
            if picked.len() >= target {
                break;
            }
            if eligible.contains(item) && !picked.contains(item) {
                picked.push(item.clone());
            }
        }
        if picked.len() < target {
            let mut rest: Vec<T> = eligible
                .into_iter()
                .filter(|item| !picked.contains(item))
                .collect();
            rest.shuffle(rng);
            picked.extend(rest.into_iter().take(target - picked.len()));
        }
        picked.shuffle(rng);
        picked
    }

    /// Mark `item` as played: remove one copy from the remaining cycle (if present) and remember
    /// it as the most recent draw so refills avoid repeating it back-to-back.
    pub fn consume(&mut self, item: &T) {
        if let Some(index) = self.remaining.iter().rposition(|entry| entry == item) {
            self.remaining.remove(index);
        }
        self.last = Some(item.clone());
    }

    fn refill(&mut self, rng: &mut impl Rng) {
        self.remaining.clone_from(&self.pool);
        self.remaining.shuffle(rng);
        // Avoid drawing the same item twice in a row across a refill boundary when possible.
        if self.remaining.len() > 1
            && let Some(last) = self.last.as_ref()
            && self.remaining.last() == Some(last)
            && let Some(swap_idx) = self.remaining.iter().position(|item| item != last)
        {
            let top = self.remaining.len() - 1;
            self.remaining.swap(top, swap_idx);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use rand::SeedableRng;
    use rand::rngs::StdRng;

    use super::ShuffleBag;

    #[test]
    fn draws_every_item_once_per_cycle() {
        let mut rng = StdRng::seed_from_u64(42);
        let mut bag = ShuffleBag::new(vec![1, 2, 3, 4, 5]);
        let first_cycle: Vec<i32> = (0..5).map(|_| bag.draw(&mut rng).unwrap()).collect();
        let unique: HashSet<i32> = first_cycle.iter().copied().collect();
        assert_eq!(unique.len(), 5);
        assert_eq!(bag.remaining(), 0);
    }

    #[test]
    fn avoids_back_to_back_repeat_across_refill_boundary() {
        let mut rng = StdRng::seed_from_u64(7);
        let mut bag = ShuffleBag::new(vec!["a", "b", "c"]);
        let mut prev = None;
        for _ in 0..60 {
            let next = bag.draw(&mut rng).unwrap();
            assert_ne!(Some(next), prev, "repeated {next} across refill");
            prev = Some(next);
        }
    }

    #[test]
    fn handles_empty_and_single_item_pools() {
        let mut rng = StdRng::seed_from_u64(1);
        let mut empty: ShuffleBag<u32> = ShuffleBag::new(Vec::new());
        assert!(empty.is_empty());
        assert_eq!(empty.draw(&mut rng), None);

        let mut single = ShuffleBag::new(vec![99]);
        assert_eq!(single.draw(&mut rng), Some(99));
        assert_eq!(single.draw(&mut rng), Some(99));
    }

    #[test]
    fn sync_pool_preserves_undrawn_items_and_filters_removed() {
        let mut rng = StdRng::seed_from_u64(11);
        let mut bag = ShuffleBag::new(vec![1, 2, 3, 4]);
        let first = bag.draw(&mut rng).unwrap();
        assert_eq!(bag.remaining(), 3);

        // Remove `first` and add `5`.
        let next_pool: Vec<i32> = [1, 2, 3, 4, 5]
            .into_iter()
            .filter(|&x| x != first)
            .collect();
        bag.sync_pool(&next_pool);
        assert_eq!(bag.remaining(), 4);

        let drawn: HashSet<i32> = (0..4).map(|_| bag.draw(&mut rng).unwrap()).collect();
        let expected: HashSet<i32> = next_pool.into_iter().collect();
        assert_eq!(drawn, expected);
    }

    #[test]
    fn draw_matching_filters_without_losing_other_items() {
        let mut rng = StdRng::seed_from_u64(99);
        let mut bag = ShuffleBag::new(vec![1, 2, 3, 4]);
        let even1 = bag.draw_matching(|x| x % 2 == 0, &mut rng).unwrap();
        let even2 = bag.draw_matching(|x| x % 2 == 0, &mut rng).unwrap();
        assert_ne!(even1, even2);
        assert_eq!(bag.draw_matching(|x| *x > 10, &mut rng), None);
    }

    #[test]
    fn sample_candidates_prefers_undrawn_avoids_last_and_does_not_consume() {
        let mut rng = StdRng::seed_from_u64(17);
        let mut bag = ShuffleBag::new(vec![1, 2, 3, 4, 5]);
        let candidates = bag.sample_candidates(3, |_| true, None, &mut rng);
        assert_eq!(candidates.len(), 3);
        let unique: HashSet<i32> = candidates.iter().copied().collect();
        assert_eq!(unique.len(), 3);
        // Sampling does not consume any items.
        assert_eq!(bag.remaining(), 5);

        let chosen = candidates[0];
        bag.consume(&chosen);
        assert_eq!(bag.remaining(), 4);

        // Next sample avoids `chosen` and draws from the remaining 4 undrawn items.
        let next = bag.sample_candidates(3, |_| true, Some(&chosen), &mut rng);
        assert_eq!(next.len(), 3);
        assert!(!next.contains(&chosen));

        // Consume three more so only 1 undrawn item remains: sampling 3 includes it and tops up
        // from other eligible items without repeating `avoid`.
        for item in &next {
            bag.consume(item);
        }
        assert_eq!(bag.remaining(), 1);
        let last_played = next[2];
        let topped_up = bag.sample_candidates(3, |_| true, Some(&last_played), &mut rng);
        assert_eq!(topped_up.len(), 3);
        assert!(!topped_up.contains(&last_played));
    }

    #[test]
    fn sample_candidates_handles_one_and_two_item_pools() {
        let mut rng = StdRng::seed_from_u64(23);
        let mut single = ShuffleBag::new(vec!["only"]);
        assert_eq!(
            single.sample_candidates(3, |_| true, Some(&"only"), &mut rng),
            vec!["only"]
        );

        let mut pair = ShuffleBag::new(vec!["a", "b"]);
        let round1 = pair.sample_candidates(3, |_| true, None, &mut rng);
        assert_eq!(round1.len(), 2);
        pair.consume(&round1[0]);
        let round2 = pair.sample_candidates(3, |_| true, Some(&round1[0]), &mut rng);
        assert_eq!(round2, vec![round1[1]]);
    }
}
