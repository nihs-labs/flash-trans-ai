//! chrF2 as in sacrebleu 2.x (`CHRF(char_order=6, word_order=0, beta=2)`):
//! character n-grams of 1..=6 with whitespace removed; precision and recall are
//! averaged over the orders and then combined with beta = 2. The corpus score
//! sums the n-gram statistics of all sentences (SPEC-023 §6.2).

use std::collections::HashMap;

const ORDER: usize = 6;
const BETA2: f64 = 4.0;

/// `[hyp_count, ref_count, matches]` for each order 1..=6.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stats([[f64; 3]; ORDER]);

fn ngrams(chars: &[char], n: usize) -> HashMap<&[char], u32> {
    let mut m = HashMap::new();
    if chars.len() >= n {
        for w in chars.windows(n) {
            *m.entry(w).or_insert(0) += 1;
        }
    }
    m
}

impl Stats {
    pub fn of(hyp: &str, reference: &str) -> Self {
        let h: Vec<char> = hyp.split_whitespace().flat_map(|w| w.chars()).collect();
        let r: Vec<char> = reference
            .split_whitespace()
            .flat_map(|w| w.chars())
            .collect();
        let mut s = Stats::default();
        for n in 1..=ORDER {
            let (hn, rn) = (ngrams(&h, n), ngrams(&r, n));
            let hc: u32 = hn.values().sum();
            let rc: u32 = rn.values().sum();
            let m: u32 = hn
                .iter()
                .map(|(g, c)| (*c).min(rn.get(g).copied().unwrap_or(0)))
                .sum();
            s.0[n - 1] = [f64::from(hc), f64::from(rc), f64::from(m)];
        }
        s
    }

    pub fn add(&mut self, o: &Stats) {
        for (a, b) in self.0.iter_mut().zip(o.0.iter()) {
            for i in 0..3 {
                a[i] += b[i];
            }
        }
    }

    /// 0..=100.
    pub fn score(&self) -> f64 {
        let (mut sp, mut sr, mut eff) = (0.0, 0.0, 0);
        for [h, r, m] in self.0 {
            if h > 0.0 && r > 0.0 {
                sp += m / h;
                sr += m / r;
                eff += 1;
            }
        }
        if eff == 0 {
            return 0.0;
        }
        let (p, r) = (sp / f64::from(eff), sr / f64::from(eff));
        if p + r == 0.0 {
            return 0.0;
        }
        100.0 * (1.0 + BETA2) * p * r / (BETA2 * p + r)
    }
}

pub fn sentence(hyp: &str, reference: &str) -> f64 {
    Stats::of(hyp, reference).score()
}

pub fn corpus<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> f64 {
    let mut t = Stats::default();
    for (h, r) in pairs {
        t.add(&Stats::of(h, r));
    }
    t.score()
}
