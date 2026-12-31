//! Salience and recency must not push a clearly better match down (#1878).

use crate::test_support::open_keyword;
use crate::{RecallStrategy, Uteke};

const QUERY: &str = "postgres backup schedule nightly";

/// Make `id` `days` old and forget any cached ranking.
fn age(u: &Uteke, id: &str, days: i64) {
    let ts = (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339();
    u.store
        .conn
        .execute(
            "UPDATE memories SET created_at = ?1 WHERE id = ?2",
            [ts.as_str(), id],
        )
        .unwrap();
    u.recall_cache.invalidate_namespace("default");
}

/// 1-based rank of `id` for [`QUERY`].
fn rank(u: &Uteke, id: &str, strategy: RecallStrategy) -> usize {
    let hits = u
        .recall_hybrid(QUERY, 16, None, None, strategy, 0.0)
        .unwrap();
    1 + hits.iter().position(|h| h.memory.id == id).unwrap()
}

#[test]
fn an_older_answer_stays_above_fresh_unrelated_memories() {
    let u = open_keyword();
    let answer = u
        .remember(
            "postgres backup schedule runs nightly at two",
            &[],
            None,
            None,
        )
        .unwrap();
    for i in 0..15 {
        // Shares one word with the query.
        let note = format!("postgres note number{i} topic{i} other{i} words{i}");
        u.remember(&note, &[], None, None).unwrap();
    }

    // Default weights. With the fixed boost of up to 0.1 per axis the fusion
    // rank was 6 at 7 days and 16 of 16 from 30 days.
    for strategy in [RecallStrategy::Fusion, RecallStrategy::Hybrid] {
        for days in [0, 7, 30] {
            age(&u, &answer, days);
            assert_eq!(rank(&u, &answer, strategy), 1, "{strategy:?}, {days} days");
        }
        // Older than that it can still slip behind a few close scores.
        age(&u, &answer, 90);
        let at_90 = rank(&u, &answer, strategy);
        assert!(at_90 <= 3, "{strategy:?}, 90 days: rank {at_90}");
    }
}

#[test]
fn the_newer_of_two_equal_matches_ranks_first() {
    let u = open_keyword();
    let text = "postgres backup schedule nightly";
    let a = u
        .remember(&format!("{text} alpha"), &[], None, None)
        .unwrap();
    let b = u
        .remember(&format!("{text} bravo"), &[], None, None)
        .unwrap();
    for strategy in [RecallStrategy::Fusion, RecallStrategy::Hybrid] {
        for (old, new) in [(&a, &b), (&b, &a)] {
            age(&u, old, 180);
            age(&u, new, 0);
            assert_eq!(rank(&u, new, strategy), 1, "{strategy:?}");
        }
    }
}
