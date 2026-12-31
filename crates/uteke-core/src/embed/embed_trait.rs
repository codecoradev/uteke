//! Embedder trait — abstraction over embedding backends.
//!
//! Implementations:
//! - [`OnnxEmbedder`](crate::embed::OnnxEmbedder) — local ONNX EmbeddingGemma (default) *(requires `onnx` feature)*
//! - [`OllamaEmbedder`](crate::embed::OllamaEmbedder) — Ollama API
//! - [`OpenAiEmbedder`](crate::embed::OpenAiEmbedder) — OpenAI API
//! - [`FallbackEmbedder`](crate::embed::FallbackEmbedder) — passthrough (no-op, zero vectors)
//!
//! Future backends (OpenAI, Ollama, etc.) implement this trait without
//! touching recall/remember code.

use crate::Error;

/// Trait for embedding backends.
///
/// All embedding operations in uteke go through this trait, enabling different
/// backends (ONNX local, OpenAI API, Ollama, etc.) to be plugged in without
/// modifying recall/remember logic.
///
/// Implementations must be `Send + Sync` to work with `Mutex<Box<dyn Embedder>>`.
pub trait Embedder: Send + Sync {
    /// Embed a text string, returning an f32 vector.
    fn embed(&self, text: &str) -> Result<Vec<f32>, Error>;

    /// Embed several texts: N in, N out, order preserved. The default calls
    /// [`Embedder::embed`] for each text; a backend that can run them
    /// together (the ONNX engine pads them into batched runs, #1853)
    /// overrides it.
    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Error> {
        texts.iter().map(|t| self.embed(t)).collect()
    }

    /// Embedding dimensions (e.g., 768 for EmbeddingGemma).
    fn dims(&self) -> usize;

    /// Maximum sequence length in tokens.
    fn max_seq_len(&self) -> usize;

    /// Human-readable name for this backend.
    fn name(&self) -> &str;

    /// What produced the vectors: the backend, the model, the dimensions and
    /// (for a remote backend) a fingerprint of the endpoint. Two embedders
    /// with the same identity return interchangeable vectors; the embedding
    /// cache is keyed by it, so a changed model, size or endpoint never serves
    /// the vector of the old one. The default (`name:dims`) suits a backend
    /// with one fixed model.
    fn identity(&self) -> String {
        format!("{}:{}", self.name(), self.dims())
    }

    /// Load what the first `embed` would load (the ONNX session and
    /// tokenizer), so that call is fast. Nothing to do for a backend without a
    /// local model.
    fn load(&self) -> Result<(), Error> {
        Ok(())
    }

    /// The model behind the vectors, for telling whether two sets of vectors
    /// can be compared (#1842). Unlike [`Embedder::identity`] it does not name
    /// the endpoint or a fallback: moving a server does not make vectors stale.
    fn model_identity(&self) -> String {
        format!("{}:{}", self.name(), self.dims())
    }

    /// [`Embedder::embed`] by the model that [`Embedder::model_identity`] names,
    /// never by a fallback or from a cache.
    fn embed_primary(&self, text: &str) -> Result<Vec<f32>, crate::Error> {
        self.embed(text)
    }

    /// Whether `embed` remembers its results, so a second call for the same
    /// text is a cache hit. Only then is embedding ahead of time useful
    /// ([`crate::EmbeddingWarmer`]); otherwise it would just do the work twice.
    fn caches_results(&self) -> bool {
        false
    }
}

/// Where the ONNX backend finds its files. An empty field falls back to the
/// environment (`UTEKE_HOME`, `ORT_LIB_PATH`), then to the default (#1855).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OnnxPaths {
    /// The uteke home; the model lives in `<home>/models`.
    pub home: Option<std::path::PathBuf>,
    /// The ONNX Runtime library file, or its directory. The library is loaded
    /// once per process: the first engine that loads a model decides.
    pub ort_lib: Option<std::path::PathBuf>,
}
