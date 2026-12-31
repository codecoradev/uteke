//! The engine's embedder, usable without the engine (#1853).
//!
//! A host that keeps [`crate::Uteke`] behind a lock (it is not `Sync`) had to
//! hold that lock for the whole of any call that loads or runs the model. An
//! [`EmbedderHandle`] borrows nothing: it loads the model or embeds on any
//! thread while the lock is free, and the engine then finds the embedder ready.
//!
//! The slot and its one-time construction live here, once, for the engine and
//! every handle: a model load never runs twice, whoever asks first.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::embed::{Embedder, OnnxPaths, factory};
use crate::{EmbeddingSettings, Error, FallbackSettings};

/// The embedder of one engine and the state of building it.
pub(crate) struct EmbedderSlot {
    /// Shared so a call can clone the embedder and use it WITHOUT holding the
    /// slot lock: a remote backend then never serialises other requests (#1518).
    pub(crate) current: Mutex<Option<Arc<dyn Embedder>>>,
    /// Cached initialization error (#822). `(message, cached_at, is_permanent)`.
    /// Permanent failures (missing ORT lib, feature disabled) are cached forever.
    /// Transient network failures (OpenAI/Ollama unreachable) use a 60s TTL so
    /// they auto-retry after the outage passes. Stored as String because Error
    /// is not Clone (contains io::Error).
    init_error: Mutex<Option<(String, std::time::Instant, bool)>>,
    /// Serializes building the embedder so a model load never runs twice.
    build: Mutex<()>,
}

impl EmbedderSlot {
    pub(crate) fn new(embedder: Option<Box<dyn Embedder>>) -> Self {
        Self {
            current: Mutex::new(embedder.map(Arc::from)),
            init_error: Mutex::new(None),
            build: Mutex::new(()),
        }
    }

    /// Whether the slot is filled (the lock is held for the look only).
    pub(crate) fn ready(&self) -> Result<bool, Error> {
        Ok(self
            .current
            .lock()
            .map_err(|_| Error::lock("embedder lock"))?
            .is_some())
    }

    /// The embedder, the slot lock already released.
    pub(crate) fn get(&self) -> Result<Arc<dyn Embedder>, Error> {
        self.current
            .lock()
            .map_err(|_| Error::lock("embedder lock"))?
            .clone()
            .ok_or_else(|| Error::embed_msg("No embedder configured"))
    }
}

/// A cloneable, `Send + Sync` handle to the embedder of one engine
/// ([`crate::Uteke::embedder_handle`]).
#[derive(Clone)]
pub struct EmbedderHandle {
    pub(crate) slot: Arc<EmbedderSlot>,
    pub(crate) backend: String,
    pub(crate) settings: EmbeddingSettings,
    pub(crate) fallback: FallbackSettings,
    pub(crate) cache_path: Option<PathBuf>,
    /// Width of the engine's vector index; `None` when it could not be read.
    pub(crate) index_dims: Option<usize>,
    pub(crate) paths: OnnxPaths,
}

impl EmbedderHandle {
    /// Build the embedder and load its model (downloading it on first use), so
    /// the first recall or write does not wait for it. A backend without a
    /// local model only checks its settings.
    ///
    /// # Errors
    ///
    /// The construction or load failure, as the first embedding call would
    /// report it.
    pub fn warmup(&self) -> Result<(), Error> {
        self.ensure()?;
        self.slot.get()?.load()
    }

    /// The vectors of `texts`, in order; the ONNX backend runs them in padded
    /// batches. No retry, and no privacy filter: the text goes to the backend
    /// as given, so mask content first when the backend is remote.
    ///
    /// # Errors
    ///
    /// The first failure; no partial result is returned.
    pub fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Error> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        self.ensure()?;
        self.slot.get()?.embed_batch(texts)
    }

    /// Build the embedder on first use.
    ///
    /// On failure, the error is cached (#822) so subsequent calls return
    /// immediately instead of retrying the expensive ORT/model init on every
    /// request (which causes log spam and CPU waste in Docker environments).
    pub(crate) fn ensure(&self) -> Result<(), Error> {
        if self.slot.ready()? {
            return Ok(());
        }
        // One thread builds, the others wait here: a model load must not run
        // twice. The slot lock itself is only taken to look and to swap.
        let _building = self
            .slot
            .build
            .lock()
            .map_err(|_| Error::lock("embedder build lock"))?;
        if self.slot.ready()? {
            return Ok(());
        }

        // #822: Short-circuit — return the cached init error if we already
        // failed. Permanent failures (ORT lib missing) are cached forever;
        // transient network failures use a 60s TTL.
        if let Ok(mut cached) = self.slot.init_error.lock() {
            if let Some((ref msg, cached_at, is_permanent)) = *cached {
                if is_permanent || cached_at.elapsed() < std::time::Duration::from_secs(60) {
                    return Err(Error::embed_msg(format!(
                        "Embedder initialization previously failed (cached): {msg}"
                    )));
                }
                tracing::info!("Embedder init error cache expired (60s TTL), retrying...");
                *cached = None;
            }
        }

        tracing::debug!(backend = %self.backend, "Lazy-initializing embedding backend");
        let settings = EmbeddingSettings::resolve_with_defaults(&self.settings);
        let plan = factory::Plan {
            backend: &self.backend,
            settings: &settings,
            cache_path: self.cache_path.as_deref(),
            fallback: &self.fallback,
            // Without a readable index there is nothing to disagree with.
            index_dims: self.index_dims.unwrap_or(0),
            allow_dim_mismatch: self.index_dims.is_none()
                || std::env::var("UTEKE_ALLOW_DIM_MISMATCH").as_deref() == Ok("1"),
            paths: &self.paths,
        };
        match factory::build(&plan) {
            Ok(embedder) => {
                *self
                    .slot
                    .current
                    .lock()
                    .map_err(|_| Error::lock("embedder lock during lazy init"))? =
                    Some(Arc::from(embedder));
                Ok(())
            }
            Err(failure) => {
                if let Some(permanent) = failure.cache {
                    let _ = self.slot.init_error.lock().map(|mut g| {
                        *g = Some((
                            failure.error.to_string(),
                            std::time::Instant::now(),
                            permanent,
                        ))
                    });
                }
                Err(failure.error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::EmbedderHandle;
    use crate::memory::vector::VectorBackend;
    use crate::test_support::{RecordingEmbedder, open_with_embedder};
    use crate::{OpenOptions, Uteke};
    use std::sync::Mutex;

    #[test]
    fn a_handle_embeds_while_the_engine_lock_is_held() {
        fn shared<T: Send + Sync + Clone>(_: &T) {}
        let (e, seen) = RecordingEmbedder::failing_first(0);
        let engine = Mutex::new(open_with_embedder(Box::new(e)));
        let handle: EmbedderHandle = engine.lock().unwrap().embedder_handle();
        shared(&handle);

        let held = engine.lock().unwrap();
        let vectors = std::thread::spawn(move || {
            handle.warmup().unwrap();
            assert!(handle.embed(&[]).unwrap().is_empty());
            handle.embed(&["one", "two"]).unwrap()
        })
        .join()
        .unwrap();
        assert_eq!(seen.lock().unwrap().as_slice(), ["one", "two"]);
        // The same embedder as the engine's: same vectors, no second build.
        assert_eq!(vectors[1], held.embed_text("two").unwrap());
        assert_eq!(seen.lock().unwrap().len(), 3);
    }

    /// The handle has no store, so the engine records the model at its first
    /// use, also when a handle built the embedder (#1842).
    #[test]
    fn a_store_records_the_model_a_handle_built() {
        let dir = tempfile::tempdir().unwrap();
        let u = Uteke::open_with_backend(dir.path().join("u.db"), Some("onnx")).unwrap();
        *u.embedder.current.lock().unwrap() =
            Some(std::sync::Arc::new(crate::test_support::KeywordEmbedder));
        assert_eq!(u.store.embedding_identity().unwrap(), None);
        u.embed_text("x").unwrap();
        assert_eq!(
            u.store.embedding_identity().unwrap().as_deref(),
            Some("keyword-test-embedder:64")
        );
    }

    #[test]
    fn a_failed_build_is_shared_with_the_engine() {
        let dir = tempfile::tempdir().unwrap();
        let u = Uteke::open_with_backend(dir.path().join("u.db"), Some("custom")).unwrap();
        let handle = u.embedder_handle();
        *handle.slot.init_error.lock().unwrap() =
            Some(("no such library".into(), std::time::Instant::now(), true));
        assert!(handle.warmup().is_err());
        let engine = u.embed_text("x").unwrap_err().to_string();
        assert!(engine.contains("no such library"), "{engine}");
    }

    #[test]
    fn open_with_puts_the_index_in_the_asked_engine() {
        let asked = VectorBackend::default_backend();
        let dir = tempfile::tempdir().unwrap();
        let u = Uteke::open_with(
            dir.path().join("u.db"),
            OpenOptions {
                vector_backend: Some(asked),
                ..OpenOptions::default()
            },
        )
        .unwrap();
        assert_eq!(u.index.read().unwrap().backend(), asked);
        for b in [VectorBackend::Usearch, VectorBackend::Vecq] {
            let opened = Uteke::open_with(
                dir.path().join("other.db"),
                OpenOptions {
                    vector_backend: Some(b),
                    ..OpenOptions::default()
                },
            );
            assert_eq!(opened.is_ok(), b.is_compiled_in(), "{b:?}");
            // A store without an index file runs on the asked engine too.
            if b.is_compiled_in() {
                let options = OpenOptions {
                    vector_backend: Some(b),
                    ..OpenOptions::default()
                };
                let u = Uteke::open_with(":memory:", options).unwrap();
                assert_eq!(u.index.read().unwrap().backend(), b);
            }
        }
    }

    /// Two engines of one process, each with its own home, and no `set_var`.
    #[cfg(feature = "onnx")]
    #[test]
    fn open_with_gives_each_engine_its_own_paths() {
        let dir = tempfile::tempdir().unwrap();
        let open = |name: &str| {
            Uteke::open_with(
                dir.path().join(format!("{name}.db")),
                OpenOptions {
                    home: Some(dir.path().join(name)),
                    ort_lib_path: Some(dir.path().join("no-such-library")),
                    ..OpenOptions::default()
                },
            )
            .unwrap()
        };
        let (a, b) = (open("a"), open("b"));
        assert_eq!(a.embedder_handle().paths.home, Some(dir.path().join("a")));
        assert_eq!(
            a.embedder_handle().paths.ort_lib,
            Some(dir.path().join("no-such-library"))
        );
        assert_eq!(b.embedder_handle().paths.home, Some(dir.path().join("b")));
        let doctor = serde_json::to_string(&a.doctor().unwrap()).unwrap();
        assert!(doctor.contains("Model files not found"), "{doctor}");
    }
}
