//! How often do the salience and recency boosts reorder the top ten (#1886)?
//!
//! LongMemEval cannot answer this: it imports each haystack in one batch, so
//! every memory has the same write time. Here the write times differ, the
//! right order is known (a memory sharing more of the query's words is the
//! better match) and the embedder is the deterministic keyword one.
//!
//! ```bash
//! UTEKE_BENCH_OUT=out.json cargo test -p uteke-core --lib boost_reorder_bench -- --ignored --nocapture
//! ```

use serde_json::{Value, json};

use crate::memory::types::{Memory, SearchResult};
use crate::salience_recency::{SalienceRecencyConfig, apply_boosts, recency_score, salience_score};
use crate::test_support::open_keyword;
use crate::{RecallStrategy, Uteke};

const TOPICS: usize = 40;
/// Memories per topic that share this many of the query's five words.
const SHARED: [(usize, usize); 5] = [(5, 2), (4, 3), (3, 5), (2, 7), (1, 8)];
const LIMIT: usize = 10;

/// Deterministic pseudo-random numbers, so a run repeats exactly.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) % below
    }
}

/// A fixed clock: ages must not depend on how long a run takes.
fn now() -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp(1_798_675_200, 0).unwrap()
}

fn topic_word(topic: usize, word: usize) -> String {
    format!("topic{topic}word{word}")
}

fn query(topic: usize) -> String {
    (0..5)
        .map(|w| topic_word(topic, w))
        .collect::<Vec<_>>()
        .join(" ")
}

/// How many of the query's words `m` shares: its relevance.
fn relevance(m: &Memory, topic: usize) -> usize {
    (0..5)
        .filter(|w| m.content.split(' ').any(|c| c == topic_word(topic, *w)))
        .count()
}

/// A store of 1,000 memories written over the last `max_age_days` days.
fn store(max_age_days: u64, vary_importance: bool) -> Uteke {
    let u = open_keyword();
    let mut rng = Lcg(1886);
    for topic in 0..TOPICS {
        for (shared, count) in SHARED {
            for _ in 0..count {
                let first = rng.next(5) as usize;
                let mut words: Vec<String> = (0..shared)
                    .map(|i| topic_word(topic, (first + i) % 5))
                    .collect();
                words.extend((shared..10).map(|_| format!("filler{}", rng.next(400))));
                let id = u.remember(&words.join(" "), &[], None, None).unwrap();
                let age = rng.next(max_age_days * 24 + 1) as i64;
                let ts = (now() - chrono::Duration::hours(age)).to_rfc3339();
                let importance = if vary_importance {
                    rng.next(101) as f64 / 100.0
                } else {
                    0.5
                };
                u.store
                    .conn
                    .execute(
                        "UPDATE memories SET created_at = ?1, importance = ?2 WHERE id = ?3",
                        rusqlite::params![ts, importance, id],
                    )
                    .unwrap();
            }
        }
    }
    u
}

/// The ways to combine a score with the two axes.
#[derive(Clone, Copy)]
enum Rule {
    /// Today: each axis adds a share of the score.
    Share,
    /// Before #1878: each axis added up to 0.1, whatever the scale.
    Fixed,
    /// Scores divided by the best one, then the fixed amount.
    Normalised,
}

fn ranked(window: &[SearchResult], rule: Rule) -> Vec<Memory> {
    let config = SalienceRecencyConfig::default();
    let now = now();
    let best = window
        .iter()
        .map(|r| r.score)
        .fold(f32::MIN_POSITIVE, f32::max);
    let mut scored: Vec<(f32, Memory)> = window
        .iter()
        .map(|r| {
            let extra = salience_score(&r.memory) * config.salience_weight
                + recency_score(&r.memory, now) * config.recency_weight;
            let score = match rule {
                Rule::Share => apply_boosts(r.score, &r.memory, now, config),
                Rule::Fixed => r.score + extra,
                Rule::Normalised => r.score / best + extra,
            };
            (score, r.memory.clone())
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().take(LIMIT).map(|(_, m)| m).collect()
}

/// Ranking quality of a top ten against the best possible one (1.0).
fn ndcg(top: &[Memory], topic: usize) -> f64 {
    let gain = |rel: usize, at: usize| (2f64.powi(rel as i32) - 1.0) / (at as f64 + 2.0).log2();
    let got: f64 = top
        .iter()
        .enumerate()
        .map(|(i, m)| gain(relevance(m, topic), i))
        .sum();
    let ideal: f64 = SHARED
        .iter()
        .flat_map(|(rel, n)| std::iter::repeat_n(*rel, *n))
        .take(LIMIT)
        .enumerate()
        .map(|(i, rel)| gain(rel, i))
        .sum();
    got / ideal
}

fn round(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

fn measure(u: &Uteke, strategy: RecallStrategy) -> Value {
    let windows: Vec<Vec<SearchResult>> = (0..TOPICS)
        .map(|t| {
            u.compute_recall(strategy, &query(t), 4 * LIMIT + 16, None, None, 0.0)
                .unwrap()
        })
        .collect();
    let n = TOPICS as f64;
    let plain: Vec<Vec<Memory>> = windows
        .iter()
        .map(|w| w.iter().take(LIMIT).map(|r| r.memory.clone()).collect())
        .collect();
    let mut out = json!({
        "no_boost": { "ndcg_at_10": round(plain.iter().enumerate().map(|(t, p)| ndcg(p, t)).sum::<f64>() / n) }
    });
    for (name, rule) in [
        ("share_of_score", Rule::Share),
        ("fixed_amount", Rule::Fixed),
        ("normalised_plus_fixed", Rule::Normalised),
    ] {
        let (mut first, mut order, mut replaced, mut quality) = (0, 0, 0, 0.0);
        for (t, window) in windows.iter().enumerate() {
            let top = ranked(window, rule);
            let ids = |v: &[Memory]| v.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
            let (before, after) = (ids(&plain[t]), ids(&top));
            first += usize::from(before.first() != after.first());
            order += usize::from(before != after);
            replaced += after.iter().filter(|id| !before.contains(id)).count();
            quality += ndcg(&top, t);
        }
        out[name] = json!({
            "queries_with_another_first_result": round(first as f64 / n),
            "queries_with_another_order": round(order as f64 / n),
            "results_replaced_per_query": round(replaced as f64 / n),
            "ndcg_at_10": round(quality / n),
        });
    }
    out
}

#[test]
#[ignore = "benchmark; run by hand (see the module docs)"]
fn boost_reorder_rate() {
    let mut runs = Vec::new();
    for vary_importance in [false, true] {
        for max_age_days in [0, 90, 365] {
            let u = store(max_age_days, vary_importance);
            for strategy in [
                RecallStrategy::Fusion,
                RecallStrategy::Hybrid,
                RecallStrategy::Vector,
            ] {
                runs.push(json!({
                    "strategy": format!("{strategy:?}").to_lowercase(),
                    "max_age_days": max_age_days,
                    "importance": if vary_importance { "0.00-1.00" } else { "0.50" },
                    "rules": measure(&u, strategy),
                }));
            }
        }
    }
    let report = json!({
        "config": {
            "memories": TOPICS * SHARED.iter().map(|(_, n)| n).sum::<usize>(),
            "queries": TOPICS, "limit": LIMIT, "window": 4 * LIMIT + 16,
            "salience_weight": 0.1, "recency_weight": 0.1,
            "embedder": "keyword-test-embedder", "seed": 1886,
        },
        "runs": runs,
    });
    let text = serde_json::to_string_pretty(&report).unwrap();
    match std::env::var("UTEKE_BENCH_OUT") {
        Ok(path) => std::fs::write(path, text + "\n").unwrap(),
        Err(_) => println!("{text}"),
    }
}
