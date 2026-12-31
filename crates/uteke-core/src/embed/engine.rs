//! ONNX-based embedding engine using EmbeddingGemma Q4 (768d).

use crate::Error;
use crate::embed::ort_init;
use crate::embed::{Embedder, OnnxPaths};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

const MODEL_DIR_NAME: &str = "embeddinggemma-q4";
const MODEL_FILE: &str = "model_q4.onnx";
const MODEL_DATA_FILE: &str = "model_q4.onnx_data";
const TOKENIZER_FILE: &str = "tokenizer.json";
const MODEL_DIMS: usize = 768;
const MAX_SEQ_LEN: usize = 2048;

const HF_REPO: &str = "onnx-community/embeddinggemma-300m-ONNX";

/// Expected SHA256 checksums for model files.
/// Pin these to prevent corrupted/tampered downloads from causing cryptic ONNX failures.
const MODEL_CHECKSUMS: &[(&str, &str)] = &[
    (
        "model_q4.onnx",
        "ad1dfee81a70f7944b9b9d1cc6e48075b832881cf33fab2f2b248be78f3f0043",
    ),
    (
        "model_q4.onnx_data",
        "599962c3143b040de2dd05e5975be3e9091dd067cacc6a8f7186e3203bab9e02",
    ),
    (
        "tokenizer.json",
        "4dda02faaf32bc91031dc8c88457ac272b00c1016cc679757d1c441b248b9c47",
    ),
];

/// ONNX Runtime session settings for [`OnnxEmbedder`].
///
/// The defaults keep the behaviour every client already has. Servers and
/// shared hosts can trade a little latency for memory or CPU (#1864):
///
/// - `cpu_arena: false` returns buffers to the allocator after each run, so
///   RSS falls back after a long input instead of staying at its peak.
/// - `spinning: false` stops idle intra-op threads from busy-waiting. Measured
///   on 2 cores: a short text 29.4 -> 34.7 ms, CPU at low traffic 39% -> 25%.
/// - `threads` sets the intra-op thread count (`None` = all cores).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct OnnxOptions {
    /// ORT CPU memory arena (and memory pattern). Default `true`.
    pub cpu_arena: bool,
    /// Intra-op thread spinning. Default `true`.
    pub spinning: bool,
    /// Intra-op threads; `None` = `available_parallelism()`. Default `None`.
    pub threads: Option<usize>,
}

impl Default for OnnxOptions {
    fn default() -> Self {
        Self {
            cpu_arena: true,
            spinning: true,
            threads: None,
        }
    }
}

impl OnnxOptions {
    /// Set [`OnnxOptions::cpu_arena`].
    pub fn cpu_arena(mut self, on: bool) -> Self {
        self.cpu_arena = on;
        self
    }

    /// Set [`OnnxOptions::spinning`].
    pub fn spinning(mut self, on: bool) -> Self {
        self.spinning = on;
        self
    }

    /// Set [`OnnxOptions::threads`]; `0` means all cores.
    pub fn threads(mut self, n: usize) -> Self {
        self.threads = (n > 0).then_some(n);
        self
    }
}

/// ONNX-based embedding engine using EmbeddingGemma Q4 (768d).
///
/// Implements the [`Embedder`] trait. Uses **separate locks** for the
/// tokenizer and ONNX session so tokenization (Phase 1) and inference
/// (Phase 2) can proceed concurrently across threads.
///
/// **Lazy loading** (#896): The ONNX session and tokenizer are NOT loaded in
/// `new()`. They are loaded on the first `embed()` call via a double-check
/// locking pattern with a dedicated `init_lock`, guaranteeing exactly one
/// model load even under concurrent first calls. This allows
/// `CachingEmbedder` to skip the ~2s model load entirely on cache hits.
pub struct OnnxEmbedder {
    /// Lazily-initialized ONNX session.
    /// `!Sync` — must be serialized via `session_lock` during inference.
    session: Mutex<Option<ort::session::Session>>,
    /// Lazily-initialized tokenizer.
    /// Tokenization only needs `&self` on the tokenizer, so this lock is
    /// held briefly during Phase 1 and does NOT conflict with inference.
    tokenizer: Mutex<Option<tokenizers::Tokenizer>>,
    /// Serializes the one-time model load (double-check locking pattern).
    /// Prevents duplicate 188MB downloads under concurrent first calls.
    init_lock: Mutex<()>,
    /// Set (Release) once session and tokenizer are stored, so the per-call
    /// fast path does not take the session lock and queue behind inference.
    loaded: AtomicBool,
    /// Session settings used at load time.
    options: OnnxOptions,
    /// Where the model and the runtime library are, when not the default.
    paths: OnnxPaths,
}

impl OnnxEmbedder {
    /// Create a new embedding engine.
    ///
    /// Does NOT load the ONNX model — model loading is deferred to the first
    /// `embed()` call (`lazy_load()`). This allows `CachingEmbedder` to skip
    /// the model load entirely when serving from cache (#896).
    pub fn new() -> Result<Self, Error> {
        Self::with_options(OnnxOptions::default())
    }

    /// Like [`OnnxEmbedder::new`], with explicit ONNX Runtime session settings.
    pub fn with_options(options: OnnxOptions) -> Result<Self, Error> {
        Self::with_paths(options, OnnxPaths::default())
    }

    /// Like [`OnnxEmbedder::with_options`], with explicit file locations.
    pub fn with_paths(options: OnnxOptions, paths: OnnxPaths) -> Result<Self, Error> {
        Ok(Self {
            session: Mutex::new(None),
            tokenizer: Mutex::new(None),
            init_lock: Mutex::new(()),
            loaded: AtomicBool::new(false),
            options,
            paths,
        })
    }

    /// The session settings this engine loads with.
    pub fn options(&self) -> OnnxOptions {
        self.options
    }

    /// Lazily load the ONNX model on first use.
    /// Uses a sentinel-based double-check to guarantee exactly one
    /// `load_model()` call even under concurrent first calls — no duplicate
    /// 188MB downloads. Does NOT permanently cache failures: if `load_model()`
    /// returns an error, the next call will retry.
    fn lazy_load(&self) -> Result<(), Error> {
        // Fast path: already initialized. An atomic flag, not the session
        // lock: under concurrency that lock is held for a whole inference, so
        // checking it here made every caller wait one extra run.
        if self.loaded.load(Ordering::Acquire) {
            return Ok(());
        }

        // Slow path: acquire init lock. This serializes the one-time load.
        let _init_guard = self
            .init_lock
            .lock()
            .map_err(|_| Error::lock("ONNX embedder init_lock"))?;

        // Double-check after acquiring init_lock: another thread may have
        // completed the load while we were waiting.
        {
            let session = self
                .session
                .lock()
                .map_err(|_| Error::lock("ONNX session during lazy_load double-check"))?;
            if session.is_some() {
                return Ok(());
            }
        }

        // We are the winner: load the model.
        // Note: we do NOT cache failures — transient errors should retry.
        let loaded = Self::load_model(self.options, &self.paths)?;

        // Store tokenizer FIRST, then session. Session is the sentinel —
        // other threads see is_some() only after both are stored, so there
        // is no window where one is set and the other is not.
        {
            let mut tokenizer = self
                .tokenizer
                .lock()
                .map_err(|_| Error::lock("ONNX tokenizer during store"))?;
            *tokenizer = Some(loaded.1);
        }
        let mut session = self
            .session
            .lock()
            .map_err(|_| Error::lock("ONNX session during store"))?;
        *session = Some(loaded.0);
        self.loaded.store(true, Ordering::Release);
        Ok(())
    }

    /// Download model files (if needed) and load ONNX session + tokenizer.
    /// Called once on first `embed()` invocation.
    fn load_model(
        options: OnnxOptions,
        paths: &OnnxPaths,
    ) -> Result<(ort::session::Session, tokenizers::Tokenizer), Error> {
        // ── Pre-flight: Initialize ORT environment with the correct library ──
        // This detects AVX2 support and loads the appropriate ONNX Runtime shared
        // library (standard AVX2 or legacy SSE4.2 sidecar). Must run before any
        // Session is created. The once_lock ensures we only init once per process.
        // Only success is remembered: another engine may name another library.
        static ORT_READY: Mutex<bool> = Mutex::new(false);
        {
            let mut ready = ORT_READY
                .lock()
                .map_err(|_| Error::lock("ONNX Runtime initialization"))?;
            if !*ready {
                ort_init::init_ort_environment(paths.ort_lib.as_deref()).map_err(|e| {
                    Error::embed_msg(format!(
                        "ONNX Runtime initialization failed: {e}. \
                         Set ORT_LIB_PATH (or OpenOptions::ort_lib_path) to the library file, \
                         or use the standard release bundle."
                    ))
                })?;
                *ready = true;
            }
        }

        let model_dir = Self::model_dir(paths)?;
        std::fs::create_dir_all(&model_dir)
            .map_err(|e| Error::embed("create model directory", e))?;

        let onnx_dir = model_dir.join("onnx");
        std::fs::create_dir_all(&onnx_dir).map_err(|e| Error::embed("create onnx directory", e))?;

        // Set model directory permissions to owner-only (0700) on Unix
        #[cfg(unix)]
        {
            std::fs::set_permissions(&model_dir, std::fs::Permissions::from_mode(0o700)).ok();
            std::fs::set_permissions(&onnx_dir, std::fs::Permissions::from_mode(0o700)).ok();
        }

        let model_path = onnx_dir.join(MODEL_FILE);
        let model_data_path = onnx_dir.join(MODEL_DATA_FILE);
        let tokenizer_path = model_dir.join(TOKENIZER_FILE);

        // Clean up leftover .tmp files from interrupted downloads
        clean_tmp_files(&onnx_dir);
        clean_tmp_files(&model_dir);

        // Download model files if not present
        let needs_download =
            !model_path.exists() || !model_data_path.exists() || !tokenizer_path.exists();
        if needs_download {
            eprintln!("Downloading embedding model (first run)...");
        }
        if !model_path.exists() {
            download_hf_file(HF_REPO, "onnx/model_q4.onnx", &model_path)?;
            verify_checksum(&model_path, "model_q4.onnx")?;
        }
        if !model_data_path.exists() {
            download_hf_file(HF_REPO, "onnx/model_q4.onnx_data", &model_data_path)?;
            verify_checksum(&model_data_path, "model_q4.onnx_data")?;
        }
        if !tokenizer_path.exists() {
            download_hf_file(HF_REPO, "tokenizer.json", &tokenizer_path)?;
            verify_checksum(&tokenizer_path, "tokenizer.json")?;
        }

        // Load ONNX session — all cores for intra-op parallelism unless the
        // caller set a thread count.
        let num_threads = options.threads.unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
        });
        let environment = ort_init::environment().ok_or_else(|| {
            Error::embed_msg("ONNX Runtime environment is not initialized".to_string())
        })?;
        let mut builder = ort::session::Session::builder(environment)
            .map_err(|e| Error::embed("ONNX session builder", e))?
            .with_intra_threads(num_threads)
            .map_err(|e| Error::embed("ONNX intra_threads config", e))?;
        if !options.cpu_arena {
            builder = builder
                .with_execution_providers([ort::ep::CPU::default()
                    .with_arena_allocator(false)
                    .build()])
                .map_err(|e| Error::embed("ONNX CPU provider config", e))?
                .with_memory_pattern(false)
                .map_err(|e| Error::embed("ONNX memory pattern config", e))?;
        }
        if !options.spinning {
            builder = builder
                .with_intra_op_spinning(false)
                .map_err(|e| Error::embed("ONNX spinning config", e))?;
        }
        let session = builder
            .commit_from_file(&model_path)
            .map_err(|e| Error::embed("load ONNX model", e))?;

        // Load tokenizer
        let tokenizer = tokenizers::Tokenizer::from_file(&tokenizer_path)
            .map_err(|e| Error::embed("load tokenizer", e))?;

        Ok((session, tokenizer))
    }

    /// Embed a text string, returning a 768-dimensional f32 vector.
    ///
    /// Takes `&self` — the tokenizer mutex is locked internally.
    pub fn embed(&self, text: &str) -> Result<Vec<f32>, Error> {
        // Lazy-load model on first embed() call
        self.lazy_load()?;

        // Phase 1: tokenize. Holds tokenizer_lock only — does NOT block
        // inference (session_lock).
        let row = {
            let tokenizer_guard = self
                .tokenizer
                .lock()
                .map_err(|_| Error::lock("ONNX tokenizer during tokenize"))?;
            let tokenizer = tokenizer_guard
                .as_ref()
                .ok_or_else(|| Error::embed_msg("tokenizer not loaded after lazy_load"))?;
            tokenize_row(tokenizer, text)?
        };
        // tokenizer_lock dropped — other threads can tokenize while we run inference.

        // Phase 2: one unpadded run. Holds session_lock only.
        let mut out = self.run_rows(&[&row])?;
        Ok(out.pop().expect("one row in, one vector out"))
    }

    /// Embed several texts with padded batch runs (#1853): N in, N out, order
    /// preserved, each vector equal to what [`OnnxEmbedder::embed`] returns
    /// for that text up to float rounding (cosine > 0.99999; most rows differ
    /// by ~2e-7, a single coordinate by up to ~1e-4 depending on the run's
    /// shape).
    ///
    /// Texts are grouped by token length and each run is capped at
    /// `BATCH_MAX_ROWS` (16) rows and `BATCH_MAX_TOKENS` (128) padded tokens, where
    /// batching still pays off. Measured end to end on 2 cores, 32 texts:
    /// 1.20× for ~5-word texts, 1.06× for ~12 words, 1.00× from ~40 words
    /// (those run alone, which is the same work as `embed`). Rows are padded on the right with
    /// a zero attention mask (left padding breaks this model's rotary
    /// position ids).
    pub fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Error> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        self.lazy_load()?;

        let rows: Vec<TokenRow> = {
            let tokenizer_guard = self
                .tokenizer
                .lock()
                .map_err(|_| Error::lock("ONNX tokenizer during batch tokenize"))?;
            let tokenizer = tokenizer_guard
                .as_ref()
                .ok_or_else(|| Error::embed_msg("tokenizer not loaded after lazy_load"))?;
            texts
                .iter()
                .map(|t| tokenize_row(tokenizer, t))
                .collect::<Result<_, _>>()?
        };

        let lens: Vec<usize> = rows.iter().map(|r| r.ids.len()).collect();
        let mut out: Vec<Option<Vec<f32>>> = vec![None; texts.len()];
        for batch in plan_batches(&lens, BATCH_MAX_TOKENS, BATCH_MAX_ROWS) {
            let refs: Vec<&TokenRow> = batch.iter().map(|&i| &rows[i]).collect();
            for (i, v) in batch.into_iter().zip(self.run_rows(&refs)?) {
                out[i] = Some(v);
            }
        }
        Ok(out
            .into_iter()
            .map(|v| v.expect("every text is in one batch"))
            .collect())
    }

    /// One ONNX run over `rows`, right-padded to the longest, returning one
    /// L2-normalised 768d vector per row.
    fn run_rows(&self, rows: &[&TokenRow]) -> Result<Vec<Vec<f32>>, Error> {
        let batch = rows.len();
        let seq_len = rows.iter().map(|r| r.ids.len()).max().unwrap_or(0);
        let mut ids = Vec::with_capacity(batch * seq_len);
        let mut mask = Vec::with_capacity(batch * seq_len);
        for r in rows {
            let pad = seq_len - r.ids.len();
            ids.extend_from_slice(&r.ids);
            ids.extend(std::iter::repeat_n(PAD_ID, pad));
            mask.extend_from_slice(&r.mask);
            mask.extend(std::iter::repeat_n(0i64, pad));
        }
        let shape = vec![batch as i64, seq_len as i64];
        let input_ids_tensor =
            ort::value::Tensor::<i64>::from_array((shape.clone(), ids.into_boxed_slice()))
                .map_err(|e| Error::embed("create input_ids tensor", e))?;
        let attention_mask_tensor =
            ort::value::Tensor::<i64>::from_array((shape, mask.into_boxed_slice()))
                .map_err(|e| Error::embed("create attention_mask tensor", e))?;

        // session.run() is !Sync so this serializes inference calls, but
        // tokenization proceeds concurrently on other threads.
        // EmbeddingGemma has 2 outputs:
        //   output[0] = last_hidden_state (batch, seq_len, 768)
        //   output[1] = sentence_embedding (batch, 768) — already mean-pooled
        //               over the attention mask
        let flat: Vec<f32> = {
            let mut session_guard = self
                .session
                .lock()
                .map_err(|_| Error::lock("ONNX session during inference"))?;
            let session = session_guard
                .as_mut()
                .ok_or_else(|| Error::embed_msg("session not loaded after lazy_load"))?;
            let outputs = session
                .run(ort::inputs![input_ids_tensor, attention_mask_tensor])
                .map_err(|e| Error::embed("ONNX inference", e))?;
            let emb_view = outputs[1]
                .try_extract_tensor::<f32>()
                .map_err(|e| Error::embed("extract sentence embedding", e))?;
            emb_view.1.to_vec()
        };
        // session_lock dropped — post-processing runs without any lock.

        if flat.len() != batch * MODEL_DIMS {
            return Err(Error::embed_msg(format!(
                "sentence_embedding has {} values, expected {batch} x {MODEL_DIMS}",
                flat.len()
            )));
        }
        Ok(flat
            .chunks(MODEL_DIMS)
            .map(|row| {
                let mut v = row.to_vec();
                let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
                if norm > 0.0 {
                    for x in v.iter_mut() {
                        *x /= norm;
                    }
                }
                v
            })
            .collect())
    }

    /// Get the embedding dimension (associated function for backward compat).
    pub fn dims() -> usize {
        MODEL_DIMS
    }

    fn model_dir(paths: &OnnxPaths) -> Result<PathBuf, Error> {
        let home = match &paths.home {
            Some(home) => home.clone(),
            None => crate::uteke_home()?,
        };
        Ok(home.join("models").join(MODEL_DIR_NAME))
    }
}

/// Padding token for batched runs; masked out, so its value does not reach
/// the output (Gemma's `<pad>` is id 0).
const PAD_ID: i64 = 0;

/// Most rows in one batched run.
const BATCH_MAX_ROWS: usize = 16;

/// Most padded tokens (rows × longest row) in one batched run. Measured on
/// 2 cores, 32 texts: 256 made 40-word texts slightly slower (0.98×) for no
/// gain on short ones; 64 lost part of the short-text gain (1.11× vs 1.20×).
const BATCH_MAX_TOKENS: usize = 128;

/// Token ids and attention mask of one text, truncated to `MAX_SEQ_LEN`.
struct TokenRow {
    ids: Vec<i64>,
    mask: Vec<i64>,
}

/// Tokenize `text` the way [`OnnxEmbedder::embed`] always has.
fn tokenize_row(tokenizer: &tokenizers::Tokenizer, text: &str) -> Result<TokenRow, Error> {
    // Pre-truncate text to avoid tokenizing content beyond MAX_SEQ_LEN (#1002).
    // ~4 chars per token is a conservative estimate; truncating slightly short
    // is harmless because we discard tokens past MAX_SEQ_LEN anyway.
    const CHARS_PER_TOKEN: usize = 4;
    let max_chars = MAX_SEQ_LEN.saturating_mul(CHARS_PER_TOKEN);
    let truncated_text: &str = if text.len() > max_chars {
        // Find the nearest char boundary at or below max_chars (MSRV-safe).
        let mut end = max_chars;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        &text[..end]
    } else {
        text
    };

    let encoding = tokenizer
        .encode(truncated_text, true)
        .map_err(|e| Error::embed("tokenize text", e))?;
    let seq_len = encoding.get_ids().len().min(MAX_SEQ_LEN);
    Ok(TokenRow {
        ids: encoding.get_ids()[..seq_len]
            .iter()
            .map(|&v| v as i64)
            .collect(),
        mask: encoding.get_attention_mask()[..seq_len]
            .iter()
            .map(|&v| v as i64)
            .collect(),
    })
}

/// Group row indices into batched runs: shortest first, a new run when one
/// more row would pass `max_rows` or `budget` padded tokens. A row longer
/// than `budget` runs alone. Every index appears in exactly one run.
fn plan_batches(lens: &[usize], budget: usize, max_rows: usize) -> Vec<Vec<usize>> {
    let mut order: Vec<usize> = (0..lens.len()).collect();
    order.sort_by_key(|&i| lens[i]);
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    for i in order {
        // Sorted ascending, so lens[i] is the longest row of `cur` plus i.
        let rows = cur.len() + 1;
        if !cur.is_empty() && (rows > max_rows || rows * lens[i] > budget) {
            out.push(std::mem::take(&mut cur));
        }
        cur.push(i);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

impl Embedder for OnnxEmbedder {
    fn load(&self) -> Result<(), Error> {
        self.lazy_load()
    }

    fn embed(&self, text: &str) -> Result<Vec<f32>, Error> {
        // Delegate to inherent method (which locks the tokenizer mutex).
        OnnxEmbedder::embed(self, text)
    }

    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, Error> {
        OnnxEmbedder::embed_batch(self, texts)
    }

    fn dims(&self) -> usize {
        MODEL_DIMS
    }

    fn max_seq_len(&self) -> usize {
        MAX_SEQ_LEN
    }

    fn name(&self) -> &str {
        "embeddinggemma-q4"
    }
}

/// Delete leftover .tmp files from interrupted atomic downloads.
fn clean_tmp_files(dir: &std::path::Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "tmp") {
                tracing::debug!("Cleaning up temp file: {}", path.display());
                std::fs::remove_file(&path).ok();
            }
        }
    }
}

/// Maximum number of download retries.
const MAX_RETRIES: u32 = 3;

/// Connect timeout for HTTP downloads (seconds).
const CONNECT_TIMEOUT_SECS: u64 = 30;

/// Read timeout for HTTP downloads (seconds) — generous for the 187MB data file.
const READ_TIMEOUT_SECS: u64 = 300;

/// Download a file from HuggingFace repo to local path.
///
/// Uses streaming write to a `.tmp` file + atomic rename to prevent corrupt
/// files on crash. Includes connect/read timeouts, retry on transient errors,
/// and a progress indicator for large files.
fn download_hf_file(
    repo: &str,
    path_in_repo: &str,
    local_path: &std::path::Path,
) -> Result<(), Error> {
    let url = format!("https://huggingface.co/{repo}/resolve/main/{path_in_repo}");
    let file_name = local_path
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| path_in_repo.to_string());

    let tmp_path = local_path.with_file_name(format!("{file_name}.tmp"));

    let mut last_err: Option<String> = None;
    for attempt in 1..=MAX_RETRIES {
        if attempt > 1 {
            eprintln!("  Retry {attempt}/{MAX_RETRIES}...");
        }

        match download_hf_file_once(&url, &file_name, &tmp_path) {
            Ok(()) => {
                std::fs::rename(&tmp_path, local_path)
                    .map_err(|e| Error::embed("rename temp to final path", e))?;
                set_owner_only_permissions(local_path);
                return Ok(());
            }
            Err(e) => {
                last_err = Some(format!("{e}"));
                // Clean up partial download so retry starts fresh.
                std::fs::remove_file(&tmp_path).ok();
            }
        }
    }

    Err(Error::embed_msg(format!(
        "Download failed after {MAX_RETRIES} attempts: {}",
        last_err.unwrap_or_default()
    )))
}

/// Single download attempt: stream the response body to a temp file.
fn download_hf_file_once(
    url: &str,
    file_name: &str,
    tmp_path: &std::path::Path,
) -> Result<(), Error> {
    let client = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(CONNECT_TIMEOUT_SECS))
        .timeout(std::time::Duration::from_secs(READ_TIMEOUT_SECS))
        .build()
        .map_err(|e| Error::embed("build HTTP client", e))?;

    let response = client
        .get(url)
        .send()
        .map_err(|e| Error::embed("download model file", e))?;

    if !response.status().is_success() {
        return Err(Error::embed_msg(format!(
            "Download failed with status {} for {url}",
            response.status()
        )));
    }

    let total_size = response.content_length().unwrap_or(0);

    eprintln!(
        "  {file_name} ({total_human})",
        total_human = human_bytes(total_size)
    );

    // Stream the response body to disk — avoids buffering the entire 187MB in RAM.
    let mut tmp_file =
        std::fs::File::create(tmp_path).map_err(|e| Error::embed("create temp file", e))?;
    let mut downloaded: u64 = 0;
    let mut last_pct: u8 = 0;

    let mut reader = response;
    let mut buf = vec![0u8; 64 * 1024]; // 64KB chunks
    loop {
        let bytes_read = reader
            .read(&mut buf)
            .map_err(|e| Error::embed("read download stream", e))?;
        if bytes_read == 0 {
            break;
        }
        tmp_file
            .write_all(&buf[..bytes_read])
            .map_err(|e| Error::embed("write temp file", e))?;
        downloaded += bytes_read as u64;

        // Print progress every 10% for large files.
        if total_size > 0 {
            if let Some(pct) = downloaded
                .checked_mul(100)
                .and_then(|v| v.checked_div(total_size))
            {
                let pct = pct as u8;
                if pct != last_pct && pct.is_multiple_of(10) {
                    eprintln!(
                        "  {file_name}: {pct}% ({}/{} bytes)",
                        downloaded, total_size
                    );
                    last_pct = pct;
                }
            }
        }
    }
    tmp_file
        .sync_all()
        .map_err(|e| Error::embed("flush temp file", e))?;
    drop(tmp_file);

    eprintln!("  ✓ {file_name} downloaded ({})", human_bytes(downloaded));

    // Verify we got the expected bytes when content-length was known.
    if total_size > 0 && downloaded != total_size {
        return Err(Error::embed_msg(format!(
            "Incomplete download: expected {} bytes, got {}",
            total_size, downloaded
        )));
    }

    Ok(())
}

/// Format a byte count as a human-readable string (e.g. "187.0 MB").
fn human_bytes(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;
    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{bytes} bytes")
    }
}

/// Verify SHA256 checksum of a downloaded model file.
fn verify_checksum(path: &std::path::Path, filename: &str) -> Result<(), Error> {
    let expected = MODEL_CHECKSUMS
        .iter()
        .find(|(name, _)| name == &filename)
        .map(|(_, hash)| *hash)
        .ok_or_else(|| Error::embed_msg(format!("No checksum pinned for {filename}")))?;

    let data = std::fs::read(path).map_err(|e| Error::embed("read file for checksum", e))?;
    let mut hasher = Sha256::new();
    hasher.update(&data);
    let digest = hasher.finalize();
    // sha2 0.11 dropped the LowerHex impl on the digest Array type, so format
    // the 32 bytes as lowercase hex manually.
    let actual: String = digest.iter().map(|b| format!("{b:02x}")).collect();

    if actual != expected {
        // Delete corrupted file so next run re-downloads
        std::fs::remove_file(path).ok();
        return Err(Error::embed_msg(format!(
            "SHA256 checksum mismatch for {filename}.\n\
             Expected: {expected}\n\
             Actual:   {actual}\n\
             File deleted. Re-run to re-download."
        )));
    }
    tracing::debug!("Checksum verified: {filename}");
    Ok(())
}

/// Set file permissions to owner-only (0600) on Unix systems.
fn set_owner_only_permissions(path: &std::path::Path) {
    #[cfg(unix)]
    {
        if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
            tracing::warn!("Failed to set permissions on {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
mod options_tests {
    use super::*;

    #[test]
    fn defaults_keep_the_current_session_settings() {
        let o = OnnxOptions::default();
        assert!(o.cpu_arena);
        assert!(o.spinning);
        assert_eq!(o.threads, None);
        assert_eq!(OnnxEmbedder::new().unwrap().options(), o);
    }

    #[test]
    fn builders_set_each_field_and_zero_threads_means_all_cores() {
        let o = OnnxOptions::default()
            .cpu_arena(false)
            .spinning(false)
            .threads(2);
        assert!(!o.cpu_arena);
        assert!(!o.spinning);
        assert_eq!(o.threads, Some(2));
        assert_eq!(o.threads(0).threads, None);
        assert_eq!(OnnxEmbedder::with_options(o).unwrap().options(), o);
    }

    #[test]
    fn a_new_engine_is_not_loaded() {
        let e = OnnxEmbedder::new().unwrap();
        assert!(!e.loaded.load(Ordering::Acquire));
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;

    #[test]
    fn batches_group_by_length_within_rows_and_token_budget() {
        let lens = [10, 3, 200, 5, 9, 4, 300];
        let plan = plan_batches(&lens, 32, 3);
        // Every index exactly once.
        let mut seen: Vec<usize> = plan.iter().flatten().copied().collect();
        seen.sort();
        assert_eq!(seen, (0..lens.len()).collect::<Vec<_>>());
        for run in &plan {
            assert!(run.len() <= 3);
            let longest = run.iter().map(|&i| lens[i]).max().unwrap();
            assert!(run.len() == 1 || run.len() * longest <= 32, "{run:?}");
        }
        // Shortest first; over-budget rows run alone.
        assert_eq!(plan[0], vec![1, 5, 3]);
        assert!(plan.contains(&vec![2]) && plan.contains(&vec![6]));
    }

    #[test]
    fn empty_input_plans_nothing() {
        assert!(plan_batches(&[], 256, 16).is_empty());
    }

    #[test]
    fn empty_batch_needs_no_model() {
        // Returns before lazy_load, so this works without the model files.
        assert!(
            OnnxEmbedder::new()
                .unwrap()
                .embed_batch(&[])
                .unwrap()
                .is_empty()
        );
    }

    /// Needs the model (UTEKE_HOME) and libonnxruntime (ORT_LIB_PATH):
    /// `cargo test -p uteke-core --lib batch_tests -- --ignored`.
    #[test]
    #[ignore = "needs the ONNX model and runtime"]
    fn batched_vectors_match_single_runs() {
        let e = OnnxEmbedder::new().unwrap();
        let texts: Vec<String> = [
            "hi",
            "the deploy failed because the token expired",
            "rotate the staging api token every ninety days and record who did it",
            "kopi",
            "a much longer note about the database migration plan, the rollback steps, \
             the owners of each step and the window in which it has to finish",
            "hi",
        ]
        .iter()
        .map(|s| s.to_string())
        .chain((0..20).map(|i| format!("short memory number {i}")))
        .collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let batched = e.embed_batch(&refs).unwrap();
        assert_eq!(batched.len(), refs.len());
        for (t, b) in refs.iter().zip(&batched) {
            let single = e.embed(t).unwrap();
            let diff = single
                .iter()
                .zip(b)
                .map(|(x, y)| (x - y).abs())
                .fold(0f32, f32::max);
            let cos: f32 = single.iter().zip(b).map(|(x, y)| x * y).sum();
            // ORT picks kernels by batch shape, so a coordinate can move by
            // ~1e-4 (seen once in 26 rows); leaked padding would be ~1e-2.
            assert!(
                cos > 0.99999 && diff < 1e-3,
                "{t:?}: cos {cos}, max abs diff {diff}"
            );
        }
    }
}
