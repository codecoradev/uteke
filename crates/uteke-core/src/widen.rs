//! How far a recall looks for rows that a filter keeps (#1756).
//!
//! A filter runs on ranked candidates, so asking for exactly `limit` of them
//! returns too few. Every layer that filters follows one policy: look at
//! [`first_window`] candidates, then at four times as many, and straight at
//! the largest window when a pass keeps nothing (#1671).
//!
//! | Layer | Largest window |
//! |---|---|
//! | `ResultFilter::fetch` (`strict`, `min_trust`) | [`MAX_WINDOW`] |
//! | `recall_inner` (namespace, tags, metadata, the memories of a point in time) | [`index_cap`] |
//! | entity, category and `where` after a strategy | the first window, no second pass |
//!
//! The last one does not widen on purpose. An entity often has fewer memories
//! than the limit, so it would run the strategy again at the largest window on
//! almost every such recall. It says in [`Pass::exhausted`] whether there was
//! more to look at, so a layer around it can still widen.
//!
//! `recall_unified` returns at most 50 rows whatever it is asked for, so a
//! filter around it ends at 50 candidates.
//!
//! A room recall is not a filter in this sense: it knows its candidates and
//! scores the ones a search missed, so it has its own bound (`room_ops`).

use crate::error::Error;

/// Largest candidate window a strategy is asked for.
pub const MAX_WINDOW: usize = 1000;

/// Candidates of the first pass: three times the limit, at least ten more.
pub(crate) fn first_window(limit: usize) -> usize {
    limit.saturating_mul(3).max(limit.saturating_add(10))
}

/// Largest window of a vector index search. Cheaper than a strategy, so a
/// large limit may look further than [`MAX_WINDOW`].
pub(crate) fn index_cap(limit: usize) -> usize {
    limit.saturating_mul(27).max(MAX_WINDOW)
}

/// What one pass found.
pub(crate) struct Pass<T> {
    /// The candidates the filter keeps, best first.
    pub(crate) kept: Vec<T>,
    /// There were no more candidates than the window.
    pub(crate) exhausted: bool,
}

impl<T> Pass<T> {
    /// A pass over a source that does not filter: a short list is all it has.
    pub(crate) fn full(kept: Vec<T>, window: usize) -> Self {
        Self {
            exhausted: kept.len() < window,
            kept,
        }
    }
}

/// Run `pass(window)` over growing windows until `limit` rows are kept, the
/// candidates run out or the window reaches `cap`. Returns at most `limit`.
pub(crate) fn widen<T>(
    limit: usize,
    cap: usize,
    mut pass: impl FnMut(usize) -> Result<Pass<T>, Error>,
) -> Result<Vec<T>, Error> {
    let mut window = first_window(limit).min(cap);
    loop {
        let Pass {
            mut kept,
            exhausted,
        } = pass(window)?;
        if kept.len() >= limit || exhausted || window >= cap {
            kept.truncate(limit);
            return Ok(kept);
        }
        window = if kept.is_empty() {
            cap
        } else {
            window.saturating_mul(4).min(cap)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recall_exec::{RecallDefaults, RecallOutput};
    use crate::test_support::open_keyword;
    use crate::{RecallInput, RecallRequest, Uteke};

    /// 40 memories that match best but are in the namespace `noise`, the two to
    /// find, and 40 better matches written later. Also a time between the two.
    fn layered() -> (Uteke, String) {
        let u = open_keyword();
        let entity = |e: &str| Some(serde_json::json!({"entity": e}));
        for i in 0..40 {
            let text = format!("quartz quartz quartz other{i}");
            u.remember(&text, &[], entity("needle"), Some("noise"))
                .unwrap();
        }
        for i in 0..2 {
            let text = format!("quartz needle{i} one two three four five");
            u.remember(&text, &["room"], entity("needle"), None)
                .unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        let then = chrono::Utc::now().to_rfc3339();
        std::thread::sleep(std::time::Duration::from_millis(20));
        for i in 0..40 {
            let e = if i % 2 == 0 { "needle" } else { "hay" };
            u.remember(&format!("quartz quartz newer{i}"), &[], entity(e), None)
                .unwrap();
        }
        (u, then)
    }

    fn found(u: &Uteke, input: RecallInput, strict: Option<f64>) -> Vec<String> {
        let request = RecallRequest::decode(input).unwrap();
        let defaults = RecallDefaults {
            min_score_strict: strict,
            ..RecallDefaults::default()
        };
        let RecallOutput::Memories { results, .. } = u.run_recall(&request, defaults).unwrap()
        else {
            panic!("a memory recall")
        };
        let mut texts: Vec<String> = results.into_iter().map(|r| r.memory.content).collect();
        texts.sort();
        texts
    }

    fn needles(texts: &[String]) -> bool {
        texts.len() == 2 && (0..2).all(|i| texts[i].contains(&format!("needle{i}")))
    }

    #[test]
    fn a_point_in_time_an_entity_and_a_namespace_compose() {
        let (u, then) = layered();
        for limit in [2, 5] {
            let got = found(
                &u,
                RecallInput {
                    query: "quartz".into(),
                    limit: Some(limit),
                    namespace: Some("default".into()),
                    entity: Some("needle".into()),
                    at: Some(then.clone()),
                    ..RecallInput::default()
                },
                None,
            );
            assert!(needles(&got), "limit {limit}: {got:?}");
        }
    }

    /// The entity filter shortens the list the strict filter sees. That used
    /// to look like the end of the candidates.
    #[test]
    fn strict_looks_further_when_an_entity_filter_ran_first() {
        let u = open_keyword();
        for i in 0..60 {
            u.remember(&format!("quartz quartz hay{i}"), &[], None, None)
                .unwrap();
        }
        let entity = serde_json::json!({"entity": "needle"});
        for i in 0..2 {
            let text = format!("quartz needle{i} one two");
            u.remember(&text, &[], Some(entity.clone()), None).unwrap();
        }
        let got = found(
            &u,
            RecallInput {
                query: "quartz".into(),
                limit: Some(2),
                strategy: Some("vector".into()),
                entity: Some("needle".into()),
                strict: true,
                ..RecallInput::default()
            },
            Some(0.1),
        );
        assert!(needles(&got), "{got:?}");
    }

    /// A room has its own window, and still returns its memories from behind
    /// better matches outside it.
    #[test]
    fn a_room_is_not_hidden_by_better_matches_outside_it() {
        let (u, _) = layered();
        u.create_room("project:needles", None, "default").unwrap();
        for m in u.list(Some("room"), 10, 0, None).unwrap() {
            u.add_memory_to_room(&m.id, "project:needles", "test")
                .unwrap();
        }
        let mut got: Vec<String> = u
            .recall_room_semantic_filtered("project:needles", "quartz", 5, None, 0.0, None)
            .unwrap()
            .into_iter()
            .map(|r| r.memory.content)
            .collect();
        got.sort();
        assert!(needles(&got), "{got:?}");
    }

    #[test]
    fn no_window_passes_the_cap() {
        let mut asked = Vec::new();
        widen(400, MAX_WINDOW, |w| {
            asked.push(w);
            Ok(Pass::full(vec![0; w / 100], w + 1))
        })
        .unwrap();
        assert_eq!(asked, [MAX_WINDOW]);
    }

    #[test]
    fn a_limit_of_zero_keeps_nothing() {
        let kept = widen(0, MAX_WINDOW, |w| Ok(Pass::full(vec![1; w], w))).unwrap();
        assert!(kept.is_empty());
    }
}
