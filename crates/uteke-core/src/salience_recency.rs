//! Salience + recency dual-axis recall ranking (#352, #721).
//!
//! Two orthogonal boost functions applied by default to every recall query.
//! Both are computed from existing memory fields — **zero LLM**.
//!
//! ## Salience (mattering)
//!
//! Combines `access_count`, `importance`, and `pinned` into a 0..=1 score.
//! Well-accessed, important, pinned memories drift upward; cold, low-signal
//! memories drift downward.
//!
//! ## Recency (freshness)
//!
//! Per-type exponential decay. Different memory types age at different rates
//! (Decisions and Preferences are evergreen, Events decay fast).
//!
//! Both axes raise a score by a **share of itself**: with weight 0.1 an axis
//! adds at most 10%. The strategies score on very different scales (fusion
//! tops out near 0.044, hybrid at 1.0), so a fixed amount that is a tie-breaker
//! on one drowns the ranking on the other (#1878).
//!
//! The boost still moves results whose scores are close. Neighbouring ranks of
//! a fused score differ by about 1.6%, so an old memory can drop a few places.
//!
//! ## Default behavior (#721)
//!
//! Both weights default to `0.1` (enabled by default). Use `--salience false`
//! / `--recency false` on the CLI or pass weight 0.0 via API to opt out.

use crate::memory::types::Memory;

/// Per-query salience/recency boost weights (#352, #721).
///
/// Both weights default to `0.1` (enabled by default). Set to `0.0` to
/// disable. Each weight is the largest share of its own score an axis can add
/// to a result (0.1 = up to 10%).
#[derive(Debug, Clone, Copy)]
pub struct SalienceRecencyConfig {
    /// Weight for the salience boost (0.0 = off, 0.1 = default).
    pub salience_weight: f32,
    /// Weight for the recency boost (0.0 = off, 0.1 = default).
    pub recency_weight: f32,
}

impl Default for SalienceRecencyConfig {
    fn default() -> Self {
        Self {
            salience_weight: 0.1,
            recency_weight: 0.1,
        }
    }
}

impl SalienceRecencyConfig {
    /// Clamp weights to a sane [0.0, 1.0] range so misconfigured stores can't
    /// amplify the boost beyond the embedding-similarity signal.
    pub fn sanitized(self) -> Self {
        Self {
            salience_weight: self.salience_weight.clamp(0.0, 1.0),
            recency_weight: self.recency_weight.clamp(0.0, 1.0),
        }
    }

    /// True when neither axis is active — recall scoring is unchanged.
    pub fn is_noop(self) -> bool {
        self.salience_weight == 0.0 && self.recency_weight == 0.0
    }
}

thread_local! {
    /// The boost weights of the recall running on this thread, when it asked
    /// for its own (see [`BoostScope`]).
    static REQUEST_BOOST: std::cell::Cell<Option<SalienceRecencyConfig>> =
        const { std::cell::Cell::new(None) };
}

/// Scopes one request's boost weights to the recall running on this thread.
///
/// The weights used to be set on the engine (`set_salience_recency_config`)
/// and had to be reset on every exit, or they leaked into the next query
/// (CodeCora #387). Here they live exactly as long as the guard: dropping it
/// restores what was there before, on every exit including an error or a
/// panic, and nothing is written to the shared engine, so two requests on one
/// engine never see each other's weights. Boosts are applied on the thread
/// that runs the recall, never on a worker it spawns.
pub(crate) struct BoostScope {
    previous: Option<SalienceRecencyConfig>,
}

impl BoostScope {
    /// Use `config` for recalls on this thread until the guard is dropped.
    /// `None` leaves the engine's own weights in force.
    pub(crate) fn enter(config: Option<SalienceRecencyConfig>) -> Self {
        let previous =
            REQUEST_BOOST.with(|c| c.replace(config.map(SalienceRecencyConfig::sanitized)));
        Self { previous }
    }

    /// The weights scoped to this thread, if a request set some.
    pub(crate) fn current() -> Option<SalienceRecencyConfig> {
        REQUEST_BOOST.with(std::cell::Cell::get)
    }
}

impl Drop for BoostScope {
    fn drop(&mut self) {
        REQUEST_BOOST.with(|c| c.set(self.previous));
    }
}

/// Compute the salience score for a memory (0.0..=1.0).
///
/// Salience is "how much this memory matters": well-accessed, important,
/// pinned memories score higher. Composed from three signals:
///
/// - `access_freq` — log-normalized access count (0 at 0 accesses, ~1 at 1000).
/// - `importance` — the memory's stored importance score (0.0..=1.0).
/// - `pinned_bonus` — flat +0.2 for pinned memories (they never decay).
///
/// The three are weighted and clamped to 1.0.
pub fn salience_score(memory: &Memory) -> f32 {
    // log10(0) is -inf, so guard with max(1.0). The signal combines explicit
    // gets with the lighter-weighted recall hits (#1337).
    let access_freq = (memory.access_signal().max(1.0).log10() / 3.0).clamp(0.0, 1.0);
    let importance = memory.importance as f32;
    let pinned_bonus = if memory.pinned { 0.2 } else { 0.0 };

    // Weighted blend. Importance is the dominant signal (it's user-tuned);
    // access frequency is secondary; pinned is a flat lift.
    let blended = importance * 0.5 + access_freq * 0.3 + pinned_bonus;
    blended.clamp(0.0, 1.0)
}

/// Per-memory-type time constant (τ) in days for exponential decay (#352).
///
/// Evergreen types (Decision, Preference) decay slowly; time-bound types
/// (Event) decay fast. This is the exponential time constant τ at which
/// recency drops to 1/e (~0.37) of full freshness. (For a true half-life
/// — the age at which recency is exactly 0.5 — multiply by ln(2) ≈ 0.693.)
pub fn type_half_life_days(memory_type: &str) -> f32 {
    match memory_type {
        "decision" | "preference" => 365.0,
        "fact" | "reference" => 180.0,
        "event" => 30.0,
        "insight" => 240.0,
        // Default for note, procedure, context, and anything unknown.
        _ => 90.0,
    }
}

/// Compute the recency score for a memory (0.0..=1.0).
///
/// Exponential decay: `exp(-age_days / tau)` where tau is the per-type
/// time constant. A memory created today scores ~1.0; at one time
/// constant old it scores ~0.37 (1/e).
pub fn recency_score(memory: &Memory, now: chrono::DateTime<chrono::Utc>) -> f32 {
    let age_secs = (now - memory.created_at).num_seconds().max(0) as f32;
    let age_days = age_secs / 86_400.0;
    let half_life = type_half_life_days(&memory.memory_type);
    (-age_days / half_life).exp()
}

/// What each axis adds to `base_score`: `(salience, recency)`, both in score
/// units and proportional to the base (#1878). `apply_boosts` and the recall
/// explanation share it, so the explained parts always sum to the score.
pub(crate) fn boost_deltas(
    base_score: f32,
    memory: &Memory,
    now: chrono::DateTime<chrono::Utc>,
    config: SalienceRecencyConfig,
) -> (f32, f32) {
    // A negative similarity has nothing to boost.
    let base = base_score.max(0.0);
    (
        base * salience_score(memory) * config.salience_weight,
        base * recency_score(memory, now) * config.recency_weight,
    )
}

/// Apply salience + recency boosts to a base score (#352).
///
/// Used by recall_hybrid to fuse the dual-axis signals into the final
/// score: `base * (1 + salience * weight + recency * weight)`. Returns the
/// new score, clamped to [0.0, ∞) — callers may let boosted scores exceed
/// 1.0 (ranking is relative).
pub fn apply_boosts(
    base_score: f32,
    memory: &Memory,
    now: chrono::DateTime<chrono::Utc>,
    config: SalienceRecencyConfig,
) -> f32 {
    if config.is_noop() {
        return base_score;
    }
    let (salience, recency) = boost_deltas(base_score, memory, now, config);
    (base_score + salience + recency).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem(access: u32, importance: f64, pinned: bool, age_days: i64, type_: &str) -> Memory {
        Memory {
            id: "test".to_string(),
            content: "test".to_string(),
            embedding: vec![],
            tags: vec![],
            metadata: serde_json::Value::Null,
            created_at: chrono::Utc::now() - chrono::Duration::days(age_days),
            updated_at: chrono::Utc::now(),
            namespace: "default".to_string(),
            access_count: access,
            recall_count: 0,
            last_accessed: None,
            deprecated: false,
            deprecated_at: None,
            valid_from: None,
            valid_until: None,
            memory_type: type_.to_string(),
            importance,
            pinned,
            content_type: "text".to_string(),
            slug: None,
            source: None,
            source_type: "user".to_string(),
            author_type: "agent".to_string(),
            author: None,
        }
    }

    #[test]
    fn a_boost_scope_restores_what_was_in_force_when_it_ends() {
        assert!(BoostScope::current().is_none());
        {
            let _outer = BoostScope::enter(Some(SalienceRecencyConfig {
                salience_weight: 0.3,
                recency_weight: 4.0,
            }));
            // Sanitised like the engine's own config.
            assert_eq!(BoostScope::current().unwrap().recency_weight, 1.0);
            {
                let _inner = BoostScope::enter(None);
                assert!(BoostScope::current().is_none(), "None keeps the engine's");
            }
            assert_eq!(BoostScope::current().unwrap().salience_weight, 0.3);
        }
        assert!(BoostScope::current().is_none());
    }

    #[test]
    fn salience_zero_access_low_importance() {
        let m = mem(0, 0.0, false, 0, "fact");
        let s = salience_score(&m);
        assert!(s < 0.01, "low salience expected, got {s}");
    }

    #[test]
    fn salience_pinned_gets_bonus() {
        let m_unpinned = mem(0, 0.5, false, 0, "fact");
        let m_pinned = mem(0, 0.5, true, 0, "fact");
        assert!(salience_score(&m_pinned) > salience_score(&m_unpinned));
    }

    #[test]
    fn salience_high_access_climbs() {
        let cold = mem(0, 0.5, false, 0, "fact");
        let hot = mem(1000, 0.5, false, 0, "fact");
        assert!(salience_score(&hot) > salience_score(&cold));
    }

    #[test]
    fn salience_clamped_to_one() {
        let m = mem(u32::MAX, 1.0, true, 0, "fact");
        let s = salience_score(&m);
        assert!((0.0..=1.0).contains(&s), "salience out of range: {s}");
    }

    #[test]
    fn recency_brand_new_is_near_one() {
        let m = mem(0, 0.5, false, 0, "fact");
        let r = recency_score(&m, chrono::Utc::now());
        assert!(r > 0.99, "fresh memory recency should be ~1, got {r}");
    }

    #[test]
    fn recency_decays_with_age() {
        let fresh = mem(0, 0.5, false, 0, "fact");
        let old = mem(0, 0.5, false, 365, "fact");
        assert!(
            recency_score(&fresh, chrono::Utc::now()) > recency_score(&old, chrono::Utc::now())
        );
    }

    #[test]
    fn recency_per_type_half_life() {
        let now = chrono::Utc::now();
        // At 30 days old:
        let event_30d = mem(0, 0.5, false, 30, "event");
        let decision_30d = mem(0, 0.5, false, 30, "decision");
        let event_r = recency_score(&event_30d, now);
        let decision_r = recency_score(&decision_30d, now);
        // Event (half-life 30d) should be decayed more than Decision (half-life 365d).
        assert!(
            event_r < decision_r,
            "event should decay faster (event={event_r}, decision={decision_r})"
        );
    }

    #[test]
    fn type_half_life_known_types() {
        assert_eq!(type_half_life_days("decision"), 365.0);
        assert_eq!(type_half_life_days("preference"), 365.0);
        assert_eq!(type_half_life_days("fact"), 180.0);
        assert_eq!(type_half_life_days("reference"), 180.0);
        assert_eq!(type_half_life_days("event"), 30.0);
        assert_eq!(type_half_life_days("insight"), 240.0);
        // Unknown types fall back to the default.
        assert_eq!(type_half_life_days("note"), 90.0);
        assert_eq!(type_half_life_days("procedure"), 90.0);
        assert_eq!(type_half_life_days("unknown"), 90.0);
    }

    #[test]
    fn apply_boosts_noop_when_weights_zero() {
        let m = mem(0, 0.5, false, 0, "fact");
        // Explicit zero weights → no-op regardless of default.
        let cfg = SalienceRecencyConfig {
            salience_weight: 0.0,
            recency_weight: 0.0,
        };
        assert!(cfg.is_noop());
        assert_eq!(apply_boosts(0.7, &m, chrono::Utc::now(), cfg), 0.7);
    }

    #[test]
    fn apply_boosts_default_nonzero() {
        let m = mem(100, 0.9, true, 0, "decision");
        let cfg = SalienceRecencyConfig::default();
        assert!(!cfg.is_noop(), "default should be non-zero (#721)");
        let boosted = apply_boosts(0.5, &m, chrono::Utc::now(), cfg);
        assert!(
            boosted > 0.5,
            "default boost should raise score, got {boosted}"
        );
    }

    #[test]
    fn apply_boosts_raises_score() {
        let m = mem(100, 0.9, true, 0, "decision");
        let cfg = SalienceRecencyConfig {
            salience_weight: 0.15,
            recency_weight: 0.15,
        };
        let boosted = apply_boosts(0.5, &m, chrono::Utc::now(), cfg);
        assert!(boosted > 0.5, "boost should raise score, got {boosted}");
    }

    #[test]
    fn config_sanitized_clamps() {
        let bad = SalienceRecencyConfig {
            salience_weight: 5.0,
            recency_weight: -1.0,
        };
        let s = bad.sanitized();
        assert_eq!(s.salience_weight, 1.0);
        assert_eq!(s.recency_weight, 0.0);
    }

    // ── Mutation-killing tests (#mutation-testing) ──────────────────────
    //
    // These tests use exact numeric assertions (not just > / < comparisons)
    // to kill mutants that change operators but stay within the same
    // relational direction. Pattern adapted from nginjen's mutation testing.

    #[test]
    fn salience_access_freq_division_not_multiply() {
        // Kill mutant: replace / with * in salience_score (line 77:68).
        // access_freq = log10(access_count) / 3.0
        // With access_count=10: log10(10)=1, so access_freq = 1/3 = 0.333
        //   original: importance*0.5 + 0.333*0.3 + 0 = 0.5*0.5 + 0.1 = 0.35
        //   mutant:   log10(10) * 3.0 = 3.0, clamped to 1.0
        //             0.5*0.5 + 1.0*0.3 + 0 = 0.55
        // Exact assertion distinguishes 0.35 vs 0.55.
        let m = mem(10, 0.5, false, 0, "fact");
        let s = salience_score(&m);
        assert!((s - 0.35).abs() < 0.02, "expected ~0.35, got {s}");
    }

    #[test]
    fn salience_blend_exact_value_zero_access() {
        // Kill mutant: replace + with * in salience_score (line 83:36).
        // With importance=0.4, access=0 (access_freq=0), pinned=false:
        //   original: 0.4*0.5 + 0*0.3 + 0 = 0.2
        //   mutant:   0.4*0.5 * 0*0.3 + 0 = 0.0
        // Exact assertion distinguishes them.
        let m = mem(0, 0.4, false, 0, "fact");
        let s = salience_score(&m);
        assert!((s - 0.2).abs() < 0.01, "expected ~0.2, got {s}");
    }

    #[test]
    fn salience_blend_exact_value_with_access() {
        // Kill mutant: replace * with / in salience_score (line 83:50).
        // With importance=0.0, access=1000 (access_freq=1.0), pinned=false:
        //   original: 0*0.5 + 1.0*0.3 + 0 = 0.3
        //   mutant:   0*0.5 + 1.0/0.3 + 0 = 3.33 → clamped to 1.0
        // Exact assertion catches the difference.
        let m = mem(1000, 0.0, false, 0, "fact");
        let s = salience_score(&m);
        assert!((s - 0.3).abs() < 0.01, "expected ~0.3, got {s}");
    }

    #[test]
    fn salience_blend_exact_value_high_access() {
        // Additional: verify blend formula with all three components nonzero.
        // importance=0.6, access=1000 (access_freq=1.0), pinned=true:
        //   0.6*0.5 + 1.0*0.3 + 0.2 = 0.8
        let m = mem(1000, 0.6, true, 0, "fact");
        let s = salience_score(&m);
        assert!((s - 0.8).abs() < 0.01, "expected ~0.8, got {s}");
    }

    // Exact values on base 0.5: `*` turned into `+` or `/`, a dropped base or
    // a flipped sign each lands elsewhere.

    /// Assert the boosted score of base 0.5 to four decimals.
    fn assert_boosted(m: &Memory, salience_weight: f32, recency_weight: f32, expected: f32) {
        let cfg = SalienceRecencyConfig {
            salience_weight,
            recency_weight,
        };
        let boosted = apply_boosts(0.5, m, chrono::Utc::now(), cfg);
        assert!(
            (boosted - expected).abs() < 1e-4,
            "expected {expected}, got {boosted}"
        );
    }

    #[test]
    fn apply_boosts_salience_only_exact() {
        // salience = 0.6*0.5 = 0.3, so 0.5 * (1 + 0.3*0.1)
        assert_boosted(&mem(0, 0.6, false, 0, "fact"), 0.1, 0.0, 0.515);
        // salience = 0.8*0.5 + (log10(100)/3)*0.3 = 0.6
        assert_boosted(&mem(100, 0.8, false, 0, "fact"), 0.1, 0.0, 0.53);
    }

    #[test]
    fn apply_boosts_recency_only_exact() {
        // recency = 1.0 when fresh, so 0.5 * (1 + 0.1); salience is ignored.
        assert_boosted(&mem(0, 0.0, false, 0, "fact"), 0.0, 0.1, 0.55);
        assert_boosted(&mem(100, 0.8, false, 0, "fact"), 0.0, 0.1, 0.55);
    }

    #[test]
    fn apply_boosts_both_axes_exact() {
        // salience = 0.5*0.5 + 1.0*0.3 = 0.55, recency = 1.0
        assert_boosted(&mem(1000, 0.5, false, 0, "fact"), 0.1, 0.1, 0.5775);
    }

    #[test]
    fn a_boost_is_the_same_share_of_every_score() {
        // #1878: a fixed amount was a nudge on a hybrid score and several
        // times the whole score on a fusion one.
        let m = mem(1000, 1.0, true, 0, "fact");
        let cfg = SalienceRecencyConfig::default();
        let now = chrono::Utc::now();
        for base in [2.7 / 61.0, 0.5, 1.0] {
            let gain = apply_boosts(base, &m, now, cfg) / base;
            assert!((gain - 1.2).abs() < 1e-4, "base {base} gained x{gain}");
        }
    }

    #[test]
    fn a_boost_never_lifts_a_score_of_zero_or_less() {
        let m = mem(1000, 1.0, true, 0, "fact");
        let cfg = SalienceRecencyConfig::default();
        for base in [0.0, -0.2] {
            assert_eq!(apply_boosts(base, &m, chrono::Utc::now(), cfg), 0.0);
            assert_eq!(boost_deltas(base, &m, chrono::Utc::now(), cfg), (0.0, 0.0));
        }
    }
}
