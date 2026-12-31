//! What a bulk write costs as the store grows (#1888): the duplicate check,
//! the cosine links and the save of the whole index file.
//!
//! On a database file, with 768-dimension vectors (the size of the real
//! model) that take no time to make, so only the store's own work is timed:
//!
//! ```bash
//! UTEKE_BENCH_OUT=out.json cargo test -p uteke-core --release --lib bulk_write_bench -- --ignored
//! ```

use std::time::Instant;

use serde_json::json;

const DIMS: usize = 768;
const ROWS: usize = 10_000;
const CLUSTERS: u64 = 500;

/// A vector per text: `c<cluster> ...` texts of one cluster are about 0.85
/// alike, so some rows get `similar_to` links as related notes do.
struct ClusterEmbedder;

fn noise(seed: u64) -> impl Iterator<Item = f32> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    std::iter::repeat_with(move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    })
    .skip(4)
}

fn vector(text: &str) -> Vec<f32> {
    let number = |c: char| -> u64 {
        text.split(' ')
            .find_map(|w| w.strip_prefix(c)?.parse().ok())
            .unwrap_or(0)
    };
    let own = noise(number('n') + 1_000_000);
    let v: Vec<f32> = noise(number('c') + 1)
        .zip(own)
        .take(DIMS)
        .map(|(center, own)| center + 0.42 * own)
        .collect();
    let len = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.into_iter().map(|x| x / len).collect()
}

impl crate::embed::Embedder for ClusterEmbedder {
    fn embed(&self, text: &str) -> Result<Vec<f32>, crate::Error> {
        Ok(vector(text))
    }
    fn dims(&self) -> usize {
        DIMS
    }
    fn max_seq_len(&self) -> usize {
        2048
    }
    fn name(&self) -> &str {
        "cluster-bench-embedder"
    }
}

fn text(i: usize) -> String {
    let cluster = (i as u64).wrapping_mul(7919) % CLUSTERS;
    format!("c{cluster} n{i} a note about the build of module{}", i % 97)
}

/// Median milliseconds of `runs` calls.
fn median_ms(runs: usize, mut f: impl FnMut(usize)) -> f64 {
    let mut ms: Vec<f64> = (0..runs)
        .map(|i| {
            let t = Instant::now();
            f(i);
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    ms.sort_by(f64::total_cmp);
    (ms[runs / 2] * 1000.0).round() / 1000.0
}

#[test]
#[ignore = "benchmark; run by hand (see the module docs)"]
fn bulk_write_costs() {
    let dir = tempfile::tempdir().unwrap();
    let u = crate::test_support::open_with_embedder_at(
        dir.path().join("uteke.db"),
        Box::new(ClusterEmbedder),
    );
    let mut steps = Vec::new();
    let (mut stored, mut total, mut saves) = (0, 0.0, 0);
    for target in [1_000, 2_500, 5_000, ROWS] {
        let t = Instant::now();
        let from = stored;
        while stored < target {
            u.remember(&text(stored), &[], None, None).unwrap();
            stored += 1;
        }
        let spent = t.elapsed().as_secs_f64();
        total += spent;
        let count = u.index.read().unwrap().save_count();
        let new_saves = count - saves;
        saves = count;

        let probe = |i: usize| vector(&text(1_000_000 + i));
        let id = u.list(None, 1, 0, None).unwrap()[0].id.clone();
        let duplicate = median_ms(200, |i| {
            u.check_duplicate(&probe(i), None).unwrap();
        });
        let link = median_ms(200, |i| u.auto_link_cosine(&id, &probe(i), None));
        let vectors = median_ms(200, |i| {
            std::hint::black_box(probe(i));
        });
        let index = |i: usize| u.index.read().unwrap().search(&probe(i), 5, 50);
        let search = median_ms(200, |i| {
            std::hint::black_box(index(i));
        });
        let ids: Vec<String> = index(0).into_iter().map(|(id, _)| id).collect();
        let live = median_ms(200, |_| {
            u.store.live_ids_in_namespace(&ids, None).unwrap();
        });
        let save = median_ms(5, |_| u.index.write().unwrap().save().unwrap());
        let net = |ms: f64| ((ms - vectors) * 1000.0).round() / 1000.0;
        steps.push(json!({
            "memories": target,
            "remember_ms_mean_since_last_step": (spent * 1e6 / (target - from) as f64).round() / 1e3,
            "saves_since_last_step": new_saves,
            "duplicate_check_ms": net(duplicate),
            "of_which_index_search_ms": net(search),
            "of_which_live_id_query_ms": live,
            "cosine_links_ms": net(link),
            "whole_index_save_ms": save,
        }));
    }
    let edges: i64 = u
        .store
        .conn
        .query_row("SELECT COUNT(*) FROM memory_edges", [], |r| r.get(0))
        .unwrap();
    let report = json!({
        "config": { "rows": ROWS, "dims": DIMS, "clusters": CLUSTERS, "backend": "usearch" },
        "total_seconds": (total * 10.0).round() / 10.0,
        "edges": edges,
        "steps": steps,
    });
    let text = serde_json::to_string_pretty(&report).unwrap();
    match std::env::var("UTEKE_BENCH_OUT") {
        Ok(path) => std::fs::write(path, text + "\n").unwrap(),
        Err(_) => println!("{text}"),
    }
}
