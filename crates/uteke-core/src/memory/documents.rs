//! Document engine — wiki/knowledge base support (#406).
//!
//! Full markdown content lives in the `documents` table. Content is chunked
//! via the markdown chunker (#405) and each chunk gets its own embedding for
//! semantic search at the section level.
//!
//! #438: Hierarchical documents with depth-10 support.
//! Uses hybrid adjacency list + materialized path for O(1) subtree queries.

use crate::Error;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

/// Maximum depth for document hierarchy.
pub const MAX_DEPTH: i64 = 10;

/// Which documents a query is about (#1731): ordinary documents, or the files
/// of an indexed skill package (`content_type = 'skill'`). Skill files stay out
/// of every ordinary list, search, recall and similarity answer, and only the
/// skill library reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DocKind {
    Plain,
    Skill,
}

/// A document in the knowledge base.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    /// Unique UUID.
    pub id: String,
    /// URL-friendly identifier (globally unique).
    pub slug: String,
    /// Human-readable title.
    pub title: String,
    /// Full markdown content.
    pub content: String,
    /// Namespace (deprecated — kept for backward compat, always None for new docs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    /// Author attribution (optional).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// JSON array of tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// JSON metadata object.
    #[serde(default)]
    pub metadata: serde_json::Value,
    /// Version number (incremented on each edit).
    pub version: i64,
    /// Content type: "markdown" or "text".
    pub content_type: String,
    /// Creation timestamp (RFC3339).
    pub created_at: String,
    /// Last update timestamp (RFC3339).
    pub updated_at: String,
    /// Parent document ID (NULL = root).
    #[serde(default)]
    pub parent_id: Option<String>,
    /// Materialized path for O(1) subtree queries (e.g. "/uuid/uuid/").
    #[serde(default)]
    pub path: String,
    /// Depth in tree (0 = root).
    #[serde(default)]
    pub depth: i64,
    /// Manual ordering within siblings.
    #[serde(default)]
    pub sort_order: i64,
    /// Whether this document has children (denormalized).
    #[serde(default)]
    pub has_children: bool,
}

/// A chunk of a document — used for semantic search.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentChunk {
    /// Unique UUID.
    pub id: String,
    /// Parent document ID.
    pub document_id: String,
    /// Index within the document (0-based).
    pub chunk_index: i64,
    /// Section heading (empty if no heading).
    pub heading: String,
    /// Chunk text content.
    pub content: String,
    /// Character offset from start of document content.
    pub char_start: i64,
    /// Character offset end (exclusive).
    pub char_end: i64,
    /// Tags inherited from parent document.
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Summary of a document (for list views).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocumentSummary {
    pub id: String,
    pub slug: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    pub version: i64,
    pub updated_at: String,
    /// Parent document ID (NULL = root).
    #[serde(default)]
    pub parent_id: Option<String>,
    /// Depth in tree (0 = root).
    #[serde(default)]
    pub depth: i64,
    /// Whether this document has children.
    #[serde(default)]
    pub has_children: bool,
    /// Manual ordering within siblings.
    #[serde(default)]
    pub sort_order: i64,
}

/// Result from document search (semantic or FTS5).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentSearchResult {
    /// Matched document summary.
    pub document: DocumentSummary,
    /// Matched chunk heading (empty if FTS match).
    #[serde(default)]
    pub chunk_heading: String,
    /// Matched chunk text snippet (empty if FTS match).
    #[serde(default)]
    pub chunk_snippet: String,
    /// Relevance score (cosine similarity for semantic, rank-based for FTS).
    pub score: f32,
    /// Search mode that produced this result.
    pub mode: String,
}

/// `(exact, like-prefix)` that select a subtree by `path`: the document itself
/// is `exact`, its descendants match `prefix`.
fn subtree_selectors(path: &str) -> (String, String) {
    (
        path.to_string(),
        format!("{}%", escape_like(&subtree_dir(path))),
    )
}

/// The RAW (unescaped) directory form of `path`: always ends with `/`. Use it
/// for plain string comparisons (`starts_with`); the LIKE prefix from
/// [`subtree_selectors`] is escaped and must only be bound to SQL.
fn subtree_dir(path: &str) -> String {
    if path.ends_with('/') {
        path.to_string()
    } else {
        format!("{path}/")
    }
}

/// Escape `\`, `%` and `_` so a stored path is matched literally by
/// `LIKE ... ESCAPE '\'`. Without it `/my_doc/%` also matched `/myxdoc/...`
/// and a move/delete could rewrite or remove unrelated subtrees.
fn escape_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Rewrite the `path`/`depth` of every descendant of the document at
/// `old_path` after that document moved to `new_path` (`depth_diff` = new depth
/// minus old depth). The document itself (`skip_id`) is not touched. A document
/// with an empty legacy `path` has no addressable descendants (matching
/// `"" + "/%"` would hit every row), so nothing is rewritten. Returns the
/// number of descendants updated. Shared by `move_document` and the re-parenting
/// branch of `upsert_document` (#1377).
fn rewrite_descendants(
    conn: &rusqlite::Connection,
    old_path: &str,
    new_path: &str,
    depth_diff: i64,
    skip_id: &str,
) -> Result<usize, Error> {
    if old_path.is_empty() {
        return Ok(0);
    }
    let (old_exact, old_prefix) = subtree_selectors(old_path);
    // Replace ONLY the leading prefix (substr), never other occurrences of the
    // old path inside a descendant's path.
    conn.execute(
        "UPDATE documents SET path = ?2 || substr(path, length(?1) + 1), depth = depth + ?3 \
         WHERE path LIKE ?4 ESCAPE '\\' AND id != ?5",
        params![old_exact, new_path, depth_diff, old_prefix, skip_id],
    )
    .map_err(|e| Error::db("update descendant paths", e))
}

/// Deepest `depth` found in the subtree rooted at `old_path` (itself included),
/// or `None` for a legacy row without a path.
fn max_subtree_depth(conn: &rusqlite::Connection, old_path: &str) -> Option<i64> {
    if old_path.is_empty() {
        return None;
    }
    let (_, prefix) = subtree_selectors(old_path);
    conn.query_row(
        "SELECT MAX(depth) FROM documents WHERE path LIKE ?1 ESCAPE '\\'",
        params![prefix],
        |row| row.get::<_, Option<i64>>(0),
    )
    .unwrap_or(None)
}

/// Recompute a document's denormalized `has_children` flag from the actual
/// rows. Used wherever a parent can gain or lose a child so the flag cannot go
/// stale (#1332).
fn refresh_has_children(conn: &rusqlite::Connection, doc_id: &str) -> Result<(), Error> {
    conn.execute(
        "UPDATE documents SET has_children = \
         EXISTS(SELECT 1 FROM documents c WHERE c.parent_id = documents.id) \
         WHERE id = ?1",
        params![doc_id],
    )
    .map_err(|e| Error::db("refresh has_children", e))?;
    Ok(())
}

/// Row mapper for Document (full document queries).
/// Columns: id, slug, title, content, namespace, author, tags, metadata, version,
///          content_type, created_at, updated_at, parent_id, path, depth, sort_order, has_children
fn row_to_document(row: &rusqlite::Row) -> rusqlite::Result<Document> {
    let tags_str: String = row.get(6)?;
    let meta_str: String = row.get(7)?;
    Ok(Document {
        id: row.get(0)?,
        slug: row.get(1)?,
        title: row.get(2)?,
        content: row.get(3)?,
        namespace: row.get(4)?,
        author: row.get(5)?,
        tags: serde_json::from_str(&tags_str).unwrap_or_default(),
        metadata: serde_json::from_str(&meta_str).unwrap_or(serde_json::Value::Null),
        version: row.get(8)?,
        content_type: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        parent_id: row.get(12)?,
        path: row.get(13)?,
        depth: row.get(14)?,
        sort_order: row.get(15)?,
        has_children: row.get::<_, i64>(16).map(|v| v != 0).unwrap_or(false),
    })
}

/// Row mapper for DocumentSummary (list/tree queries).
/// Columns: id, slug, title, namespace, author, version, updated_at,
///          parent_id, depth, has_children, sort_order
fn row_to_summary(row: &rusqlite::Row) -> rusqlite::Result<DocumentSummary> {
    Ok(DocumentSummary {
        id: row.get(0)?,
        slug: row.get(1)?,
        title: row.get(2)?,
        namespace: row.get(3)?,
        author: row.get(4)?,
        version: row.get(5)?,
        updated_at: row.get(6)?,
        parent_id: row.get(7)?,
        depth: row.get(8)?,
        has_children: row.get::<_, i64>(9).map(|v| v != 0).unwrap_or(false),
        sort_order: row.get(10)?,
    })
}

impl super::Store {
    /// Create or replace a document (#406, #438, #614).
    ///
    /// If a document with the same slug exists, it is updated
    /// (version incremented, content replaced, chunks rebuilt).
    /// Slugs are globally unique (no namespace isolation).
    /// Returns the document ID.
    pub fn upsert_document(&self, doc: &Document) -> Result<String, Error> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::db("begin document upsert transaction", e))?;
        let doc_id = self.upsert_document_in(&tx, doc)?;
        tx.commit()
            .map_err(|e| Error::db("commit document upsert", e))?;
        Ok(doc_id)
    }

    /// Upsert a document and replace its chunks in ONE transaction.
    ///
    /// `chunks` must already be embedded (embedding is slow and must not run
    /// under a transaction or the index lock). Either the new document row and
    /// all of its chunks are committed, or nothing changes. Returns the
    /// document id (the existing id when the slug already exists).
    pub fn upsert_document_with_chunks(
        &self,
        doc: &Document,
        chunks: &[(DocumentChunk, Vec<f32>)],
    ) -> Result<String, Error> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::db("begin document upsert transaction", e))?;
        let doc_id = self.upsert_document_in(&tx, doc)?;
        for (chunk, embedding) in chunks {
            debug_assert_eq!(
                chunk.document_id, doc_id,
                "chunk must belong to the upserted document"
            );
            self.insert_document_chunk(chunk, embedding)?;
        }
        tx.commit()
            .map_err(|e| Error::db("commit document upsert", e))?;
        Ok(doc_id)
    }

    /// Partial update plus chunk replacement in ONE transaction (content
    /// changed). Returns the updated document and the ids of the chunks that
    /// were replaced (so the caller can drop them from the vector index), or
    /// `None` if the document does not exist (nothing is written).
    pub fn update_document_with_chunks(
        &self,
        id: &str,
        title: Option<&str>,
        content: Option<&str>,
        tags: Option<&[String]>,
        metadata: Option<&serde_json::Value>,
        chunks: &[(DocumentChunk, Vec<f32>)],
    ) -> Result<Option<(Document, Vec<String>)>, Error> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::db("begin document update transaction", e))?;
        // update_document / delete_chunks_for_documents / insert_document_chunk
        // all run on this connection, so they join the open transaction.
        let Some(updated) = self.update_document(id, title, content, tags, metadata)? else {
            return Ok(None);
        };
        let old_chunk_ids =
            self.delete_chunks_for_documents(std::slice::from_ref(&id.to_string()))?;
        for (chunk, embedding) in chunks {
            self.insert_document_chunk(chunk, embedding)?;
        }
        tx.commit()
            .map_err(|e| Error::db("commit document update", e))?;
        Ok(Some((updated, old_chunk_ids)))
    }

    /// Body of [`Self::upsert_document`], run inside the caller's transaction.
    fn upsert_document_in(
        &self,
        tx: &rusqlite::Transaction<'_>,
        doc: &Document,
    ) -> Result<String, Error> {
        // Check if document exists (by slug — globally unique).
        let existing: Option<String> = tx
            .query_row(
                "SELECT id FROM documents WHERE slug = ?1",
                params![doc.slug],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| Error::db("query existing document", e))?;

        let doc_id = if let Some(id) = existing {
            // Remember the previous parent: a re-parenting upsert must fix the
            // flag on BOTH the old and the new parent (#1332).
            let (old_parent, old_path, old_depth): (Option<String>, String, i64) = tx
                .query_row(
                    "SELECT parent_id, path, depth FROM documents WHERE id = ?1",
                    params![id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()
                .map_err(|e| Error::db("read previous parent", e))?
                .unwrap_or((None, String::new(), 0));
            // A re-parenting upsert moves the whole subtree: refuse a cycle and
            // a result deeper than MAX_DEPTH BEFORE writing anything (#1377).
            let moved = doc.path != old_path;
            if moved && !old_path.is_empty() {
                // Raw string comparison: the LIKE prefix is escaped and would not
                // match a path containing `_` or `%` (CodeCora on #1378).
                let inside_old_subtree =
                    doc.path.starts_with(&subtree_dir(&old_path)) && doc.path != old_path;
                if inside_old_subtree {
                    return Err(Error::validation(
                        "cannot move document into its own descendant",
                    ));
                }
                if let Some(deepest) = max_subtree_depth(tx, &old_path) {
                    if deepest + (doc.depth - old_depth) > MAX_DEPTH {
                        return Err(Error::validation("move would exceed maximum depth of 10"));
                    }
                }
            }
            // Update existing document.
            let version = doc.version + 1;
            tx.execute(
                "UPDATE documents SET title = ?1, content = ?2, tags = ?3, metadata = ?4, \
                 version = ?5, updated_at = ?6, parent_id = ?7, path = ?8, depth = ?9, \
                 sort_order = ?10, author = ?11 WHERE id = ?12",
                params![
                    doc.title,
                    doc.content,
                    serde_json::to_string(&doc.tags).unwrap_or_else(|_| "[]".into()),
                    doc.metadata.to_string(),
                    version,
                    doc.updated_at,
                    doc.parent_id,
                    doc.path,
                    doc.depth,
                    doc.sort_order,
                    doc.author,
                    id
                ],
            )
            .map_err(|e| Error::db("update document", e))?;
            // Delete old chunks.
            tx.execute(
                "DELETE FROM document_chunks WHERE document_id = ?1",
                params![id],
            )
            .map_err(|e| Error::db("delete old document chunks", e))?;
            if moved {
                rewrite_descendants(tx, &old_path, &doc.path, doc.depth - old_depth, &id)?;
            }
            for parent in old_parent.iter().chain(doc.parent_id.iter()) {
                refresh_has_children(tx, parent)?;
            }
            id
        } else {
            // Insert new document. Documents are global (#614): the engine names
            // no namespace, and the column default decides what is stored. A
            // store created by this version has `namespace TEXT DEFAULT NULL`;
            // a store that went through schema v11 keeps `NOT NULL DEFAULT
            // 'default'` (migration v13 only drops the unique index). Binding
            // NULL explicitly fails on the latter ("NOT NULL constraint failed:
            // documents.namespace"), so the column is left out when there is no
            // namespace and both kinds of store apply their own default.
            let tags = serde_json::to_string(&doc.tags).unwrap_or_else(|_| "[]".into());
            let metadata = doc.metadata.to_string();
            let result = match &doc.namespace {
                Some(namespace) => tx.execute(
                    "INSERT INTO documents (id, slug, title, content, namespace, author, tags, \
                     metadata, version, content_type, created_at, updated_at, parent_id, path, \
                     depth, sort_order) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                    params![
                        doc.id,
                        doc.slug,
                        doc.title,
                        doc.content,
                        namespace,
                        doc.author,
                        tags,
                        metadata,
                        doc.version,
                        doc.content_type,
                        doc.created_at,
                        doc.updated_at,
                        doc.parent_id,
                        doc.path,
                        doc.depth,
                        doc.sort_order,
                    ],
                ),
                None => tx.execute(
                    "INSERT INTO documents (id, slug, title, content, author, tags, metadata, \
                     version, content_type, created_at, updated_at, parent_id, path, depth, \
                     sort_order) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                    params![
                        doc.id,
                        doc.slug,
                        doc.title,
                        doc.content,
                        doc.author,
                        tags,
                        metadata,
                        doc.version,
                        doc.content_type,
                        doc.created_at,
                        doc.updated_at,
                        doc.parent_id,
                        doc.path,
                        doc.depth,
                        doc.sort_order,
                    ],
                ),
            };
            result.map_err(|e| Error::db("insert document", e))?;
            // Update parent's has_children flag.
            if let Some(ref pid) = doc.parent_id {
                tx.execute(
                    "UPDATE documents SET has_children = 1 WHERE id = ?1",
                    params![pid],
                )
                .map_err(|e| Error::db("update parent has_children", e))?;
            }
            doc.id.clone()
        };

        Ok(doc_id)
    }

    /// Partially update a document — only provided fields are changed.
    ///
    /// Returns the updated document (full). Returns `None` if not found.
    /// Version is always incremented. Chunks are NOT rebuilt here
    /// (caller must handle re-chunking if content changed).
    pub fn update_document(
        &self,
        id: &str,
        title: Option<&str>,
        content: Option<&str>,
        tags: Option<&[String]>,
        metadata: Option<&serde_json::Value>,
    ) -> Result<Option<Document>, Error> {
        let existing = match self.get_document(id)? {
            Some(doc) => doc,
            None => return Ok(None),
        };

        let new_title = title.unwrap_or(&existing.title);
        let new_version = existing.version + 1;
        let now = chrono::Utc::now().to_rfc3339();

        // Build SET clause dynamically — only update columns that changed.
        let set_title = title.is_some();
        let set_content = content.is_some();
        let set_tags = tags.is_some();
        let set_meta = metadata.is_some();

        // Always update version and updated_at.
        let mut set_clauses = vec!["version = ?1".to_string(), "updated_at = ?2".to_string()];
        let mut param_idx = 3usize;

        if set_title {
            set_clauses.push(format!("title = ?{param_idx}"));
            param_idx += 1;
        }
        if set_content {
            set_clauses.push(format!("content = ?{param_idx}"));
            param_idx += 1;
        }
        if set_tags {
            set_clauses.push(format!("tags = ?{param_idx}"));
            param_idx += 1;
        }
        if set_meta {
            set_clauses.push(format!("metadata = ?{param_idx}"));
            param_idx += 1;
        }

        let set_sql = set_clauses.join(", ");
        let sql = format!("UPDATE documents SET {set_sql} WHERE id = ?{param_idx}");

        // Build params dynamically.
        let mut param_values: Vec<Box<dyn rusqlite::types::ToSql>> =
            vec![Box::new(new_version), Box::new(now)];
        if set_title {
            param_values.push(Box::new(new_title.to_string()));
        }
        if let Some(c) = content {
            param_values.push(Box::new(c.to_string()));
        }
        if let Some(t) = tags {
            param_values.push(Box::new(
                serde_json::to_string(t).unwrap_or_else(|_| "[]".into()),
            ));
        }
        if let Some(m) = metadata {
            param_values.push(Box::new(m.to_string()));
        }
        // WHERE id = ?
        param_values.push(Box::new(id.to_string()));

        let param_refs: Vec<&dyn rusqlite::types::ToSql> =
            param_values.iter().map(|v| v.as_ref()).collect();

        self.conn
            .execute(&sql, param_refs.as_slice())
            .map_err(|e| Error::db("update document (partial)", e))?;

        // Fetch and return the updated document.
        self.get_document(id)
    }

    /// Insert a document chunk with embedding (#406).
    pub fn insert_document_chunk(
        &self,
        chunk: &DocumentChunk,
        embedding: &[f32],
    ) -> Result<(), Error> {
        let embedding_blob = super::store::serialize_embedding(embedding);
        self.conn
            .execute(
                "INSERT INTO document_chunks (id, document_id, chunk_index, heading, content, \
                 embedding, char_start, char_end, tags, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    chunk.id,
                    chunk.document_id,
                    chunk.chunk_index,
                    chunk.heading,
                    chunk.content,
                    embedding_blob,
                    chunk.char_start,
                    chunk.char_end,
                    serde_json::to_string(&chunk.tags).unwrap_or_else(|_| "[]".into()),
                    chrono::Utc::now().to_rfc3339(),
                ],
            )
            .map_err(|e| Error::db("insert document chunk", e))?;
        Ok(())
    }

    /// Get a document by ID.
    pub fn get_document(&self, id: &str) -> Result<Option<Document>, Error> {
        let doc = self
            .conn
            .query_row(
                "SELECT id, slug, title, content, namespace, author, tags, metadata, version, \
                 content_type, created_at, updated_at, parent_id, path, depth, \
                 sort_order, has_children FROM documents WHERE id = ?1",
                params![id],
                row_to_document,
            )
            .optional()
            .map_err(|e| Error::db("get document", e))?;
        Ok(doc)
    }

    /// Get a document by slug (globally unique).
    pub fn get_document_by_slug(&self, slug: &str) -> Result<Option<Document>, Error> {
        let doc = self
            .conn
            .query_row(
                "SELECT id, slug, title, content, namespace, author, tags, metadata, version, \
                 content_type, created_at, updated_at, parent_id, path, depth, \
                 sort_order, has_children FROM documents \
                 WHERE slug = ?1",
                params![slug],
                row_to_document,
            )
            .optional()
            .map_err(|e| Error::db("get document by slug", e))?;
        Ok(doc)
    }

    /// List documents across all namespaces (legacy global view).
    ///
    /// Back-compat wrapper for [`Self::list_documents_ns`] — prefer the
    /// `_ns` variant (#1268).
    pub fn list_documents(&self, limit: usize) -> Result<Vec<DocumentSummary>, Error> {
        self.list_documents_ns(None, limit)
    }

    /// List documents, optionally scoped to a namespace (#1268).
    ///
    /// `None` lists across all namespaces (legacy global behavior); a
    /// namespace value returns only documents whose namespace matches
    /// exactly. Documents with a NULL namespace are only visible in the
    /// global view.
    pub fn list_documents_ns(
        &self,
        namespace: Option<&str>,
        limit: usize,
    ) -> Result<Vec<DocumentSummary>, Error> {
        let limit = limit.min(1000) as i64;

        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, slug, title, namespace, author, version, updated_at, \
                 parent_id, depth, has_children, sort_order \
                 FROM documents WHERE (?1 IS NULL OR namespace = ?1) \
                 AND content_type != 'skill' \
                 ORDER BY updated_at DESC LIMIT ?2",
            )
            .map_err(|e| Error::db("prepare list documents", e))?;

        let rows = stmt
            .query_map(params![namespace, limit], row_to_summary)
            .map_err(|e| Error::db("list documents query", e))?;

        let docs: Vec<DocumentSummary> = rows.filter_map(|r| r.ok()).collect();
        Ok(docs)
    }

    /// One page of documents (newest first, ties broken by id so pages never
    /// overlap), optionally scoped to a namespace. `limit` is clamped to 1000
    /// per page; callers that need everything (export) loop on `offset`.
    pub fn list_documents_page(
        &self,
        namespace: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<DocumentSummary>, Error> {
        let limit = limit.clamp(1, 1000) as i64;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, slug, title, namespace, author, version, updated_at, \
                 parent_id, depth, has_children, sort_order \
                 FROM documents WHERE (?1 IS NULL OR namespace = ?1) \
                 ORDER BY updated_at DESC, id ASC LIMIT ?2 OFFSET ?3",
            )
            .map_err(|e| Error::db("prepare list documents page", e))?;
        let rows = stmt
            .query_map(params![namespace, limit, offset as i64], row_to_summary)
            .map_err(|e| Error::db("list documents page query", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| Error::db("read documents page", e))
    }

    /// List root documents (parent_id IS NULL), global.
    pub fn list_root_documents(&self, limit: usize) -> Result<Vec<DocumentSummary>, Error> {
        self.list_root_documents_ns(None, limit)
    }

    /// List root documents, optionally scoped to a namespace (#1268).
    ///
    /// Namespace filtering happens in SQL BEFORE the LIMIT so a scoped view
    /// still returns matches that fall outside the N most-recent global rows
    /// (CodeCora alert on the filter-after-limit variant).
    pub fn list_root_documents_ns(
        &self,
        namespace: Option<&str>,
        limit: usize,
    ) -> Result<Vec<DocumentSummary>, Error> {
        let limit = limit.min(1000) as i64;

        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, slug, title, namespace, author, version, updated_at, \
                 parent_id, depth, has_children, sort_order \
                 FROM documents WHERE parent_id IS NULL AND (?1 IS NULL OR namespace = ?1) \
                 AND content_type != 'skill' \
                 ORDER BY sort_order, updated_at DESC LIMIT ?2",
            )
            .map_err(|e| Error::db("prepare list root documents", e))?;

        let rows = stmt
            .query_map(params![namespace, limit], row_to_summary)
            .map_err(|e| Error::db("list root documents query", e))?;

        let docs: Vec<DocumentSummary> = rows.filter_map(|r| r.ok()).collect();
        Ok(docs)
    }

    /// List direct children of a document.
    pub fn list_document_children(
        &self,
        parent_id: &str,
        limit: usize,
    ) -> Result<Vec<DocumentSummary>, Error> {
        let limit = limit.min(1000) as i64;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, slug, title, namespace, author, version, updated_at, \
             parent_id, depth, has_children, sort_order \
             FROM documents WHERE parent_id = ?1 \
             ORDER BY sort_order, updated_at DESC LIMIT ?2",
            )
            .map_err(|e| Error::db("prepare list children", e))?;

        let rows = stmt
            .query_map(params![parent_id, limit], row_to_summary)
            .map_err(|e| Error::db("list children query", e))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// Get all descendants of a document (subtree) via path prefix scan.
    pub fn list_descendants(
        &self,
        id_or_slug: &str,
        max_depth: Option<i64>,
        limit: usize,
    ) -> Result<Vec<DocumentSummary>, Error> {
        let limit = limit.min(1000) as i64;
        let doc = match self.get_document_by_slug(id_or_slug)? {
            Some(d) => d,
            None => self
                .get_document(id_or_slug)?
                .ok_or_else(|| Error::validation("document not found for descendants query"))?,
        };
        let (_, path_prefix) = subtree_selectors(&doc.path);

        if let Some(max) = max_depth {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, slug, title, namespace, author, version, updated_at, \
                 parent_id, depth, has_children, sort_order \
                 FROM documents WHERE path LIKE ?1 ESCAPE '\\' AND id != ?4 AND depth <= ?2 \
                 ORDER BY path, sort_order LIMIT ?3",
                )
                .map_err(|e| Error::db("prepare list descendants", e))?;
            let rows = stmt
                .query_map(params![path_prefix, max, limit, doc.id], row_to_summary)
                .map_err(|e| Error::db("list descendants query", e))?;
            Ok(rows.filter_map(|r| r.ok()).collect())
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, slug, title, namespace, author, version, updated_at, \
                 parent_id, depth, has_children, sort_order \
                 FROM documents WHERE path LIKE ?1 ESCAPE '\\' AND id != ?3 \
                 ORDER BY path, sort_order LIMIT ?2",
                )
                .map_err(|e| Error::db("prepare list descendants", e))?;
            let rows = stmt
                .query_map(params![path_prefix, limit, doc.id], row_to_summary)
                .map_err(|e| Error::db("list descendants query", e))?;
            Ok(rows.filter_map(|r| r.ok()).collect())
        }
    }

    /// Get breadcrumbs from root to a document.
    pub fn get_breadcrumbs(&self, id_or_slug: &str) -> Result<Vec<DocumentSummary>, Error> {
        let doc = match self.get_document_by_slug(id_or_slug)? {
            Some(d) => d,
            None => self
                .get_document(id_or_slug)?
                .ok_or_else(|| Error::validation("document not found for breadcrumbs query"))?,
        };

        // Extract UUIDs from path: "/uuid1/uuid2/uuid3/"
        let uuids: Vec<&str> = doc.path.split('/').filter(|s| !s.is_empty()).collect();

        if uuids.is_empty() {
            return Ok(vec![DocumentSummary {
                id: doc.id,
                slug: doc.slug,
                title: doc.title,
                namespace: doc.namespace,
                author: doc.author,
                version: doc.version,
                updated_at: doc.updated_at,
                parent_id: None,
                depth: 0,
                has_children: doc.has_children,
                sort_order: doc.sort_order,
            }]);
        }

        let placeholders: String = uuids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let query = format!(
            "SELECT id, slug, title, namespace, author, version, updated_at, \
             parent_id, depth, has_children, sort_order \
             FROM documents WHERE id IN ({}) ORDER BY depth",
            placeholders
        );
        let mut stmt = self
            .conn
            .prepare(&query)
            .map_err(|e| Error::db("prepare breadcrumbs", e))?;
        let params: Vec<&dyn rusqlite::types::ToSql> = uuids
            .iter()
            .map(|s| s as &dyn rusqlite::types::ToSql)
            .collect();
        let rows = stmt
            .query_map(params.as_slice(), row_to_summary)
            .map_err(|e| Error::db("breadcrumbs query", e))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// Count subtree size (number of descendants) for a document.
    pub fn count_descendants(&self, doc_id: &str) -> Result<usize, Error> {
        let path: String = self
            .conn
            .query_row(
                "SELECT path FROM documents WHERE id = ?1",
                params![doc_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| Error::db("get path for count", e))?
            .unwrap_or_default();
        if path.is_empty() {
            return Ok(0);
        }
        let (_, prefix) = subtree_selectors(&path);
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM documents WHERE path LIKE ?1 ESCAPE '\\' AND id != ?2",
                params![prefix, doc_id],
                |row| row.get(0),
            )
            .map_err(|e| Error::db("count descendants", e))?;
        Ok(count as usize)
    }

    /// Move a document to a new parent (re-parent subtree).
    ///
    /// Updates path, depth, and sort_order for the moved node and all descendants.
    /// Returns the number of documents affected.
    pub fn move_document(
        &self,
        doc_id: &str,
        new_parent_id: Option<&str>,
        new_sort_order: Option<i64>,
    ) -> Result<usize, Error> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::db("begin move transaction", e))?;

        // Fetch current state BEFORE any mutation.
        let current: Option<(String, String, i64, Option<String>)> = tx
            .query_row(
                "SELECT id, path, depth, parent_id FROM documents WHERE id = ?1",
                params![doc_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| Error::db("fetch current document for move", e))?;

        let (cur_id, old_path, old_depth, old_parent_id) = match current {
            Some(v) => v,
            None => return Ok(0),
        };

        // Legacy pre-v12 rows have an empty `path` (the migration never
        // backfilled it). `"" + "/%"` would match EVERY document and rewrite all
        // their paths/depths, so such a document is moved on its own: it has no
        // addressable descendants (#1332).
        let has_path = !old_path.is_empty();
        let (_, old_prefix) = subtree_selectors(&old_path);

        // Safety checks.
        if let Some(parent) = new_parent_id {
            if parent == doc_id {
                return Err(Error::validation("cannot move document into itself"));
            }
            let parent_path: String = tx
                .query_row(
                    "SELECT path FROM documents WHERE id = ?1",
                    params![parent],
                    |row| row.get(0),
                )
                .unwrap_or_default();
            if !old_path.is_empty() && parent_path.starts_with(&old_path) {
                return Err(Error::validation(
                    "cannot move document into its own descendant",
                ));
            }
            // Depth guard: max 10.
            let parent_depth: i64 = tx
                .query_row(
                    "SELECT depth FROM documents WHERE id = ?1",
                    params![parent],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            let new_depth = parent_depth + 1;
            let max_child_depth: i64 = if has_path {
                tx.query_row(
                    "SELECT MAX(depth) FROM documents WHERE path LIKE ?1 ESCAPE '\\'",
                    params![old_prefix],
                    |row| row.get::<_, Option<i64>>(0),
                )
                .unwrap_or(None)
                .unwrap_or(old_depth)
            } else {
                old_depth
            };
            let depth_diff = new_depth - old_depth;
            if max_child_depth + depth_diff > MAX_DEPTH {
                return Err(Error::validation("move would exceed maximum depth of 10"));
            }
        }

        // Compute new path and depth.
        let (new_path, new_depth) = if let Some(parent) = new_parent_id {
            let parent_path: String = tx
                .query_row(
                    "SELECT path FROM documents WHERE id = ?1",
                    params![parent],
                    |row| row.get(0),
                )
                .unwrap_or_default();
            let parent_depth: i64 = tx
                .query_row(
                    "SELECT depth FROM documents WHERE id = ?1",
                    params![parent],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            let path = if parent_path.is_empty() {
                format!("/{}/", cur_id)
            } else {
                format!("{}{}/", parent_path, cur_id)
            };
            (path, parent_depth + 1)
        } else {
            (format!("/{}/", cur_id), 0)
        };

        let sort = new_sort_order.unwrap_or(0);
        let depth_diff = new_depth - old_depth;

        // Update the moving document.
        tx.execute(
            "UPDATE documents SET parent_id = ?1, path = ?2, depth = ?3, sort_order = ?4 \
             WHERE id = ?5",
            params![new_parent_id, new_path, new_depth, sort, doc_id],
        )
        .map_err(|e| Error::db("update moved document", e))?;

        // Update all descendants: replace old prefix with new prefix, adjust depth.
        // Use substr() to replace ONLY the prefix portion (not all occurrences),
        // avoiding corruption when old_path appears multiple times in a descendant path.
        // length(old_path) is the offset where the suffix begins.
        let n = rewrite_descendants(&tx, &old_path, &new_path, depth_diff, doc_id)?;

        // Update new parent's has_children flag.
        if let Some(parent) = new_parent_id {
            tx.execute(
                "UPDATE documents SET has_children = 1 WHERE id = ?1",
                params![parent],
            )
            .map_err(|e| Error::db("update new parent has_children", e))?;
        }

        // Recompute old parent's has_children flag (may have lost last child).
        if let Some(ref old_parent) = old_parent_id {
            // Only recompute if moving away from old parent (not moving to root).
            if new_parent_id != Some(old_parent.as_ref()) {
                let has_any: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM documents WHERE parent_id = ?1 LIMIT 1)",
                        params![old_parent],
                        |row| row.get(0),
                    )
                    .unwrap_or(false);
                tx.execute(
                    "UPDATE documents SET has_children = ?2 WHERE id = ?1",
                    params![old_parent, has_any as i64],
                )
                .map_err(|e| Error::db("update old parent has_children", e))?;
            }
        }

        tx.commit().map_err(|e| Error::db("commit move", e))?;

        Ok(n + 1)
    }

    /// Delete a document by ID (cascades to children and chunks).
    ///
    /// Returns (deleted, subtree_size).
    pub fn delete_document(&self, id: &str) -> Result<(bool, usize), Error> {
        let subtree_size = self.count_descendants(id)?;
        // The parent may lose its last child: remember it to refresh the flag.
        let parent_id: Option<String> = self
            .conn
            .query_row(
                "SELECT parent_id FROM documents WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| Error::db("read parent before delete", e))?
            .flatten();
        // Fetch the document's path for cascade delete.
        let path: String = self
            .conn
            .query_row(
                "SELECT path FROM documents WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap_or_default();
        let cascade_prefix = if path.is_empty() {
            // fallback: try UUID-based prefix
            subtree_selectors(&format!("/{id}/")).1
        } else {
            subtree_selectors(&path).1
        };

        // Collect all descendant document IDs (including self) for junction cleanup.
        // Clean up room_documents junction entries BEFORE deleting the documents
        // (so the subquery SELECT slug FROM documents still has rows to match).
        self.conn
            .execute(
                "DELETE FROM room_documents WHERE doc_slug IN \
                 (SELECT slug FROM documents WHERE id = ?1 OR path LIKE ?2 ESCAPE '\\')",
                params![id, &cascade_prefix],
            )
            .map_err(|e| Error::db("cleanup room_documents junction on doc delete", e))?;

        let n = self
            .conn
            .execute(
                "DELETE FROM documents WHERE id = ?1 OR path LIKE ?2 ESCAPE '\\'",
                params![id, cascade_prefix],
            )
            .map_err(|e| Error::db("delete document", e))?;
        if let Some(parent) = parent_id {
            refresh_has_children(&self.conn, &parent)?;
        }
        Ok((n > 0, subtree_size))
    }

    /// Count all documents (global).
    #[deprecated(note = "unused — candidate for removal in future version")]
    #[allow(dead_code)]
    pub fn count_documents(&self) -> Result<usize, Error> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM documents", [], |row| row.get(0))
            .map_err(|e| Error::db("count documents", e))?;
        Ok(count as usize)
    }

    /// FTS5 search on documents (title + slug), global.
    ///
    /// Returns matching document summaries ordered by FTS5 rank.
    /// Best-effort: returns empty if FTS table doesn't exist.
    pub fn search_documents_fts(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<DocumentSummary>, Error> {
        self.search_documents_fts_kind(query, limit, DocKind::Plain)
    }

    /// [`Self::search_documents_fts`] over one kind of document: ordinary
    /// documents, or skill-package files (#1731). The kind is a SQL
    /// condition, so it applies before the limit.
    pub(crate) fn search_documents_fts_kind(
        &self,
        query: &str,
        limit: usize,
        kind: DocKind,
    ) -> Result<Vec<DocumentSummary>, Error> {
        let limit = limit.min(100) as i64;
        let sql = "SELECT d.id, d.slug, d.title, d.namespace, d.author, d.version, d.updated_at, \
             d.parent_id, d.depth, d.has_children, d.sort_order \
             FROM documents d JOIN documents_fts fts ON d.rowid = fts.rowid \
             WHERE documents_fts MATCH ?1 AND (d.content_type = 'skill') = ?3 \
             ORDER BY rank LIMIT ?2";

        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| Error::db("prepare FTS search", e))?;

        let rows = stmt
            .query_map(
                params![query, limit, kind == DocKind::Skill],
                row_to_summary,
            )
            .map_err(|e| Error::db("FTS search query", e))?;

        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// The LIKE pattern selecting a document and its descendants by `path`
    /// (for [`Self::document_vectors`]).
    pub(crate) fn subtree_like_pattern(doc: &Document) -> String {
        subtree_selectors(&doc.path).1
    }

    /// Every document (optionally of one namespace, one id or one subtree)
    /// with its document vector (#1730): the mean of its chunk vectors,
    /// L2-normalised, `None` when a chunk has no vector or there are no
    /// chunks. Read from SQLite, one pass, ordered by slug.
    ///
    /// `namespace` follows `list_documents_ns` (`None` = every document).
    /// `subtree` is `(root id, LIKE pattern)` from [`Self::subtree_like_pattern`];
    /// the root is kept even when its stored path is empty.
    pub(crate) fn document_vectors(
        &self,
        namespace: Option<&str>,
        only_id: Option<&str>,
        subtree: Option<(&str, &str)>,
    ) -> Result<Vec<crate::doc_similarity::DocVector>, Error> {
        self.document_vectors_kind(namespace, only_id, subtree, DocKind::Plain)
    }

    /// [`Self::document_vectors`] over one kind of document (#1731); the skill
    /// kind is the root file of each package, `SKILL.md`. With `only_id` the
    /// kind is not applied: the caller named the document.
    pub(crate) fn document_vectors_kind(
        &self,
        namespace: Option<&str>,
        only_id: Option<&str>,
        subtree: Option<(&str, &str)>,
        kind: DocKind,
    ) -> Result<Vec<crate::doc_similarity::DocVector>, Error> {
        use crate::doc_similarity::{DocVector, VectorAccumulator};
        let (root_id, pattern) = match subtree {
            Some((id, pat)) => (Some(id), Some(pat)),
            None => (None, None),
        };
        let mut stmt = self
            .conn
            .prepare(
                "SELECT d.id, d.slug, d.title, d.namespace, d.author, d.version, d.updated_at, \
                 d.parent_id, d.depth, d.has_children, d.sort_order, c.id, c.embedding \
                 FROM documents d LEFT JOIN document_chunks c ON c.document_id = d.id \
                 WHERE (?1 IS NULL OR d.namespace = ?1) AND (?2 IS NULL OR d.id = ?2) \
                   AND (?3 IS NULL OR d.id = ?3 OR d.path LIKE ?4 ESCAPE '\\') \
                   AND (?2 IS NOT NULL OR ((d.content_type = 'skill') = ?5 \
                        AND (?5 = 0 OR d.parent_id IS NULL))) \
                 ORDER BY d.slug, d.id, c.chunk_index",
            )
            .map_err(|e| Error::db("prepare document vectors", e))?;
        let rows = stmt
            .query_map(
                params![namespace, only_id, root_id, pattern, kind == DocKind::Skill],
                |row| {
                    Ok((
                        row_to_summary(row)?,
                        row.get::<_, Option<String>>(11)?,
                        row.get::<_, Option<Vec<u8>>>(12)?,
                    ))
                },
            )
            .map_err(|e| Error::db("document vectors query", e))?;

        let mut out: Vec<DocVector> = Vec::new();
        let mut current: Option<(DocumentSummary, VectorAccumulator)> = None;
        for row in rows {
            let (summary, chunk_id, blob) =
                row.map_err(|e| Error::db("document vectors row", e))?;
            if current.as_ref().is_none_or(|(s, _)| s.id != summary.id) {
                if let Some((s, acc)) = current.take() {
                    out.push(DocVector {
                        summary: s,
                        vector: acc.finish(),
                    });
                }
                current = Some((summary, VectorAccumulator::default()));
            }
            if chunk_id.is_some() {
                let embedding = blob.map(|b| super::store::deserialize_embedding(&b));
                if let Some((_, acc)) = current.as_mut() {
                    acc.add_chunk(embedding.as_deref());
                }
            }
        }
        if let Some((s, acc)) = current.take() {
            out.push(DocVector {
                summary: s,
                vector: acc.finish(),
            });
        }
        Ok(out)
    }

    /// Chunks with no vector, as `(id, content)` (#1587): what a structural
    /// import leaves behind, since the export carries no embeddings.
    pub fn chunks_missing_embeddings(&self) -> Result<Vec<(String, String)>, Error> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, content FROM document_chunks \
                 WHERE embedding IS NULL OR length(embedding) = 0 ORDER BY document_id, chunk_index",
            )
            .map_err(|e| Error::db("prepare chunks missing embeddings", e))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| Error::db("chunks missing embeddings query", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| Error::db("read chunks missing embeddings", e))
    }

    /// Store the vector of one chunk (#1587).
    pub fn set_chunk_embedding(&self, chunk_id: &str, embedding: &[f32]) -> Result<bool, Error> {
        let rows = self
            .conn
            .execute(
                "UPDATE document_chunks SET embedding = ?1 WHERE id = ?2",
                params![super::store::serialize_embedding(embedding), chunk_id],
            )
            .map_err(|e| Error::db("set chunk embedding", e))?;
        Ok(rows > 0)
    }

    /// Load ALL document chunks (id, content), with or without a vector
    /// (#1842). The `--force` re-embed walks these to rewrite every chunk
    /// vector with the current embedder, not just the missing ones.
    pub fn all_chunks_for_reembed(&self) -> Result<Vec<(String, String)>, Error> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, content FROM document_chunks \
                 ORDER BY document_id, chunk_index",
            )
            .map_err(|e| Error::db("prepare all chunks for reembed", e))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| Error::db("read all chunks for reembed", e))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| Error::db("read all chunks for reembed", e))
    }

    /// Load embeddings for ALL document chunks (id, embedding).
    ///
    /// Used by `repair()` to rebuild the vector index including document
    /// chunk vectors — `load_all` returns memories only, so without this the
    /// rebuild silently evicts every `chunk:<id>` entry (#1110).
    pub fn load_all_chunk_embeddings(&self) -> Result<Vec<(String, Vec<f32>)>, Error> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, embedding FROM document_chunks WHERE embedding IS NOT NULL AND length(embedding) > 0")
            .map_err(|e| Error::db("prepare load all chunk embeddings", e))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Vec<u8>>(1)?))
            })
            .map_err(|e| Error::db("load all chunk embeddings query", e))?;
        Ok(rows
            .filter_map(|r| r.ok())
            .map(|(id, blob)| (id, super::store::deserialize_embedding(&blob)))
            .collect())
    }

    /// Get document chunks by their IDs (for semantic search result enrichment).
    ///
    /// Returns chunk data needed for search result display.
    pub fn get_chunks_by_ids(
        &self,
        chunk_ids: &[String],
    ) -> Result<Vec<(String, String, String, String)>, Error> {
        if chunk_ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders: String = chunk_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT id, document_id, heading, content FROM document_chunks WHERE id IN ({})",
            placeholders
        );
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| Error::db("prepare get chunks by ids", e))?;

        let params: Vec<&dyn rusqlite::types::ToSql> = chunk_ids
            .iter()
            .map(|s| s as &dyn rusqlite::types::ToSql)
            .collect();

        let rows = stmt
            .query_map(params.as_slice(), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|e| Error::db("get chunks by ids query", e))?;

        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// Get chunks by IDs, preserving the order of the input `chunk_ids` list.
    ///
    /// Used by doc_search to align with usearch result ordering.
    pub fn get_chunks_by_ids_ordered(
        &self,
        chunk_ids: &[String],
    ) -> Result<Vec<(String, String, String, String)>, Error> {
        let all = self.get_chunks_by_ids(chunk_ids)?;
        let map: std::collections::HashMap<String, (String, String, String, String)> =
            all.into_iter().map(|c| (c.0.clone(), c)).collect();
        Ok(chunk_ids
            .iter()
            .filter_map(|id| map.get(id).cloned())
            .collect())
    }

    /// Delete chunks belonging to a set of document IDs.
    ///
    /// Get chunk IDs for a list of document IDs, WITHOUT deleting them.
    /// Used to capture old chunk IDs before an upsert that deletes chunks internally.
    pub fn get_chunk_ids_for_documents(&self, doc_ids: &[String]) -> Result<Vec<String>, Error> {
        if doc_ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders: String = doc_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let sql = format!(
            "SELECT id FROM document_chunks WHERE document_id IN ({})",
            placeholders
        );
        let params: Vec<&dyn rusqlite::types::ToSql> = doc_ids
            .iter()
            .map(|s| s as &dyn rusqlite::types::ToSql)
            .collect();
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| Error::db("prepare select chunk ids (no-delete)", e))?;
        let ids: Vec<String> = stmt
            .query_map(params.as_slice(), |row| row.get::<_, String>(0))
            .map_err(|e| Error::db("select chunk ids (no-delete)", e))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(ids)
    }

    /// Used during document update to clear old chunks before re-chunking.
    /// Returns the IDs of deleted chunks (for usearch cleanup).
    pub fn delete_chunks_for_documents(&self, doc_ids: &[String]) -> Result<Vec<String>, Error> {
        if doc_ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders: String = doc_ids.iter().map(|_| "?").collect::<Vec<_>>().join(",");
        let select_sql = format!(
            "SELECT id FROM document_chunks WHERE document_id IN ({})",
            placeholders
        );
        let mut stmt = self
            .conn
            .prepare(&select_sql)
            .map_err(|e| Error::db("prepare select chunk ids", e))?;

        let params: Vec<&dyn rusqlite::types::ToSql> = doc_ids
            .iter()
            .map(|s| s as &dyn rusqlite::types::ToSql)
            .collect();

        let ids: Vec<String> = stmt
            .query_map(params.as_slice(), |row| row.get::<_, String>(0))
            .map_err(|e| Error::db("select chunk ids", e))?
            .filter_map(|r| r.ok())
            .collect();

        let delete_sql = format!(
            "DELETE FROM document_chunks WHERE document_id IN ({})",
            placeholders
        );
        let params2: Vec<&dyn rusqlite::types::ToSql> = doc_ids
            .iter()
            .map(|s| s as &dyn rusqlite::types::ToSql)
            .collect();
        let mut del_stmt = self
            .conn
            .prepare(&delete_sql)
            .map_err(|e| Error::db("prepare delete chunks", e))?;
        del_stmt
            .execute(params2.as_slice())
            .map_err(|e| Error::db("delete chunks", e))?;

        Ok(ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::store::Store;

    fn open_test_store() -> Store {
        Store::open(":memory:").unwrap()
    }

    fn make_doc(id: &str, slug: &str, title: &str) -> Document {
        let now = chrono::Utc::now().to_rfc3339();
        Document {
            id: id.to_string(),
            slug: slug.to_string(),
            title: title.to_string(),
            content: "# Hello\n\nWorld".to_string(),
            namespace: None,
            author: None,
            tags: vec![],
            metadata: serde_json::Value::Null,
            version: 1,
            content_type: "markdown".to_string(),
            created_at: now.clone(),
            updated_at: now,
            parent_id: None,
            path: format!("/{}/", id),
            depth: 0,
            sort_order: 0,
            has_children: false,
        }
    }

    fn make_child_doc(
        id: &str,
        slug: &str,
        title: &str,
        parent_id: &str,
        parent_path: &str,
    ) -> Document {
        let mut doc = make_doc(id, slug, title);
        doc.parent_id = Some(parent_id.to_string());
        doc.path = format!("{}{}/", parent_path, id);
        doc.depth = parent_path.split('/').filter(|s| !s.is_empty()).count() as i64;
        doc.sort_order = 0;
        doc
    }

    fn fts_titles(store: &Store, query: &str) -> Vec<String> {
        store
            .search_documents_fts(query, 10)
            .unwrap()
            .into_iter()
            .map(|d| d.title)
            .collect()
    }

    /// #1349: updating a document's title (partial update and upsert) must work
    /// and keep the external-content FTS index in step.
    #[test]
    fn test_document_title_change_keeps_fts_in_sync() {
        let store = Store::open(":memory:").unwrap();
        let mut doc = make_doc("doc-t", "fts-title", "Zeppelin Handbook");
        doc.content = "body about airships".to_string();
        store.upsert_document(&doc).unwrap();
        assert_eq!(fts_titles(&store, "zeppelin"), vec!["Zeppelin Handbook"]);

        // Partial update with a new title.
        store
            .update_document("doc-t", Some("Dirigible Handbook"), None, None, None)
            .unwrap()
            .expect("document exists");
        assert!(
            fts_titles(&store, "zeppelin").is_empty(),
            "old title gone from FTS"
        );
        assert_eq!(fts_titles(&store, "dirigible"), vec!["Dirigible Handbook"]);

        // Upsert on the same slug with yet another title and new content.
        let mut again = make_doc("doc-t", "fts-title", "Blimp Handbook");
        again.content = "body about balloons".to_string();
        store.upsert_document(&again).unwrap();
        assert!(fts_titles(&store, "dirigible").is_empty());
        assert_eq!(fts_titles(&store, "blimp"), vec!["Blimp Handbook"]);
        assert_eq!(fts_titles(&store, "balloons"), vec!["Blimp Handbook"]);
    }

    /// #1349: deleting a document must remove it from FTS and must not leave
    /// the index in a state where later writes fail.
    #[test]
    fn test_document_delete_removes_fts_entry() {
        let store = Store::open(":memory:").unwrap();
        let mut doc = make_doc("doc-d", "fts-delete", "Gazebo Plans");
        doc.content = "plans for a gazebo".to_string();
        store.upsert_document(&doc).unwrap();
        assert_eq!(fts_titles(&store, "gazebo").len(), 1);

        store.delete_document("doc-d").unwrap();
        assert!(fts_titles(&store, "gazebo").is_empty(), "no stale FTS hit");

        // The slug can be reused and updated afterwards.
        let again = make_doc("doc-d2", "fts-delete", "Pergola Plans");
        store.upsert_document(&again).unwrap();
        store
            .update_document("doc-d2", Some("Pergola Plans v2"), None, None, None)
            .unwrap();
        assert_eq!(fts_titles(&store, "pergola"), vec!["Pergola Plans v2"]);
    }

    /// #1349: reopening a database that still has the old triggers heals it.
    #[test]
    fn test_reopening_store_heals_old_documents_fts_triggers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("heal.db");
        {
            let store = Store::open(path.to_str().unwrap()).unwrap();
            store
                .conn
                .execute_batch(
                    "DROP TRIGGER documents_fts_update;
                     DROP TRIGGER documents_fts_delete;
                     CREATE TRIGGER documents_fts_update AFTER UPDATE ON documents BEGIN UPDATE documents_fts SET title = new.title, slug = new.slug, content = new.content WHERE rowid = new.rowid; END;
                     CREATE TRIGGER documents_fts_delete AFTER DELETE ON documents BEGIN DELETE FROM documents_fts WHERE rowid = old.rowid; END;",
                )
                .unwrap();
        }
        let store = Store::open(path.to_str().unwrap()).unwrap();
        for name in ["documents_fts_update", "documents_fts_delete"] {
            let sql: String = store
                .conn
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE type='trigger' AND name=?1",
                    [name],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(sql.contains("'delete'"), "{name} healed on open: {sql}");
        }
    }

    fn has_children(store: &Store, id: &str) -> bool {
        store.get_document(id).unwrap().unwrap().has_children
    }

    /// #1332: deleting a child must clear the parent's denormalized flag.
    #[test]
    fn test_delete_document_refreshes_parent_has_children() {
        let store = open_test_store();
        let parent = make_doc("p", "parent", "Parent");
        store.upsert_document(&parent).unwrap();
        store
            .upsert_document(&make_child_doc("c1", "child-1", "C1", "p", "/p/"))
            .unwrap();
        store
            .upsert_document(&make_child_doc("c2", "child-2", "C2", "p", "/p/"))
            .unwrap();
        assert!(has_children(&store, "p"));

        store.delete_document("c1").unwrap();
        assert!(has_children(&store, "p"), "c2 is still a child");
        store.delete_document("c2").unwrap();
        assert!(
            !has_children(&store, "p"),
            "last child deleted: flag cleared"
        );
    }

    /// #1332: an upsert that changes the parent must fix BOTH parents' flags.
    #[test]
    fn test_upsert_reparent_updates_old_and_new_parent_flags() {
        let store = open_test_store();
        store.upsert_document(&make_doc("a", "a", "A")).unwrap();
        store.upsert_document(&make_doc("b", "b", "B")).unwrap();
        store
            .upsert_document(&make_child_doc("k", "kid", "Kid", "a", "/a/"))
            .unwrap();
        assert!(has_children(&store, "a") && !has_children(&store, "b"));

        // Same slug, new parent.
        let moved = make_child_doc("k", "kid", "Kid", "b", "/b/");
        store.upsert_document(&moved).unwrap();
        assert!(!has_children(&store, "a"), "old parent lost its only child");
        assert!(has_children(&store, "b"), "new parent gained a child");
    }

    /// #1332: a legacy row with an empty `path` made `old_prefix = "/%"` match
    /// every document, rewriting all paths and depths.
    #[test]
    fn test_move_document_with_empty_legacy_path_leaves_others_alone() {
        let store = open_test_store();
        store
            .upsert_document(&make_doc("legacy", "legacy", "Legacy"))
            .unwrap();
        store
            .upsert_document(&make_doc("target", "target", "Target"))
            .unwrap();
        store
            .upsert_document(&make_doc("bystander", "bystander", "By"))
            .unwrap();
        store
            .upsert_document(&make_child_doc(
                "deep",
                "deep",
                "Deep",
                "bystander",
                "/bystander/",
            ))
            .unwrap();
        // pre-v12 row: no path
        store
            .conn
            .execute("UPDATE documents SET path = '' WHERE id = 'legacy'", [])
            .unwrap();

        let before_by = store.get_document("bystander").unwrap().unwrap();
        let before_deep = store.get_document("deep").unwrap().unwrap();
        store.move_document("legacy", Some("target"), None).unwrap();

        let moved = store.get_document("legacy").unwrap().unwrap();
        assert_eq!(moved.parent_id.as_deref(), Some("target"));
        assert_eq!(moved.path, "/target/legacy/");
        assert_eq!(moved.depth, 1);
        let after_by = store.get_document("bystander").unwrap().unwrap();
        let after_deep = store.get_document("deep").unwrap().unwrap();
        assert_eq!(
            (after_by.path, after_by.depth),
            (before_by.path, before_by.depth)
        );
        assert_eq!(
            (after_deep.path, after_deep.depth),
            (before_deep.path, before_deep.depth),
            "unrelated documents must not be rewritten"
        );
    }

    #[test]
    fn test_list_documents_page_walks_every_document_once() {
        let store = open_test_store();
        for i in 0..7 {
            let mut d = make_doc(&format!("d{i}"), &format!("slug-{i}"), &format!("T{i}"));
            // identical timestamps: only the id tie-breaker keeps pages stable
            d.updated_at = "2026-10-08T00:00:00+00:00".to_string();
            store.upsert_document(&d).unwrap();
        }
        let mut seen = Vec::new();
        let mut offset = 0;
        loop {
            let page = store.list_documents_page(None, 3, offset).unwrap();
            if page.is_empty() {
                break;
            }
            offset += page.len();
            seen.extend(page.into_iter().map(|d| d.id));
        }
        seen.sort();
        let mut want: Vec<String> = (0..7).map(|i| format!("d{i}")).collect();
        want.sort();
        assert_eq!(seen, want, "every document exactly once");
    }

    fn path_depth(store: &Store, id: &str) -> (String, i64) {
        let d = store.get_document(id).unwrap().unwrap();
        (d.path, d.depth)
    }

    /// #1377: an upsert that re-parents a document must carry its whole subtree.
    #[test]
    fn test_upsert_reparent_rewrites_descendant_paths_and_depth() {
        let store = open_test_store();
        store.upsert_document(&make_doc("a", "a", "A")).unwrap();
        store.upsert_document(&make_doc("b", "b", "B")).unwrap();
        store
            .upsert_document(&make_child_doc("k", "kid", "Kid", "a", "/a/"))
            .unwrap();
        store
            .upsert_document(&make_child_doc("g", "grand", "Grand", "k", "/a/k/"))
            .unwrap();
        store
            .upsert_document(&make_child_doc("gg", "great", "Great", "g", "/a/k/g/"))
            .unwrap();
        // unrelated sibling subtree that shares a textual prefix with "/a/k/"
        store.upsert_document(&make_doc("ak", "ak", "AK")).unwrap();

        // Same slug, new parent.
        store
            .upsert_document(&make_child_doc("k", "kid", "Kid", "b", "/b/"))
            .unwrap();

        assert_eq!(path_depth(&store, "k"), ("/b/k/".to_string(), 1));
        assert_eq!(path_depth(&store, "g"), ("/b/k/g/".to_string(), 2));
        assert_eq!(path_depth(&store, "gg"), ("/b/k/g/gg/".to_string(), 3));
        assert_eq!(path_depth(&store, "a"), ("/a/".to_string(), 0));
        assert_eq!(path_depth(&store, "ak"), ("/ak/".to_string(), 0));
    }

    /// Dropping the parent (upsert without one) moves the subtree to the root.
    #[test]
    fn test_upsert_to_root_rewrites_descendants() {
        let store = open_test_store();
        store.upsert_document(&make_doc("a", "a", "A")).unwrap();
        store
            .upsert_document(&make_child_doc("k", "kid", "Kid", "a", "/a/"))
            .unwrap();
        store
            .upsert_document(&make_child_doc("g", "grand", "Grand", "k", "/a/k/"))
            .unwrap();

        store.upsert_document(&make_doc("k", "kid", "Kid")).unwrap();

        assert_eq!(path_depth(&store, "k"), ("/k/".to_string(), 0));
        assert_eq!(path_depth(&store, "g"), ("/k/g/".to_string(), 1));
    }

    /// Deleting the old parent must no longer take the moved subtree with it.
    #[test]
    fn test_delete_old_parent_after_reparent_keeps_moved_subtree() {
        let store = open_test_store();
        store.upsert_document(&make_doc("a", "a", "A")).unwrap();
        store.upsert_document(&make_doc("b", "b", "B")).unwrap();
        store
            .upsert_document(&make_child_doc("k", "kid", "Kid", "a", "/a/"))
            .unwrap();
        store
            .upsert_document(&make_child_doc("g", "grand", "Grand", "k", "/a/k/"))
            .unwrap();
        store
            .upsert_document(&make_child_doc("k", "kid", "Kid", "b", "/b/"))
            .unwrap();

        store.delete_document("a").unwrap();
        assert!(store.get_document("k").unwrap().is_some());
        assert!(
            store.get_document("g").unwrap().is_some(),
            "g moved with k and must survive the deletion of a"
        );
    }

    #[test]
    fn test_upsert_reparent_into_own_descendant_is_rejected_atomically() {
        let store = open_test_store();
        store.upsert_document(&make_doc("k", "kid", "Kid")).unwrap();
        store
            .upsert_document(&make_child_doc("g", "grand", "Grand", "k", "/k/"))
            .unwrap();

        // k under its own child g.
        let cyc = make_child_doc("k", "kid", "Kid2", "g", "/k/g/");
        assert!(store.upsert_document(&cyc).is_err());
        assert_eq!(path_depth(&store, "k"), ("/k/".to_string(), 0));
        assert_eq!(path_depth(&store, "g"), ("/k/g/".to_string(), 1));
        assert_eq!(store.get_document("k").unwrap().unwrap().title, "Kid");
    }

    /// CodeCora on #1378: the cycle guard compared a raw path with an escaped
    /// LIKE prefix, so paths containing `_` slipped through.
    #[test]
    fn test_cycle_guard_works_for_paths_with_like_wildcards() {
        let store = open_test_store();
        store.upsert_document(&make_doc("k_1", "k1", "K")).unwrap();
        store
            .upsert_document(&make_child_doc("g_1", "g1", "G", "k_1", "/k_1/"))
            .unwrap();

        let cyc = make_child_doc("k_1", "k1", "K2", "g_1", "/k_1/g_1/");
        let err = store.upsert_document(&cyc).unwrap_err().to_string();
        assert!(err.contains("own descendant"), "{err}");
        assert_eq!(path_depth(&store, "k_1"), ("/k_1/".to_string(), 0));
        assert_eq!(path_depth(&store, "g_1"), ("/k_1/g_1/".to_string(), 1));
    }

    #[test]
    fn test_upsert_reparent_exceeding_max_depth_is_rejected() {
        let store = open_test_store();
        // target chain t0..t4 (depths 0..4)
        store.upsert_document(&make_doc("t0", "t0", "T0")).unwrap();
        let mut path = "/t0/".to_string();
        for i in 1..=4 {
            let id = format!("t{i}");
            store
                .upsert_document(&make_child_doc(
                    &id,
                    &id,
                    &id,
                    &format!("t{}", i - 1),
                    &path,
                ))
                .unwrap();
            path = format!("{path}{id}/");
        }
        // subtree k0 (depth 0) with 9 descendants (depths 1..9)
        store.upsert_document(&make_doc("k0", "k0", "K0")).unwrap();
        let mut kpath = "/k0/".to_string();
        for i in 1..=9 {
            let id = format!("k{i}");
            store
                .upsert_document(&make_child_doc(
                    &id,
                    &id,
                    &id,
                    &format!("k{}", i - 1),
                    &kpath,
                ))
                .unwrap();
            kpath = format!("{kpath}{id}/");
        }

        // k0 under t4 would put k9 at depth 14.
        let moved = make_child_doc("k0", "k0", "K0", "t4", &path);
        let err = store.upsert_document(&moved).unwrap_err().to_string();
        assert!(err.contains("maximum depth"), "{err}");
        assert_eq!(path_depth(&store, "k0"), ("/k0/".to_string(), 0));
        assert_eq!(path_depth(&store, "k9").1, 9);
    }

    /// CodeCora on #1378: paths are matched with LIKE; `_` and `%` must be literal.
    /// `/my_doc/%` used to match `/myxdoc/...` and rewrite/delete unrelated rows.
    #[test]
    fn test_like_wildcards_in_paths_do_not_touch_unrelated_subtrees() {
        let store = open_test_store();
        store
            .upsert_document(&make_doc("my_doc", "my-doc", "Underscore"))
            .unwrap();
        store
            .upsert_document(&make_doc("myxdoc", "myx-doc", "Look-alike"))
            .unwrap();
        store
            .upsert_document(&make_doc("100%", "pct", "Percent"))
            .unwrap();
        store
            .upsert_document(&make_doc("1000", "thousand", "Look-alike 2"))
            .unwrap();
        store
            .upsert_document(&make_doc("dest", "dest", "Dest"))
            .unwrap();
        store
            .upsert_document(&make_child_doc(
                "kid-x", "kid-x", "KidX", "myxdoc", "/myxdoc/",
            ))
            .unwrap();
        store
            .upsert_document(&make_child_doc("kid-k", "kid-k", "KidK", "1000", "/1000/"))
            .unwrap();
        store
            .upsert_document(&make_child_doc(
                "kid-m", "kid-m", "KidM", "my_doc", "/my_doc/",
            ))
            .unwrap();

        // moving my_doc must not rewrite /myxdoc/... (and `%` must not match "1000")
        store.move_document("my_doc", Some("dest"), None).unwrap();
        assert_eq!(
            path_depth(&store, "kid-m"),
            ("/dest/my_doc/kid-m/".to_string(), 2)
        );
        assert_eq!(
            path_depth(&store, "kid-x"),
            ("/myxdoc/kid-x/".to_string(), 1)
        );
        store.move_document("100%", Some("dest"), None).unwrap();
        assert_eq!(path_depth(&store, "kid-k"), ("/1000/kid-k/".to_string(), 1));

        // the same via a re-parenting upsert
        store
            .upsert_document(&make_doc("dest2", "dest2", "Dest2"))
            .unwrap();
        store
            .upsert_document(&make_child_doc(
                "my_doc",
                "my-doc",
                "Underscore",
                "dest2",
                "/dest2/",
            ))
            .unwrap();
        assert_eq!(
            path_depth(&store, "kid-m"),
            ("/dest2/my_doc/kid-m/".to_string(), 2)
        );
        assert_eq!(
            path_depth(&store, "kid-x"),
            ("/myxdoc/kid-x/".to_string(), 1)
        );

        // counting / listing descendants stays literal too
        assert_eq!(store.count_descendants("my_doc").unwrap(), 1);
        assert_eq!(
            store.list_descendants("my_doc", None, 100).unwrap().len(),
            1
        );

        // deleting my_doc removes only its own subtree
        store.delete_document("my_doc").unwrap();
        assert!(store.get_document("kid-m").unwrap().is_none());
        assert!(store.get_document("myxdoc").unwrap().is_some());
        assert!(
            store.get_document("kid-x").unwrap().is_some(),
            "look-alike subtree survives"
        );
    }

    #[test]
    fn test_document_crud() {
        let store = open_test_store();
        let doc = make_doc("doc-1", "getting-started", "Getting Started");

        // Create.
        let id = store.upsert_document(&doc).unwrap();
        assert_eq!(id, "doc-1");

        // Get by ID.
        let got = store.get_document("doc-1").unwrap().unwrap();
        assert_eq!(got.title, "Getting Started");
        assert_eq!(got.depth, 0);
        assert!(got.parent_id.is_none());

        // Get by slug.
        let got2 = store
            .get_document_by_slug("getting-started")
            .unwrap()
            .unwrap();
        assert_eq!(got2.id, "doc-1");

        // List.
        let list = store.list_documents(10).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].slug, "getting-started");

        // Delete.
        let (deleted, subtree) = store.delete_document("doc-1").unwrap();
        assert!(deleted);
        assert_eq!(subtree, 0);
        assert!(store.get_document("doc-1").unwrap().is_none());
    }

    #[test]
    fn test_document_upsert_increments_version() {
        let store = open_test_store();
        let doc = make_doc("doc-1", "test", "V1");

        store.upsert_document(&doc).unwrap();

        let doc2 = Document {
            title: "V2".to_string(),
            content: "Content 2".to_string(),
            ..doc.clone()
        };
        store.upsert_document(&doc2).unwrap();

        let got = store.get_document_by_slug("test").unwrap().unwrap();
        assert_eq!(got.title, "V2");
        assert_eq!(got.version, 2);
    }

    #[test]
    fn test_hierarchy_tree() {
        let store = open_test_store();

        // Root.
        let root = make_doc("root", "company", "Company");
        store.upsert_document(&root).unwrap();

        // Child L1.
        let child1 = make_child_doc("eng", "engineering", "Engineering", "root", "/root/");
        store.upsert_document(&child1).unwrap();

        // Child L2.
        let child2 = make_child_doc("backend", "backend", "Backend", "eng", "/root/eng/");
        store.upsert_document(&child2).unwrap();

        // Verify parent has_children.
        let root_doc = store.get_document("root").unwrap().unwrap();
        assert!(root_doc.has_children);

        // List children.
        let children = store.list_document_children("root", 10).unwrap();
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].slug, "engineering");

        // List descendants.
        let descendants = store.list_descendants("company", None, 100).unwrap();
        assert_eq!(descendants.len(), 2); // eng + backend

        // Breadcrumbs.
        let crumbs = store.get_breadcrumbs("backend").unwrap();
        assert_eq!(crumbs.len(), 3); // company -> engineering -> backend
        assert_eq!(crumbs[0].slug, "company");
        assert_eq!(crumbs[2].slug, "backend");

        // Count descendants.
        assert_eq!(store.count_descendants("root").unwrap(), 2);
        assert_eq!(store.count_descendants("eng").unwrap(), 1);
    }

    #[test]
    fn test_hierarchy_delete_cascade() {
        let store = open_test_store();

        let root = make_doc("root", "root", "Root");
        store.upsert_document(&root).unwrap();
        let child = make_child_doc("child", "child", "Child", "root", "/root/");
        store.upsert_document(&child).unwrap();
        let grandchild = make_child_doc("gc", "grandchild", "GC", "child", "/root/child/");
        store.upsert_document(&grandchild).unwrap();

        // Delete root → cascades to child + grandchild.
        let (deleted, subtree) = store.delete_document("root").unwrap();
        assert!(deleted);
        assert_eq!(subtree, 2);

        assert!(store.get_document("child").unwrap().is_none());
        assert!(store.get_document("gc").unwrap().is_none());
    }

    #[test]
    fn test_hierarchy_move() {
        let store = open_test_store();

        let root = make_doc("root", "root", "Root");
        store.upsert_document(&root).unwrap();
        let parent_a = make_child_doc("pa", "parent-a", "Parent A", "root", "/root/");
        store.upsert_document(&parent_a).unwrap();
        let parent_b = make_child_doc("pb", "parent-b", "Parent B", "root", "/root/");
        store.upsert_document(&parent_b).unwrap();
        let child = make_child_doc("child", "child", "Child", "pa", "/root/pa/");
        store.upsert_document(&child).unwrap();

        // Move child from pa to pb.
        let affected = store.move_document("child", Some("pb"), None).unwrap();
        assert_eq!(affected, 1);

        // Verify new parent.
        let child_doc = store.get_document("child").unwrap().unwrap();
        assert_eq!(child_doc.parent_id.as_deref(), Some("pb"));
        assert_eq!(child_doc.path, "/root/pb/child/");
        assert_eq!(child_doc.depth, 2);

        // Move to root.
        let affected = store.move_document("child", None, Some(99)).unwrap();
        assert_eq!(affected, 1);
        let child_doc = store.get_document("child").unwrap().unwrap();
        assert!(child_doc.parent_id.is_none());
        assert_eq!(child_doc.depth, 0);
        assert_eq!(child_doc.sort_order, 99);
    }

    #[test]
    fn test_hierarchy_move_self_reference() {
        let store = open_test_store();
        let root = make_doc("root", "root", "Root");
        store.upsert_document(&root).unwrap();

        // Can't move into itself.
        let result = store.move_document("root", Some("root"), None);
        assert!(result.is_err());
    }

    #[test]
    fn test_hierarchy_list_root_documents() {
        let store = open_test_store();

        let root1 = make_doc("r1", "root1", "Root 1");
        let root2 = make_doc("r2", "root2", "Root 2");
        store.upsert_document(&root1).unwrap();
        store.upsert_document(&root2).unwrap();

        let child = make_child_doc("c1", "child1", "Child", "r1", "/r1/");
        store.upsert_document(&child).unwrap();

        let roots = store.list_root_documents(10).unwrap();
        assert_eq!(roots.len(), 2);

        let all = store.list_documents(10).unwrap();
        assert_eq!(all.len(), 3);
    }

    #[test]
    fn test_list_documents_namespace_scoped() {
        // #1268: list_documents_ns must scope to the requested namespace;
        // NULL-namespace docs are only visible in the global view.
        let store = open_test_store();

        let mut a = make_doc("doc-a", "ns-a-doc", "Doc A");
        a.namespace = Some("alpha".to_string());
        store.upsert_document(&a).unwrap();

        let mut b = make_doc("doc-b", "ns-b-doc", "Doc B");
        b.namespace = Some("beta".to_string());
        store.upsert_document(&b).unwrap();

        let unscoped = make_doc("doc-u", "no-ns-doc", "Doc U");
        store.upsert_document(&unscoped).unwrap();

        // Scoped views return only exact namespace matches.
        let alpha = store.list_documents_ns(Some("alpha"), 10).unwrap();
        assert_eq!(alpha.len(), 1);
        assert_eq!(alpha[0].id, "doc-a");

        let beta = store.list_documents_ns(Some("beta"), 10).unwrap();
        assert_eq!(beta.len(), 1);
        assert_eq!(beta[0].id, "doc-b");

        let missing = store.list_documents_ns(Some("gamma"), 10).unwrap();
        assert!(missing.is_empty());

        // Global view keeps legacy behavior (all docs, incl. NULL namespace).
        let all = store.list_documents_ns(None, 10).unwrap();
        assert_eq!(all.len(), 3);

        // Legacy wrapper delegates to the global view.
        let legacy = store.list_documents(10).unwrap();
        assert_eq!(legacy.len(), 3);
    }
}
