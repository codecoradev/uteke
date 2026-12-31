//! Adds up what each ranking gives an id, for reciprocal rank fusion.

use std::collections::HashMap;

/// Scores per id. Equal scores keep the order in which the ids were first
/// added: two rankings tie often (first in one and first in the other), and
/// the order of a plain hash map would answer the same query differently on
/// every call.
#[derive(Default)]
pub(crate) struct RankSum {
    at: HashMap<String, usize>,
    scores: Vec<(String, f64)>,
}

impl RankSum {
    pub(crate) fn add(&mut self, id: &str, score: f64) {
        match self.at.get(id) {
            Some(&i) => self.scores[i].1 += score,
            None => {
                self.at.insert(id.to_string(), self.scores.len());
                self.scores.push((id.to_string(), score));
            }
        }
    }

    /// Best score first.
    pub(crate) fn into_ranked(mut self) -> Vec<(String, f64)> {
        self.scores.sort_by(|a, b| b.1.total_cmp(&a.1));
        self.scores
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{doc_upsert_in_namespace, open_keyword};
    use crate::{RecallStrategy, SearchType};

    #[test]
    fn scores_add_up_and_ties_keep_the_order_they_came_in() {
        let mut sum = RankSum::default();
        for id in ["d", "b", "a", "c"] {
            sum.add(id, 1.0);
        }
        sum.add("c", 0.5);
        let ranked = sum.into_ranked();
        assert_eq!(ranked[0], ("c".to_string(), 1.5));
        let ids: Vec<_> = ranked.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["c", "d", "b", "a"]);
    }

    /// The same question to the same store gives the same list every time.
    #[test]
    fn the_same_recall_returns_the_same_order() {
        let u = open_keyword();
        for i in 0..12 {
            let text = format!("postgres backup {}", "extra ".repeat(i % 4));
            u.remember(&format!("{text} n{i}"), &[], None, None)
                .unwrap();
        }
        for i in 0..4 {
            let slug = format!("page-{i}");
            doc_upsert_in_namespace(&u, &slug, "postgres backup guide", "default");
        }
        let hybrid = || -> Vec<String> {
            u.compute_recall(
                RecallStrategy::Hybrid,
                "postgres backup",
                8,
                None,
                None,
                0.0,
            )
            .unwrap()
            .into_iter()
            .map(|r| r.memory.id)
            .collect()
        };
        let explained = || -> Vec<String> {
            u.recall_explained(
                "postgres backup",
                8,
                None,
                None,
                RecallStrategy::Hybrid,
                0.0,
            )
            .unwrap()
            .into_iter()
            .map(|r| r.result.memory.id)
            .collect()
        };
        let unified = || -> Vec<bool> {
            u.recall_unified(
                "postgres backup",
                8,
                None,
                None,
                0.0,
                SearchType::All,
                None,
                None,
                false,
                RecallStrategy::Fusion,
            )
            .unwrap()
            .into_iter()
            .map(|r| r.memory_id.is_some())
            .collect()
        };
        let docs = |mode: &str| -> Vec<String> {
            u.doc_search("postgres backup", 10, mode)
                .unwrap()
                .into_iter()
                .map(|d| d.document.slug)
                .collect()
        };
        let (h, e, m) = (hybrid(), explained(), unified());
        assert!(
            m[0],
            "a memory and a document that both rank first: memory first"
        );
        assert!(m.contains(&false), "documents are in the list");
        for _ in 0..10 {
            assert_eq!(hybrid(), h);
            assert_eq!(explained(), e);
            assert_eq!(unified(), m);
            assert_eq!(docs("semantic"), ["page-0", "page-1", "page-2", "page-3"]);
            assert_eq!(docs("hybrid").len(), 4);
            assert_eq!(docs("hybrid"), docs("hybrid"));
        }
    }

    /// Memories linked from one seed all score the same.
    #[test]
    fn related_memories_come_in_the_order_of_the_links() {
        let u = open_keyword();
        let targets: Vec<String> = (0..6)
            .map(|i| {
                u.remember(&format!("other{i} thing{i}"), &[], None, None)
                    .unwrap()
            })
            .collect();
        let links: Vec<_> = targets
            .iter()
            .map(|t| serde_json::json!({"type": "references", "target": t}))
            .collect();
        let meta = serde_json::json!({ "relationships": links });
        u.remember("postgres backup", &["seed"], Some(meta), None)
            .unwrap();
        for _ in 0..5 {
            let got: Vec<String> = u
                .recall_related("postgres backup", 7, Some(&["seed"]), None, 0.0, 1)
                .unwrap()
                .into_iter()
                .skip(1)
                .map(|r| r.memory.id)
                .collect();
            assert_eq!(got, targets);
        }
    }

    /// `--explain` shows the ranking of the recall it explains, also with a tag
    /// filter and when a boost lifts a memory from below the limit.
    #[test]
    fn explain_lists_what_recall_lists() {
        let u = open_keyword();
        for i in 0..40 {
            let text = format!("postgres backup {} n{i}", "extra ".repeat(i % 7));
            let tag = if i % 3 == 0 { "ops" } else { "dev" };
            let id = u.remember(&text, &[tag], None, None).unwrap();
            u.store
                .conn
                .execute(
                    "UPDATE memories SET importance = ?1 WHERE id = ?2",
                    rusqlite::params![(i * 37 % 100) as f64 / 100.0, id],
                )
                .unwrap();
        }
        for strategy in [
            RecallStrategy::Vector,
            RecallStrategy::Fts5,
            RecallStrategy::Hybrid,
            RecallStrategy::Graph,
            RecallStrategy::Fusion,
        ] {
            for tags in [None, Some(&["ops"][..])] {
                // Explain first: a recall counts as a use of its results.
                let explained = u
                    .recall_explained("postgres backup", 5, tags, None, strategy, 0.0)
                    .unwrap();
                let plain = u
                    .recall_hybrid("postgres backup", 5, tags, None, strategy, 0.0)
                    .unwrap();
                let a: Vec<_> = explained.iter().map(|r| &r.result.memory.id).collect();
                let b: Vec<_> = plain.iter().map(|r| &r.memory.id).collect();
                assert_eq!(a, b, "{strategy:?} {tags:?}");
            }
        }
    }
}
