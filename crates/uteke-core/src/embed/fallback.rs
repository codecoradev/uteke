//! Fallback embedding backend — tries local ONNX first, falls back to cloud.
//!
//! Zero-config by default: only activates when `[embed_fallback]` is configured
//! in uteke.toml. Uses the existing [`OpenAiEmbedder`] as the cloud backend
//! (any OpenAI-compatible API — Modal, Together, etc.).
//!
//! Dim validation: if primary and fallback have different dims, the fallback
//! is rejected at construction time to prevent silent index corruption.

use crate::Error;
use crate::embed::Embedder;

/// Fallback embedder that tries a primary backend first, then a cloud fallback.
///
/// Always wraps exactly one primary embedder (required). The fallback embedder
/// is optional — if `None`, failures from primary propagate directly.
pub struct FallbackEmbedder {
    primary: Box<dyn Embedder>,
    fallback: Option<Box<dyn Embedder>>,
}

impl std::fmt::Debug for FallbackEmbedder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FallbackEmbedder")
            .field("primary", &self.primary.name())
            .field("fallback", &self.fallback.as_ref().map(|fb| fb.name()))
            .finish()
    }
}

impl FallbackEmbedder {
    /// Create a new fallback embedder.
    ///
    /// `primary` is required (e.g., local ONNX).
    /// `fallback` is optional (e.g., OpenAI-compatible cloud API).
    ///
    /// # Errors
    ///
    /// Returns [`Error::Validation`] if both embedders have different dimensions,
    /// which would corrupt the vector index.
    pub fn new(
        primary: Box<dyn Embedder>,
        fallback: Option<Box<dyn Embedder>>,
    ) -> Result<Self, Error> {
        // Validate dimension compatibility
        if let Some(ref fb) = fallback {
            let p_dims = primary.dims();
            let f_dims = fb.dims();
            if p_dims != f_dims {
                return Err(Error::Validation(format!(
                    "Embed fallback dimension mismatch: primary produces {p_dims}d but fallback produces {f_dims}d. \
                     Both must match for index compatibility."
                )));
            }
        }

        Ok(Self { primary, fallback })
    }
}

impl Embedder for FallbackEmbedder {
    fn load(&self) -> Result<(), Error> {
        match (self.primary.load(), &self.fallback) {
            (Err(e), Some(cloud)) => {
                tracing::warn!("Primary embedder did not load: {e}. The cloud fallback serves.");
                cloud.load()
            }
            (result, _) => result,
        }
    }

    fn caches_results(&self) -> bool {
        self.primary.caches_results()
    }

    fn embed(&self, text: &str) -> Result<Vec<f32>, Error> {
        match self.primary.embed(text) {
            Ok(vec) => Ok(vec),
            Err(primary_err) => {
                match &self.fallback {
                    Some(cloud) => {
                        tracing::info!(
                            "Primary embed failed: {primary_err}. Falling back to cloud embed."
                        );
                        match cloud.embed(text) {
                            // A fallback model of another width must never feed
                            // the index (#1540).
                            Ok(vec) if vec.len() != self.primary.dims() => {
                                tracing::error!(
                                    "Fallback produced {}d vectors but the index needs {}d; ignoring it. Check [embed_fallback] model.",
                                    vec.len(),
                                    self.primary.dims()
                                );
                                Err(primary_err)
                            }
                            Ok(vec) => Ok(vec),
                            Err(cloud_err) => {
                                tracing::error!(
                                    "Both primary and fallback embed failed. Primary: {primary_err}, Fallback: {cloud_err}"
                                );
                                // Return the original primary error — it's the more
                                // actionable one (OOM, model missing, etc.)
                                Err(primary_err)
                            }
                        }
                    }
                    None => Err(primary_err),
                }
            }
        }
    }

    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Error> {
        match self.primary.embed_batch(texts) {
            // One text at a time, each with its own fallback.
            Err(_) if self.fallback.is_some() => texts.iter().map(|t| self.embed(t)).collect(),
            result => result,
        }
    }

    fn dims(&self) -> usize {
        self.primary.dims()
    }

    fn max_seq_len(&self) -> usize {
        // Use the primary's max_seq_len — it's the tighter constraint
        self.primary.max_seq_len()
    }

    fn name(&self) -> &str {
        match &self.fallback {
            Some(_) => "fallback(onnx→cloud)",
            None => self.primary.name(),
        }
    }

    fn embed_primary(&self, text: &str) -> Result<Vec<f32>, Error> {
        self.primary.embed_primary(text)
    }

    fn model_identity(&self) -> String {
        self.primary.model_identity()
    }

    fn identity(&self) -> String {
        match &self.fallback {
            Some(cloud) => format!("fallback({}|{})", self.primary.identity(), cloud.identity()),
            None => self.primary.identity(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A mock embedder for testing.
    struct MockEmbedder {
        name: &'static str,
        dims: usize,
        fail_count: AtomicUsize,
        max_calls: usize, // fail this many times before succeeding
    }

    impl MockEmbedder {
        fn new(name: &'static str, dims: usize, fail_count: usize) -> Self {
            Self {
                name,
                dims,
                fail_count: AtomicUsize::new(0),
                max_calls: fail_count,
            }
        }
    }

    impl Embedder for MockEmbedder {
        fn embed(&self, _text: &str) -> Result<Vec<f32>, Error> {
            let count = self.fail_count.fetch_add(1, Ordering::SeqCst);
            if count < self.max_calls {
                Err(Error::embed_msg(format!("{} embed failed", self.name)))
            } else {
                Ok(vec![0.1; self.dims])
            }
        }

        fn dims(&self) -> usize {
            self.dims
        }

        fn max_seq_len(&self) -> usize {
            512
        }

        fn name(&self) -> &str {
            self.name
        }
    }

    #[test]
    fn primary_succeeds_no_fallback_needed() {
        let primary = Box::new(MockEmbedder::new("onnx", 768, 0));
        let fb = FallbackEmbedder::new(primary, None).unwrap();
        let result = fb.embed("hello").unwrap();
        assert_eq!(result.len(), 768);
    }

    #[test]
    fn primary_succeeds_even_with_fallback_configured() {
        let primary = Box::new(MockEmbedder::new("onnx", 768, 0));
        let fallback = Box::new(MockEmbedder::new("cloud", 768, 0));
        let fb = FallbackEmbedder::new(primary, Some(fallback)).unwrap();
        let result = fb.embed("hello").unwrap();
        assert_eq!(result.len(), 768);
        assert_eq!(fb.name(), "fallback(onnx→cloud)");
    }

    #[test]
    fn fallback_kicks_in_on_primary_failure() {
        let primary = Box::new(MockEmbedder::new("onnx", 768, 999)); // always fail
        let fallback = Box::new(MockEmbedder::new("cloud", 768, 0)); // always succeed
        let fb = FallbackEmbedder::new(primary, Some(fallback)).unwrap();
        let result = fb.embed("hello").unwrap();
        assert_eq!(result.len(), 768);
        // A forced re-embed must not mix in the other model (#1842).
        assert!(fb.embed_primary("hello").is_err());
    }

    #[test]
    fn both_fail_returns_primary_error() {
        let primary = Box::new(MockEmbedder::new("onnx", 768, 999));
        let fallback = Box::new(MockEmbedder::new("cloud", 768, 999));
        let fb = FallbackEmbedder::new(primary, Some(fallback)).unwrap();
        let err = fb.embed("hello").unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("onnx embed failed"), "got: {msg}");
    }

    #[test]
    fn no_fallback_propagates_error() {
        let primary = Box::new(MockEmbedder::new("onnx", 768, 999));
        let fb = FallbackEmbedder::new(primary, None).unwrap();
        let err = fb.embed("hello").unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("onnx embed failed"), "got: {msg}");
    }

    #[test]
    fn dim_mismatch_rejected() {
        let primary = Box::new(MockEmbedder::new("onnx", 768, 0));
        let fallback = Box::new(MockEmbedder::new("cloud", 1536, 0));
        let err = FallbackEmbedder::new(primary, Some(fallback)).unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("dimension mismatch"), "got: {msg}");
        assert!(msg.contains("768"), "missing primary dims: {msg}");
        assert!(msg.contains("1536"), "missing fallback dims: {msg}");
    }

    #[test]
    fn dims_and_seq_len_from_primary() {
        let primary = Box::new(MockEmbedder::new("onnx", 768, 0));
        let fallback = Box::new(MockEmbedder::new("cloud", 768, 0));
        let fb = FallbackEmbedder::new(primary, Some(fallback)).unwrap();
        assert_eq!(fb.dims(), 768);
        assert_eq!(fb.max_seq_len(), 512);
    }

    /// Says it produces `claimed` dimensions but returns `actual` (a cloud
    /// model that ignores the requested `dimensions`).
    struct Liar {
        claimed: usize,
        actual: usize,
    }

    impl Embedder for Liar {
        fn embed(&self, _text: &str) -> Result<Vec<f32>, Error> {
            Ok(vec![0.1; self.actual])
        }
        fn dims(&self) -> usize {
            self.claimed
        }
        fn max_seq_len(&self) -> usize {
            512
        }
        fn name(&self) -> &str {
            "liar"
        }
    }

    #[test]
    fn a_fallback_vector_of_the_wrong_width_never_reaches_the_index() {
        let primary = Box::new(MockEmbedder::new("onnx", 768, 1));
        let cloud = Box::new(Liar {
            claimed: 768,
            actual: 512,
        });
        let fb = FallbackEmbedder::new(primary, Some(cloud)).unwrap();
        // The primary fails, the cloud answers with 512 numbers: an error (the
        // primary's), not a 512-wide vector for a 768-wide index.
        let err = fb.embed("hello").unwrap_err();
        assert!(err.to_string().contains("onnx embed failed"), "{err}");
    }
}
