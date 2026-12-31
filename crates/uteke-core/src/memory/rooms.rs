//! Room operations — collaborative memory spaces for multi-agent discussions.

use crate::Error;
use crate::memory::store::memory_columns_m;
use rusqlite::OptionalExtension;
use rusqlite::params;

/// A shared collaboration context identified by an external ID.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Room {
    pub id: String,
    pub title: Option<String>,
    pub namespace: String,
    pub created_at: String,
    pub updated_at: String,
    /// Free-text description (schema v19, #1202). `None` = not set.
    pub description: Option<String>,
}

/// Statistics about a room.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RoomStats {
    pub room_id: String,
    pub title: Option<String>,
    pub memory_count: usize,
    pub participant_count: usize,
    pub participants: Vec<String>,
    pub created_at: String,
    pub last_activity: Option<String>,
}

/// Room summary result — topic clusters and discussion overview.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RoomSummary {
    pub room_id: String,
    pub title: Option<String>,
    pub total_memories: usize,
    pub participants: Vec<String>,
    pub time_range: TimeRange,
    pub clusters: Vec<TopicCluster>,
    pub top_tags: Vec<crate::memory::types::TagInfo>,
    pub recent_decisions: Vec<String>,
    pub pinned_highlights: Vec<String>,
    /// Document slugs linked to this room via the room_documents junction table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub referenced_documents: Option<Vec<String>>,
    /// Semantic segments (embedding-distance boundaries, #1088).
    /// Computed on demand; absent when the room has no embeddings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segments: Option<Vec<crate::rooms_segments::Segment>>,
}

/// Time range of memories in a room.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TimeRange {
    pub earliest: String,
    pub latest: String,
}

/// A topic cluster derived from tag co-occurrence.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TopicCluster {
    pub topic: String,
    pub memory_count: usize,
    pub top_memories: Vec<String>,
    pub tags: Vec<String>,
    pub participants: Vec<String>,
    pub score: f32,
}

/// A structured document generated from a room's memories.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RoomDocument {
    pub room_id: String,
    pub title: Option<String>,
    pub generated_at: String,
    pub sections: Vec<DocumentSection>,
}

/// A section within a room document, grouping entries by memory type.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DocumentSection {
    pub heading: String,
    pub icon: String,
    pub entries: Vec<DocumentEntry>,
}

/// A single entry within a document section.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DocumentEntry {
    pub content: String,
    pub author: String,
    pub tags: Vec<String>,
    pub created_at: String,
}

/// A memory linked to a room with author attribution.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RoomMemory {
    pub memory_id: String,
    pub room_id: String,
    pub author: String,
    pub role: String,
    pub joined_at: String,
}

impl super::Store {
    /// Get author mapping for all memories in a room.
    ///
    /// Returns a HashMap from memory_id → author string.
    /// Used by recall_room to enrich output with author info (#624)
    /// and by room_summary/document for participant tracking.
    fn get_room_author_map(
        &self,
        room_id: &str,
    ) -> Result<std::collections::HashMap<String, String>, Error> {
        let mut author_map: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        let mut stmt = self
            .conn
            .prepare("SELECT memory_id, author FROM room_memories WHERE room_id = ?1")
            .map_err(|e| Error::db("room author map", e))?;
        let rows: Vec<(String, String)> = stmt
            .query_map(params![room_id], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|e| Error::db("room author map", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| Error::db("room author map", e))?;
        for (mid, author) in rows {
            author_map.insert(mid, author);
        }
        Ok(author_map)
    }

    /// Create a new room. Returns error if room already exists.
    pub fn create_room(
        &self,
        room_id: &str,
        title: Option<&str>,
        namespace: &str,
    ) -> Result<(), Error> {
        if let Some(target) = self.alias_target(room_id)? {
            return Err(Error::Validation(format!(
                "Room id is an alias of {target}: {room_id}"
            )));
        }
        let now = chrono::Utc::now().to_rfc3339();
        self.conn
            .execute(
                "INSERT INTO rooms (id, title, namespace, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![room_id, title, namespace, now, now],
            )
            .map_err(|e| {
                if e.to_string().contains("UNIQUE constraint") {
                    Error::db_msg(format!("Room already exists: {room_id}"))
                } else {
                    Error::db("create room", e)
                }
            })?;
        Ok(())
    }

    /// The room an alias points to, or `None` when `id` is not an alias (#1714).
    fn alias_target(&self, id: &str) -> Result<Option<String>, Error> {
        self.conn
            .query_row(
                "SELECT room_id FROM room_aliases WHERE alias_id = ?1",
                params![id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|e| Error::db("room alias lookup", e))
    }

    /// Resolve a room id to its canonical id (#1714): an alias gives the room
    /// it points to, every other id comes back unchanged (a missing room then
    /// fails or returns `None` in the caller, as before). An alias never
    /// equals a room id, so resolving twice is harmless.
    pub fn canonical_room(&self, id: &str) -> Result<String, Error> {
        Ok(self.alias_target(id)?.unwrap_or_else(|| id.to_string()))
    }

    /// Get a room by ID.
    pub fn get_room(&self, room_id: &str) -> Result<Option<Room>, Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        self.conn
            .query_row(
                "SELECT id, title, namespace, created_at, updated_at, description \
                 FROM rooms WHERE id = ?1",
                params![room_id],
                |row| {
                    Ok(Room {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        namespace: row.get(2)?,
                        created_at: row.get(3)?,
                        updated_at: row.get(4)?,
                        description: row.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(|e| Error::db("get room", e))
    }

    /// List rooms, optionally filtered by namespace.
    pub fn list_rooms(&self, namespace: Option<&str>) -> Result<Vec<Room>, Error> {
        // Rooms are cross-namespace collaboration spaces (#392).
        // By default, list ALL rooms across all namespaces.
        // When a namespace is provided, filter to rooms whose namespace
        // column matches. No JOIN needed — the namespace column lives
        // on the rooms table itself (#545).
        let sql = match namespace {
            Some(_) => {
                "SELECT id, title, namespace, created_at, updated_at, description \
                 FROM rooms \
                 WHERE namespace = ?1 \
                 ORDER BY updated_at DESC"
            }
            None => {
                "SELECT id, title, namespace, created_at, updated_at, description \
                 FROM rooms \
                 ORDER BY updated_at DESC"
            }
        };

        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| Error::db("list rooms", e))?;

        let rows = match namespace {
            Some(ns) => stmt
                .query_map(params![ns], |row| {
                    Ok(Room {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        namespace: row.get(2)?,
                        created_at: row.get(3)?,
                        updated_at: row.get(4)?,
                        description: row.get(5)?,
                    })
                })
                .map_err(|e| Error::db("list rooms", e))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| Error::db("list rooms", e))?,
            None => stmt
                .query_map([], |row| {
                    Ok(Room {
                        id: row.get(0)?,
                        title: row.get(1)?,
                        namespace: row.get(2)?,
                        created_at: row.get(3)?,
                        updated_at: row.get(4)?,
                        description: row.get(5)?,
                    })
                })
                .map_err(|e| Error::db("list rooms", e))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| Error::db("list rooms", e))?,
        };

        Ok(rows)
    }

    /// Rename a room: update the registry row and every reference in
    /// `room_memories` / `room_documents` in ONE transaction (#1202).
    ///
    /// The FK on `room_memories.room_id` is `ON DELETE CASCADE` only (no
    /// `ON UPDATE`), so a plain `UPDATE rooms SET id` would either fail or
    /// orphan members — all three tables are rewritten together instead.
    /// Author/role/joined_at metadata on links is preserved untouched.
    ///
    /// Returns the renamed `Room`. Errors when the room does not exist or
    /// the target ID is already taken.
    pub fn rename_room(&self, old_id: &str, new_id: &str) -> Result<Room, Error> {
        // The source may be an alias of the room: the room it points to is
        // the one renamed (#1714).
        let old_id = self.canonical_room(old_id)?;
        let old_id = old_id.as_str();
        if old_id == new_id {
            return Err(Error::Validation(
                "Rename source and target room IDs are identical".to_string(),
            ));
        }
        let exists = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM rooms WHERE id = ?1)",
                params![old_id],
                |row| row.get::<_, bool>(0),
            )
            .map_err(|e| Error::db("rename room: check source", e))?;
        if !exists {
            return Err(Error::not_found(format!("Room not found: {old_id}")));
        }
        let taken = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM rooms WHERE id = ?1)",
                params![new_id],
                |row| row.get::<_, bool>(0),
            )
            .map_err(|e| Error::db("rename room: check target", e))?;
        if taken {
            return Err(Error::Validation(format!("Room already exists: {new_id}")));
        }
        // A target that is an alias of ANOTHER room would shadow it; an alias
        // of this same room is a former name and may be taken back.
        let reclaim = match self.alias_target(new_id)? {
            Some(other) if other != old_id => {
                return Err(Error::Validation(format!(
                    "Room id is an alias of {other}: {new_id}"
                )));
            }
            Some(_) => true,
            None => false,
        };

        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::db("rename room: begin tx", e))?;
        if reclaim {
            tx.execute(
                "DELETE FROM room_aliases WHERE alias_id = ?1",
                params![new_id],
            )
            .map_err(|e| Error::db("rename room: reclaim former name", e))?;
        }
        // FK-safe order: insert the new registry row FIRST, then repoint the
        // children, then drop the old row — every intermediate state keeps
        // every room_memories/room_documents/room_aliases FK satisfied (no ON
        // UPDATE CASCADE on these FKs).
        let now = chrono::Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO rooms (id, title, namespace, created_at, updated_at, description) \
             SELECT ?1, title, namespace, created_at, ?2, description FROM rooms WHERE id = ?3",
            params![new_id, now, old_id],
        )
        .map_err(|e| Error::db("rename room: insert new row", e))?;
        tx.execute(
            "UPDATE room_memories SET room_id = ?1 WHERE room_id = ?2",
            params![new_id, old_id],
        )
        .map_err(|e| Error::db("rename room: move members", e))?;
        tx.execute(
            "UPDATE room_documents SET room_id = ?1 WHERE room_id = ?2",
            params![new_id, old_id],
        )
        .map_err(|e| Error::db("rename room: move document links", e))?;
        // Earlier names of this room follow it (A -> B, then B -> C: A and B
        // both resolve to C), and the name it leaves becomes an alias.
        tx.execute(
            "UPDATE room_aliases SET room_id = ?1 WHERE room_id = ?2",
            params![new_id, old_id],
        )
        .map_err(|e| Error::db("rename room: repoint aliases", e))?;
        tx.execute("DELETE FROM rooms WHERE id = ?1", params![old_id])
            .map_err(|e| Error::db("rename room: remove old row", e))?;
        tx.execute(
            "INSERT INTO room_aliases (alias_id, room_id, created_at) VALUES (?1, ?2, ?3)",
            params![old_id, new_id, now],
        )
        .map_err(|e| Error::db("rename room: record alias", e))?;
        tx.commit()
            .map_err(|e| Error::db("rename room: commit", e))?;

        Ok(self
            .get_room(new_id)?
            .expect("room row must exist after rename"))
    }

    /// Update a room's title and/or description (#1202). `None` fields are
    /// left unchanged; the room row itself is never recreated, so members,
    /// documents, and timestamps of linked rows stay valid.
    ///
    /// Returns the updated `Room`, or `None` when the room does not exist.
    pub fn update_room(
        &self,
        room_id: &str,
        title: Option<&str>,
        description: Option<&str>,
    ) -> Result<Option<Room>, Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        let room = match self.get_room(room_id)? {
            Some(r) => r,
            None => return Ok(None),
        };
        let now = chrono::Utc::now().to_rfc3339();
        let new_title = title.or(room.title.as_deref());
        let new_description = description.or(room.description.as_deref());
        self.conn
            .execute(
                "UPDATE rooms SET title = ?1, description = ?2, updated_at = ?3 WHERE id = ?4",
                params![new_title, new_description, now, room_id],
            )
            .map_err(|e| Error::db("update room", e))?;
        self.get_room(room_id)
    }

    /// Move a memory from one room to another (#1202).
    ///
    /// Rooms are many-to-many (`room_memories` PK `(room_id, memory_id)`), so
    /// the move removes the `from` link and inserts the `to` link in ONE
    /// transaction, preserving the link's `author`/`role`/`joined_at`
    /// provenance. `to` must differ from `from`; the target room must exist.
    ///
    /// Returns the number of links moved: `Ok(0)` when the memory has no link
    /// in `from` (or `from` does not exist), `Ok(1)` on success.
    pub fn move_memory_to_room(
        &self,
        memory_id: &str,
        from_room: &str,
        to_room: &str,
    ) -> Result<usize, Error> {
        let from_room = self.canonical_room(from_room)?;
        let from_room = from_room.as_str();
        let to_room = self.canonical_room(to_room)?;
        let to_room = to_room.as_str();
        if from_room == to_room {
            return Err(Error::Validation(
                "Move source and target rooms are identical".to_string(),
            ));
        }
        let target_exists = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM rooms WHERE id = ?1)",
                params![to_room],
                |row| row.get::<_, bool>(0),
            )
            .map_err(|e| Error::db("move memory to room: check target", e))?;
        if !target_exists {
            return Err(Error::not_found(format!("Room not found: {to_room}")));
        }

        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::db("move memory to room: begin tx", e))?;
        // Read the link's provenance BEFORE removing it — membership history
        // (author/role/joined_at) moves with the link.
        let link: Option<(String, String, String)> = tx
            .query_row(
                "SELECT author, role, joined_at FROM room_memories \
                 WHERE room_id = ?1 AND memory_id = ?2",
                params![from_room, memory_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(|e| Error::db("move memory to room: read link", e))?;
        let (author, role, joined_at) = match link {
            Some(l) => l,
            // Nothing linked in `from` — leave the store untouched (the tx
            // is dropped uncommitted, which rolls back cleanly).
            None => return Ok(0),
        };
        tx.execute(
            "DELETE FROM room_memories WHERE room_id = ?1 AND memory_id = ?2",
            params![from_room, memory_id],
        )
        .map_err(|e| Error::db("move memory to room: unlink source", e))?;
        tx.execute(
            "INSERT OR IGNORE INTO room_memories (room_id, memory_id, author, role, joined_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![to_room, memory_id, author, role, joined_at],
        )
        .map_err(|e| Error::db("move memory to room: link target", e))?;
        tx.execute(
            "UPDATE rooms SET updated_at = ?1 WHERE id IN (?2, ?3)",
            params![chrono::Utc::now().to_rfc3339(), from_room, to_room],
        )
        .map_err(|e| Error::db("move memory to room: timestamps", e))?;
        tx.commit()
            .map_err(|e| Error::db("move memory to room: commit", e))?;
        Ok(1)
    }

    /// Make `memory_id` live in exactly one room (#1854): every room link it
    /// has is replaced by one link to `to_room`, in ONE transaction.
    ///
    /// The link keeps the `author`/`role`/`joined_at` of the memory's oldest
    /// link. `Ok(false)` when the memory has no room link, or is already in
    /// `to_room` only: nothing is written. `NotFound` when the target room does
    /// not exist.
    pub fn move_memory_to_room_exclusive(
        &self,
        memory_id: &str,
        to_room: &str,
    ) -> Result<bool, Error> {
        let to_room = self.canonical_room(to_room)?;
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| Error::db("move memory to one room: begin tx", e))?;
        let target_exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM rooms WHERE id = ?1)",
                params![to_room],
                |row| row.get(0),
            )
            .map_err(|e| Error::db("move memory to one room: check target", e))?;
        if !target_exists {
            return Err(Error::not_found(format!("Room not found: {to_room}")));
        }
        let links: Vec<(String, String, String, String)> = tx
            .prepare(
                "SELECT room_id, author, role, joined_at FROM room_memories \
                 WHERE memory_id = ?1 ORDER BY joined_at, room_id",
            )
            .and_then(|mut stmt| {
                stmt.query_map(params![memory_id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })?
                .collect()
            })
            .map_err(|e| Error::db("move memory to one room: read links", e))?;
        let Some((first_room, author, role, joined_at)) = links.first() else {
            return Ok(false);
        };
        if links.len() == 1 && *first_room == to_room {
            return Ok(false);
        }
        tx.execute(
            "DELETE FROM room_memories WHERE memory_id = ?1",
            params![memory_id],
        )
        .map_err(|e| Error::db("move memory to one room: unlink", e))?;
        tx.execute(
            "INSERT INTO room_memories (room_id, memory_id, author, role, joined_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![to_room, memory_id, author, role, joined_at],
        )
        .map_err(|e| Error::db("move memory to one room: link target", e))?;
        let now = chrono::Utc::now().to_rfc3339();
        let rooms = links.iter().map(|l| l.0.as_str()).chain([to_room.as_str()]);
        for room in rooms {
            tx.execute(
                "UPDATE rooms SET updated_at = ?1 WHERE id = ?2",
                params![now, room],
            )
            .map_err(|e| Error::db("move memory to one room: timestamps", e))?;
        }
        tx.commit()
            .map_err(|e| Error::db("move memory to one room: commit", e))?;
        Ok(true)
    }

    /// Get statistics about a room.
    ///
    /// Only counts active (non-deprecated) memories — matches the behavior of
    /// `recall_room` and `room_summary` which also filter `deprecated = 0` (#784).
    pub fn room_stats(&self, room_id: &str) -> Result<Option<RoomStats>, Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        let room = match self.get_room(room_id)? {
            Some(r) => r,
            None => return Ok(None),
        };

        let memory_count: usize =
            self.conn
                .query_row(
                    "SELECT COUNT(DISTINCT rm.memory_id) FROM room_memories rm \
                     INNER JOIN memories m ON rm.memory_id = m.id \
                     WHERE rm.room_id = ?1 AND m.deprecated = 0",
                    params![room_id],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|e| Error::db("room memory count", e))? as usize;

        // Get distinct authors as participants (only for active memories)
        let mut stmt = self
            .conn
            .prepare(
                "SELECT DISTINCT rm.author FROM room_memories rm \
                 INNER JOIN memories m ON rm.memory_id = m.id \
                 WHERE rm.room_id = ?1 AND m.deprecated = 0 ORDER BY rm.author",
            )
            .map_err(|e| Error::db("room participants", e))?;
        let participants: Vec<String> = stmt
            .query_map(params![room_id], |row| row.get(0))
            .map_err(|e| Error::db("room participants", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| Error::db("room participants", e))?;

        let last_activity: Option<String> = self
            .conn
            .query_row(
                "SELECT MAX(rm.joined_at) FROM room_memories rm \
                 INNER JOIN memories m ON rm.memory_id = m.id \
                 WHERE rm.room_id = ?1 AND m.deprecated = 0",
                params![room_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| Error::db("room last activity", e))?
            .flatten();

        Ok(Some(RoomStats {
            room_id: room.id,
            title: room.title,
            memory_count,
            participant_count: participants.len(),
            participants,
            created_at: room.created_at,
            last_activity,
        }))
    }

    /// Link a memory to a room with author attribution.
    pub fn link_memory_to_room(
        &self,
        room_id: &str,
        memory_id: &str,
        author: &str,
        role: &str,
    ) -> Result<(), Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        let now = chrono::Utc::now().to_rfc3339();
        self.conn
            .execute(
                "INSERT OR IGNORE INTO room_memories (room_id, memory_id, author, role, joined_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![room_id, memory_id, author, role, now],
            )
            .map_err(|e| Error::db("link memory to room", e))?;

        // Update room's updated_at timestamp
        self.conn
            .execute(
                "UPDATE rooms SET updated_at = ?1 WHERE id = ?2",
                params![now, room_id],
            )
            .map_err(|e| Error::db("update room timestamp", e))?;

        Ok(())
    }

    /// Every room each memory belongs to, as `memory_id -> room ids` (sorted).
    /// Memories in no room are absent (#1588).
    pub fn room_ids_by_memory(
        &self,
    ) -> Result<std::collections::HashMap<String, Vec<String>>, Error> {
        let mut stmt = self
            .conn
            .prepare("SELECT memory_id, room_id FROM room_memories ORDER BY room_id")
            .map_err(|e| Error::db("prepare room ids by memory", e))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(|e| Error::db("query room ids by memory", e))?;
        let mut map: std::collections::HashMap<String, Vec<String>> = Default::default();
        for row in rows {
            let (memory, room) = row.map_err(|e| Error::db("read room ids by memory", e))?;
            map.entry(memory).or_default().push(room);
        }
        Ok(map)
    }

    /// The rooms of the given memories, as `memory_id -> rooms` (#1703).
    ///
    /// Only the ids asked for are looked up (the recall path must not read the
    /// whole `room_memories` table, unlike [`Self::room_ids_by_memory`]). Each
    /// list is sorted by room id; `room_name` is the room title, or the id when
    /// the title is unset or blank. Memories in no room are absent.
    pub fn room_refs_for_memories(
        &self,
        memory_ids: &[&str],
    ) -> Result<std::collections::HashMap<String, Vec<super::types::RoomRef>>, Error> {
        // Stay well under SQLite's bound-variable limit.
        const CHUNK: usize = 400;
        let mut map: std::collections::HashMap<String, Vec<super::types::RoomRef>> =
            Default::default();
        for chunk in memory_ids.chunks(CHUNK) {
            let marks = vec!["?"; chunk.len()].join(",");
            let sql = format!(
                "SELECT rm.memory_id, r.id, COALESCE(NULLIF(TRIM(r.title), ''), r.id) \
                 FROM room_memories rm JOIN rooms r ON r.id = rm.room_id \
                 WHERE rm.memory_id IN ({marks}) \
                 ORDER BY rm.memory_id, r.id"
            );
            let mut stmt = self
                .conn
                .prepare(&sql)
                .map_err(|e| Error::db("prepare room refs for memories", e))?;
            let rows = stmt
                .query_map(rusqlite::params_from_iter(chunk.iter()), |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })
                .map_err(|e| Error::db("query room refs for memories", e))?;
            for row in rows {
                let (memory, room_id, room_name) =
                    row.map_err(|e| Error::db("read room refs for memories", e))?;
                map.entry(memory)
                    .or_default()
                    .push(super::types::RoomRef { room_id, room_name });
            }
        }
        Ok(map)
    }

    /// Add an EXISTING memory to a room without copying it (#1589).
    ///
    /// Both must exist (`NotFound` otherwise). Idempotent: a memory already in
    /// the room is left as it is, with its original author, role and
    /// `joined_at`. Returns whether a new link was made.
    pub fn add_memory_to_room(
        &self,
        memory_id: &str,
        room_id: &str,
        author: &str,
    ) -> Result<bool, Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        let exists = |sql: &str, id: &str| -> Result<bool, Error> {
            self.conn
                .query_row(sql, params![id], |row| row.get::<_, bool>(0))
                .map_err(|e| Error::db("link memory to room: existence check", e))
        };
        if !exists("SELECT EXISTS(SELECT 1 FROM rooms WHERE id = ?1)", room_id)? {
            return Err(Error::not_found(format!("Room not found: {room_id}")));
        }
        if !exists(
            "SELECT EXISTS(SELECT 1 FROM memories WHERE id = ?1)",
            memory_id,
        )? {
            return Err(Error::not_found(format!("Memory not found: {memory_id}")));
        }
        let now = chrono::Utc::now().to_rfc3339();
        let added = self
            .conn
            .execute(
                "INSERT OR IGNORE INTO room_memories (room_id, memory_id, author, role, joined_at) \
                 VALUES (?1, ?2, ?3, 'participant', ?4)",
                params![room_id, memory_id, author, now],
            )
            .map_err(|e| Error::db("link memory to room", e))?;
        if added > 0 {
            self.conn
                .execute(
                    "UPDATE rooms SET updated_at = ?1 WHERE id = ?2",
                    params![now, room_id],
                )
                .map_err(|e| Error::db("update room timestamp", e))?;
        }
        Ok(added > 0)
    }

    /// The memories linked to a room that may have existed at
    /// `point_in_time` (#1598): live ones and those deprecated after it
    /// (`deprecated_at` unset counts as after), oldest link first. The
    /// validity bounds are checked by the caller (`memory_existed_at`).
    pub fn room_memories_at_time(
        &self,
        room_id: &str,
        author: Option<&str>,
        point_in_time: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<crate::memory::types::Memory>, Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        let pit = point_in_time.to_rfc3339();
        let mut stmt = self
            .conn
            .prepare(concat!(
                "SELECT ",
                memory_columns_m!(),
                " \
                 FROM memories m \
                 INNER JOIN room_memories rm ON m.id = rm.memory_id \
                 WHERE rm.room_id = ?1 \
                   AND (?2 IS NULL OR rm.author = ?2) \
                   AND m.created_at <= ?3 \
                   AND (m.deprecated = 0 OR m.deprecated_at IS NULL OR m.deprecated_at > ?3) \
                 ORDER BY rm.joined_at ASC"
            ))
            .map_err(|e| Error::db("prepare room_memories_at_time", e))?;
        use super::store::row_to_memory;
        stmt.query_map(params![room_id, author, pit], row_to_memory)
            .map_err(|e| Error::db("query room_memories_at_time", e))?
            .collect::<Result<_, _>>()
            .map_err(|e| Error::db("read room_memories_at_time", e))
    }

    /// Compatibility wrapper: old signature without a namespace filter.
    /// Delegates to `recall_room_scoped` with `namespace = None`.
    pub fn recall_room(
        &self,
        room_id: &str,
        author: Option<&str>,
        limit: usize,
    ) -> Result<Vec<crate::memory::types::Memory>, Error> {
        self.recall_room_scoped(room_id, author, None, limit)
    }

    /// Recall all memories linked to a room, sorted by time.
    /// Cross-namespace by default: returns memories from ALL namespaces that
    /// contributed to the room. When `namespace` is Some, restrict to that
    /// namespace (#1288).
    /// Only returns active (non-deprecated) memories (#784).
    pub fn recall_room_scoped(
        &self,
        room_id: &str,
        author: Option<&str>,
        namespace: Option<&str>,
        limit: usize,
    ) -> Result<Vec<crate::memory::types::Memory>, Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        // limit=0 means "return all" — omit LIMIT clause (#623).
        let no_limit = limit == 0;
        // Dynamic WHERE, but every literal fragment stays in the SQL text and
        // all values are bound below — no string interpolation of inputs.
        let mut conditions: Vec<&str> = vec!["rm.room_id = ?"];
        if author.is_some() {
            conditions.push("rm.author = ?");
        }
        if namespace.is_some() {
            conditions.push("m.namespace = ?");
        }
        conditions.push("m.deprecated = 0");
        let sql = format!(
            concat!(
                "SELECT ",
                memory_columns_m!(),
                " \
             FROM memories m \
             INNER JOIN room_memories rm ON m.id = rm.memory_id \
             WHERE {} \
             ORDER BY rm.joined_at ASC{}"
            ),
            conditions.join(" AND "),
            if no_limit { "" } else { " LIMIT ?" },
        );

        let mut params_vec: Vec<Box<dyn rusqlite::types::ToSql>> =
            vec![Box::new(room_id.to_string())];
        if let Some(a) = author {
            params_vec.push(Box::new(a.to_string()));
        }
        if let Some(ns) = namespace {
            params_vec.push(Box::new(ns.to_string()));
        }
        if !no_limit {
            params_vec.push(Box::new(limit as i64));
        }
        let param_refs: Vec<&dyn rusqlite::types::ToSql> =
            params_vec.iter().map(|p| p.as_ref()).collect();

        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| Error::db("recall room", e))?;

        use super::store::row_to_memory;

        let memories = stmt
            .query_map(rusqlite::params_from_iter(param_refs), row_to_memory)
            .map_err(|e| Error::db("recall room", e))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| Error::db("recall room", e))?;

        // Enrich memories with author from room_memories (#624).
        // Author is stored in room_memories, not in the memories table.
        // Inject into metadata so JSON consumers can see who wrote each memory.
        if !memories.is_empty() {
            let author_map = self.get_room_author_map(room_id)?;
            let mut enriched = memories;
            for m in &mut enriched {
                if let Some(author) = author_map.get(&m.id) {
                    if m.metadata.is_null() {
                        m.metadata = serde_json::json!({"author": author});
                    } else if let Some(obj) = m.metadata.as_object_mut() {
                        obj.insert(
                            "author".to_string(),
                            serde_json::Value::String(author.clone()),
                        );
                    }
                }
            }
            Ok(enriched)
        } else {
            Ok(memories)
        }
    }

    /// Get memory IDs linked to a room.
    /// Returns just the IDs — much cheaper than full recall when only
    /// filtering is needed.
    /// Only returns IDs of active (non-deprecated) memories (#784).
    pub fn get_room_memory_ids(
        &self,
        room_id: &str,
        author: Option<&str>,
    ) -> Result<Vec<String>, Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        let sql = match author {
            Some(_) => {
                "SELECT rm.memory_id FROM room_memories rm \
                          INNER JOIN memories m ON rm.memory_id = m.id \
                          WHERE rm.room_id = ?1 AND rm.author = ?2 AND m.deprecated = 0"
            }
            None => {
                "SELECT rm.memory_id FROM room_memories rm \
                     INNER JOIN memories m ON rm.memory_id = m.id \
                     WHERE rm.room_id = ?1 AND m.deprecated = 0"
            }
        };

        let mut stmt = self
            .conn
            .prepare(sql)
            .map_err(|e| Error::db("get room memory ids", e))?;

        let ids: Vec<String> = match author {
            Some(a) => stmt
                .query_map(params![room_id, a], |row| row.get(0))
                .map_err(|e| Error::db("get room memory ids", e))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| Error::db("get room memory ids", e))?,
            None => stmt
                .query_map(params![room_id], |row| row.get(0))
                .map_err(|e| Error::db("get room memory ids", e))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| Error::db("get room memory ids", e))?,
        };

        Ok(ids)
    }

    /// Generate a room summary with LLM-free topic clustering.
    pub fn room_summary(&self, room_id: &str) -> Result<Option<RoomSummary>, Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        let room = match self.get_room(room_id)? {
            Some(r) => r,
            None => return Ok(None),
        };

        // Get ALL room memories (no limit)
        let memories = self.recall_room(room_id, None, i32::MAX as usize)?;

        if memories.is_empty() {
            return Ok(Some(RoomSummary {
                room_id: room.id,
                title: room.title,
                total_memories: 0,
                participants: vec![],
                time_range: TimeRange {
                    earliest: String::new(),
                    latest: String::new(),
                },
                clusters: vec![],
                top_tags: vec![],
                recent_decisions: vec![],
                pinned_highlights: vec![],
                referenced_documents: None,
                segments: None,
            }));
        }

        // Get author mapping from room_memories
        let mut author_map: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT memory_id, author FROM room_memories WHERE room_id = ?1")
                .map_err(|e| Error::db("room summary authors", e))?;
            let rows: Vec<(String, String)> = stmt
                .query_map(params![room_id], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(|e| Error::db("room summary authors", e))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| Error::db("room summary authors", e))?;
            for (mid, author) in rows {
                author_map.insert(mid, author);
            }
        }

        // Collect participants
        let participants: Vec<String> = {
            let mut ps: Vec<String> = author_map.values().cloned().collect();
            ps.sort();
            ps.dedup();
            ps
        };

        // Time range
        let earliest = memories
            .iter()
            .map(|m| m.created_at.to_rfc3339())
            .min()
            .unwrap_or_default();
        let latest = memories
            .iter()
            .map(|m| m.created_at.to_rfc3339())
            .max()
            .unwrap_or_default();

        let fmt_time = |s: &str| -> String { s.get(..19).unwrap_or(s).to_string() };

        // Tag frequency
        let mut tag_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for m in &memories {
            for tag in &m.tags {
                *tag_counts.entry(tag.clone()).or_insert(0) += 1;
            }
        }

        // Top tags (top 10)
        let mut tag_count_vec: Vec<(String, usize)> =
            tag_counts.iter().map(|(k, &v)| (k.clone(), v)).collect();
        tag_count_vec.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let top_tags: Vec<crate::memory::types::TagInfo> = tag_count_vec
            .iter()
            .take(10)
            .map(|(name, count)| crate::memory::types::TagInfo {
                name: name.clone(),
                count: *count,
            })
            .collect();

        // Build clusters from tag co-occurrence
        let mut tag_groups: std::collections::HashMap<String, Vec<&crate::memory::types::Memory>> =
            std::collections::HashMap::new();
        for m in &memories {
            for tag in &m.tags {
                tag_groups.entry(tag.clone()).or_default().push(m);
            }
        }

        // Convert to TopicClusters
        let mut clusters: Vec<TopicCluster> = tag_groups
            .iter()
            .map(|(tag, mems)| {
                let mem_count = mems.len();
                // Top 3 memories by importance (fallback recency)
                let mut sorted = mems.clone();
                sorted.sort_by(|a, b| {
                    b.importance
                        .partial_cmp(&a.importance)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| b.created_at.cmp(&a.created_at))
                });
                let top_memories: Vec<String> = sorted
                    .iter()
                    .take(3)
                    .map(|m| {
                        let content = m.content.clone();
                        // Use char count, not byte index, to avoid panic on multi-byte Unicode
                        if content.chars().count() > 100 {
                            let truncated: String = content.chars().take(97).collect();
                            format!("{}...", truncated)
                        } else {
                            content
                        }
                    })
                    .collect();

                // Cluster tags: collect all tags from cluster memories, sort by frequency
                let mut cluster_tags: std::collections::HashMap<String, usize> =
                    std::collections::HashMap::new();
                for m in mems {
                    for t in &m.tags {
                        *cluster_tags.entry(t.clone()).or_insert(0) += 1;
                    }
                }
                let mut cluster_tag_filtered: Vec<(&String, &usize)> =
                    cluster_tags.iter().filter(|(t, _)| *t != tag).collect();
                cluster_tag_filtered.sort_by(|a, b| b.1.cmp(a.1));
                let mut cluster_tag_vec: Vec<String> = cluster_tag_filtered
                    .into_iter()
                    .take(5)
                    .map(|(t, _)| t.clone())
                    .collect();
                cluster_tag_vec.insert(0, tag.clone());

                // Cluster participants
                let mut cluster_parts: Vec<String> = mems
                    .iter()
                    .filter_map(|m| author_map.get(&m.id).cloned())
                    .collect();
                cluster_parts.sort();
                cluster_parts.dedup();

                // Average importance score
                let score =
                    mems.iter().map(|m| m.importance as f32).sum::<f32>() / mems.len() as f32;

                TopicCluster {
                    topic: tag.clone(),
                    memory_count: mem_count,
                    top_memories,
                    tags: cluster_tag_vec,
                    participants: cluster_parts,
                    score,
                }
            })
            .collect();

        // Sort clusters by memory count descending
        clusters.sort_by(|a, b| {
            b.memory_count
                .cmp(&a.memory_count)
                .then_with(|| a.topic.cmp(&b.topic))
        });

        // Merge small clusters (< 2 memories) into "Other"
        let (small, big): (Vec<_>, Vec<_>) = clusters.into_iter().partition(|c| c.memory_count < 2);
        let mut final_clusters = big;
        if !small.is_empty() {
            let total_small: usize = small.iter().map(|c| c.memory_count).sum();
            let all_previews: Vec<String> = small
                .iter()
                .flat_map(|c| c.top_memories.iter())
                .take(3)
                .cloned()
                .collect();
            let mut all_tags: Vec<String> = small
                .iter()
                .flat_map(|c| c.tags.iter())
                .take(5)
                .cloned()
                .collect();
            all_tags.sort();
            all_tags.dedup();
            let mut all_parts: Vec<String> = small
                .iter()
                .flat_map(|c| c.participants.iter())
                .cloned()
                .collect();
            all_parts.sort();
            all_parts.dedup();
            let score: f32 = small
                .iter()
                .map(|c| c.score * c.memory_count as f32)
                .sum::<f32>()
                / total_small.max(1) as f32;

            final_clusters.push(TopicCluster {
                topic: "Other".to_string(),
                memory_count: total_small,
                top_memories: all_previews,
                tags: all_tags,
                participants: all_parts,
                score,
            });
        }

        // Recent decisions: memory_type == "decision", sorted by created_at desc, top 5
        let mut decisions: Vec<&crate::memory::types::Memory> = memories
            .iter()
            .filter(|m| m.memory_type == "decision")
            .collect();
        decisions.sort_by_key(|b| std::cmp::Reverse(b.created_at));
        let recent_decisions: Vec<String> = decisions
            .iter()
            .take(5)
            .map(|m| {
                let content = m.content.clone();
                // Use char count, not byte index, to avoid panic on multi-byte Unicode
                if content.chars().count() > 120 {
                    let truncated: String = content.chars().take(117).collect();
                    format!("{}...", truncated)
                } else {
                    content
                }
            })
            .collect();

        // Pinned highlights
        let pinned: Vec<String> = memories
            .iter()
            .filter(|m| m.pinned)
            .take(5)
            .map(|m| {
                let content = m.content.clone();
                // Use char count, not byte index, to avoid panic on multi-byte Unicode
                if content.chars().count() > 120 {
                    let truncated: String = content.chars().take(117).collect();
                    format!("{}...", truncated)
                } else {
                    content
                }
            })
            .collect();

        Ok(Some(RoomSummary {
            room_id: room.id,
            title: room.title,
            total_memories: memories.len(),
            participants,
            time_range: TimeRange {
                earliest: fmt_time(&earliest),
                latest: fmt_time(&latest),
            },
            clusters: final_clusters,
            top_tags,
            recent_decisions,
            pinned_highlights: pinned,
            referenced_documents: None,
            segments: None,
        }))
    }

    /// Return a RoomSummary with referenced_documents populated from the junction table.
    pub fn room_summary_with_docs(&self, room_id: &str) -> Result<Option<RoomSummary>, Error> {
        let summary = match self.room_summary(room_id)? {
            Some(s) => s,
            None => return Ok(None),
        };
        let docs = self.room_list_documents(room_id)?;
        let mut enriched = summary;
        enriched.referenced_documents = if docs.is_empty() { None } else { Some(docs) };
        Ok(Some(enriched))
    }

    /// Delete a room (unlink-only).
    ///
    /// Removes the room row; the `room_memories` and `room_documents` links
    /// are removed by `ON DELETE CASCADE`. The linked memories and documents
    /// themselves are NOT deleted — they remain in their namespaces, now
    /// orphaned from any room.
    ///
    /// Returns the number of memory links that were removed.
    pub fn delete_room(&self, room_id: &str) -> Result<usize, Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        let memory_links = self
            .get_room_memory_ids(room_id, None)
            .map_err(|e| Error::db_msg(format!("failed to count room memories: {e}")))?
            .len();
        let rows = self
            .conn
            .execute("DELETE FROM rooms WHERE id = ?1", params![room_id])
            .map_err(|e| Error::db("delete room", e))?;
        if rows == 0 {
            return Err(Error::not_found(format!("Room not found: {room_id}")));
        }
        Ok(memory_links)
    }

    /// Generate a structured document from room memories, grouped by memory_type.
    ///
    /// Returns `None` if the room does not exist.
    /// Sections: pinned first, then grouped by type (decision, fact, procedure, preference, context).
    /// Empty sections are omitted.
    pub fn room_summary_document(&self, room_id: &str) -> Result<Option<RoomDocument>, Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        let room = match self.get_room(room_id)? {
            Some(r) => r,
            None => return Ok(None),
        };

        // Get room memories (cap at 10000 to bound query cost)
        let memories = self.recall_room(room_id, None, 10_000)?;

        // Get author mapping from room_memories
        let mut author_map: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT memory_id, author FROM room_memories WHERE room_id = ?1")
                .map_err(|e| Error::db("room document authors", e))?;
            let rows: Vec<(String, String)> = stmt
                .query_map(params![room_id], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(|e| Error::db("room document authors", e))?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| Error::db("room document authors", e))?;
            for (mid, author) in rows {
                author_map.insert(mid, author);
            }
        }

        let fmt_time = |s: &str| -> String { s.get(..19).unwrap_or(s).to_string() };

        let mut sections: Vec<DocumentSection> = Vec::new();

        // 1. Pinned section
        let pinned: Vec<&crate::memory::types::Memory> =
            memories.iter().filter(|m| m.pinned).collect();
        if !pinned.is_empty() {
            let mut entries: Vec<DocumentEntry> = pinned
                .into_iter()
                .map(|m| DocumentEntry {
                    content: m.content.clone(),
                    author: author_map.get(&m.id).cloned().unwrap_or_default(),
                    tags: m.tags.clone(),
                    created_at: fmt_time(&m.created_at.to_rfc3339()),
                })
                .collect();
            entries.sort_by(|a, b| b.created_at.cmp(&a.created_at));
            sections.push(DocumentSection {
                heading: "Pinned".to_string(),
                icon: "📌".to_string(),
                entries,
            });
        }

        // 2. Type-based sections
        struct TypeSection {
            key: &'static str,
            heading: &'static str,
            icon: &'static str,
        }
        // Known type sections — memories matching these keys get their own
        // dedicated section (#547: previously only 5 types were mapped,
        // causing note/insight/reference/event memories to vanish silently).
        let type_sections = [
            TypeSection {
                key: "decision",
                heading: "Decisions",
                icon: "📋",
            },
            TypeSection {
                key: "fact",
                heading: "Research & Facts",
                icon: "🔍",
            },
            TypeSection {
                key: "procedure",
                heading: "Procedures",
                icon: "⚙️",
            },
            TypeSection {
                key: "preference",
                heading: "Preferences",
                icon: "🎨",
            },
            TypeSection {
                key: "context",
                heading: "Context & Discussion",
                icon: "💬",
            },
            TypeSection {
                key: "insight",
                heading: "Insights",
                icon: "💡",
            },
            TypeSection {
                key: "reference",
                heading: "References",
                icon: "📎",
            },
            TypeSection {
                key: "event",
                heading: "Events",
                icon: "📅",
            },
        ];

        // Collect which memory IDs have been assigned to a typed section,
        // so we can put the remainder into a catch-all "Notes" section (#547).
        let mut assigned: std::collections::HashSet<String> = std::collections::HashSet::new();

        for ts in &type_sections {
            let mut matching: Vec<&crate::memory::types::Memory> = memories
                .iter()
                .filter(|m| m.memory_type == ts.key && !m.pinned)
                .collect();
            if matching.is_empty() {
                continue;
            }
            for m in &matching {
                assigned.insert(m.id.clone());
            }
            // Sort by importance desc, fallback recency
            matching.sort_by(|a, b| {
                b.importance
                    .partial_cmp(&a.importance)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| b.created_at.cmp(&a.created_at))
            });
            let entries: Vec<DocumentEntry> = matching
                .into_iter()
                .map(|m| DocumentEntry {
                    content: m.content.clone(),
                    author: author_map.get(&m.id).cloned().unwrap_or_default(),
                    tags: m.tags.clone(),
                    created_at: fmt_time(&m.created_at.to_rfc3339()),
                })
                .collect();
            sections.push(DocumentSection {
                heading: ts.heading.to_string(),
                icon: ts.icon.to_string(),
                entries,
            });
        }

        // Catch-all: any memory not yet assigned (e.g. "note" type, the
        // default fallback from MemoryType::infer_from_content) lands here.
        let unassigned: Vec<&crate::memory::types::Memory> = memories
            .iter()
            .filter(|m| !m.pinned && !assigned.contains(&m.id))
            .collect();
        if !unassigned.is_empty() {
            let entries: Vec<DocumentEntry> = unassigned
                .into_iter()
                .map(|m| DocumentEntry {
                    content: m.content.clone(),
                    author: author_map.get(&m.id).cloned().unwrap_or_default(),
                    tags: m.tags.clone(),
                    created_at: fmt_time(&m.created_at.to_rfc3339()),
                })
                .collect();
            sections.push(DocumentSection {
                heading: "Notes & General".to_string(),
                icon: "📝".to_string(),
                entries,
            });
        }

        Ok(Some(RoomDocument {
            room_id: room.id,
            title: room.title,
            generated_at: fmt_time(&chrono::Utc::now().to_rfc3339()),
            sections,
        }))
    }

    // ── Room ↔ Document junction table (v15, #689) ──────────────────────

    /// Link a document to a room. No-op if already linked.
    ///
    /// Validates that both `room_id` and `doc_slug` reference existing rows.
    /// The `room_documents` table enforces an FK on `room_id` (→ rooms) but
    /// has none on `doc_slug`, so both are checked here to return a clean
    /// `Validation` error (→ 400) rather than a dangling insert or a raw FK
    /// violation surfacing as a 500 (#698).
    pub fn room_add_document(&self, room_id: &str, doc_slug: &str) -> Result<(), Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        let room_exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM rooms WHERE id = ?1)",
                params![room_id],
                |row| row.get(0),
            )
            .map_err(|e| Error::db("room_add_document room check", e))?;
        if !room_exists {
            return Err(Error::validation(format!("Unknown room: {room_id}")));
        }

        let doc_exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM documents WHERE slug = ?1)",
                params![doc_slug],
                |row| row.get(0),
            )
            .map_err(|e| Error::db("room_add_document doc check", e))?;
        if !doc_exists {
            return Err(Error::validation(format!(
                "Unknown document slug: {doc_slug}"
            )));
        }

        let now = chrono::Utc::now().to_rfc3339();
        self.conn
            .execute(
                "INSERT OR IGNORE INTO room_documents (room_id, doc_slug, added_at) VALUES (?1, ?2, ?3)",
                params![room_id, doc_slug, now],
            )
            .map_err(|e| Error::db("room_add_document", e))?;
        Ok(())
    }

    /// Unlink a document from a room.
    pub fn room_remove_document(&self, room_id: &str, doc_slug: &str) -> Result<(), Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        self.conn
            .execute(
                "DELETE FROM room_documents WHERE room_id = ?1 AND doc_slug = ?2",
                params![room_id, doc_slug],
            )
            .map_err(|e| Error::db("room_remove_document", e))?;
        Ok(())
    }

    /// List document slugs linked to a room.
    pub fn room_list_documents(&self, room_id: &str) -> Result<Vec<String>, Error> {
        let room_id = self.canonical_room(room_id)?;
        let room_id = room_id.as_str();
        let mut stmt = self
            .conn
            .prepare("SELECT doc_slug FROM room_documents WHERE room_id = ?1 ORDER BY added_at")
            .map_err(|e| Error::db("room_list_documents", e))?;
        let rows = stmt
            .query_map(params![room_id], |r| r.get::<_, String>(0))
            .map_err(|e| Error::db("query room_list_documents", e))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    /// List room IDs that have a given document linked.
    pub fn document_list_rooms(&self, doc_slug: &str) -> Result<Vec<String>, Error> {
        let mut stmt = self
            .conn
            .prepare("SELECT room_id FROM room_documents WHERE doc_slug = ?1 ORDER BY added_at")
            .map_err(|e| Error::db("document_list_rooms", e))?;
        let rows = stmt
            .query_map(params![doc_slug], |r| r.get::<_, String>(0))
            .map_err(|e| Error::db("query document_list_rooms", e))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::super::Store;
    use crate::memory::documents::Document;
    use crate::memory::types::Memory;
    use chrono::Utc;

    fn make_test_memory(id: &str, content: &str, tags: &[&str]) -> Memory {
        Memory {
            id: id.to_string(),
            content: content.to_string(),
            embedding: vec![0.1; 768],
            tags: tags.iter().map(|t| t.to_string()).collect(),
            metadata: serde_json::json!({}),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            namespace: crate::memory::types::DEFAULT_NAMESPACE.to_string(),
            access_count: 0,
            recall_count: 0,
            last_accessed: None,
            deprecated: false,
            deprecated_at: None,
            valid_from: None,
            valid_until: None,
            memory_type: "fact".to_string(),
            importance: 0.5,
            pinned: false,
            content_type: "text".to_string(),
            slug: None,
            source: None,
            source_type: "user".to_string(),
            author_type: "agent".to_string(),
            author: None,
        }
    }

    fn make_test_memory_with_type(
        id: &str,
        content: &str,
        tags: &[&str],
        memory_type: &str,
    ) -> Memory {
        let mut m = make_test_memory(id, content, tags);
        m.memory_type = memory_type.to_string();
        m
    }

    fn make_test_document(slug: &str, title: &str) -> Document {
        Document {
            id: slug.to_string(),
            slug: slug.to_string(),
            title: title.to_string(),
            content: format!("# {}\nContent for {}", title, title),
            namespace: None,
            author: None,
            tags: vec![],
            metadata: serde_json::json!({}),
            version: 1,
            content_type: "markdown".to_string(),
            created_at: Utc::now().to_rfc3339(),
            updated_at: Utc::now().to_rfc3339(),
            parent_id: None,
            path: format!("/{}/", slug),
            depth: 0,
            sort_order: 0,
            has_children: false,
        }
    }

    // ── CRUD tests ─────────────────────────────────────────────

    #[test]
    fn create_room_success() {
        let store = Store::open(":memory:").unwrap();
        store
            .create_room("room-1", Some("Test Room"), "default")
            .unwrap();
        let room = store.get_room("room-1").unwrap().unwrap();
        assert_eq!(room.id, "room-1");
        assert_eq!(room.title, Some("Test Room".to_string()));
        assert_eq!(room.namespace, "default");
    }

    #[test]
    fn create_room_duplicate_errors() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("room-x", None, "default").unwrap();
        let result = store.create_room("room-x", None, "default");
        assert!(result.is_err());
        let err_msg = format!("{:?}", result.unwrap_err());
        assert!(err_msg.contains("Room already exists"), "error: {err_msg}");
    }

    #[test]
    fn get_room_found() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("room-g", Some("Found"), "ns1").unwrap();
        let room = store.get_room("room-g").unwrap().unwrap();
        assert_eq!(room.title, Some("Found".to_string()));
    }

    #[test]
    fn get_room_not_found() {
        let store = Store::open(":memory:").unwrap();
        let room = store.get_room("nonexistent").unwrap();
        assert!(room.is_none());
    }

    #[test]
    fn list_rooms_all() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("r1", Some("One"), "ns1").unwrap();
        store.create_room("r2", Some("Two"), "ns2").unwrap();
        store.create_room("r3", None, "ns1").unwrap();
        let rooms = store.list_rooms(None).unwrap();
        assert_eq!(rooms.len(), 3);
    }

    #[test]
    fn list_rooms_filtered_by_namespace() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("r1", Some("One"), "ns1").unwrap();
        store.create_room("r2", Some("Two"), "ns2").unwrap();
        store.create_room("r3", None, "ns1").unwrap();
        let rooms = store.list_rooms(Some("ns1")).unwrap();
        assert_eq!(rooms.len(), 2);
        for r in &rooms {
            assert_eq!(r.namespace, "ns1");
        }
    }

    #[test]
    fn delete_room_success() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("del-me", None, "default").unwrap();
        let unlinked = store.delete_room("del-me").unwrap();
        assert_eq!(unlinked, 0);
        assert!(store.get_room("del-me").unwrap().is_none());
    }

    #[test]
    fn delete_room_not_found_errors() {
        let store = Store::open(":memory:").unwrap();
        let result = store.delete_room("ghost");
        assert!(result.is_err());
        let err_msg = format!("{:?}", result.unwrap_err());
        assert!(err_msg.contains("Room not found"), "error: {err_msg}");
    }

    #[test]
    fn delete_room_cascades_room_memories() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("cascade-room", None, "default").unwrap();
        let m = make_test_memory("mem-1", "hello", &["tag"]);
        store.insert(&m).unwrap();
        store
            .link_memory_to_room("cascade-room", "mem-1", "alice", "participant")
            .unwrap();

        let ids = store.get_room_memory_ids("cascade-room", None).unwrap();
        assert_eq!(ids.len(), 1);

        let unlinked = store.delete_room("cascade-room").unwrap();
        assert_eq!(unlinked, 1);
        // Memory itself survives — only the room_memories link is cascade-deleted
        assert!(store.get_by_id("mem-1").unwrap().is_some());
        // Room is gone, so recall_room should return empty (room doesn't exist)
        assert!(store.get_room("cascade-room").unwrap().is_none());
    }

    // ── room_memories (link/recall/stats) ───────────────────────

    #[test]
    fn link_memory_to_room() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("link-room", None, "default").unwrap();
        let m = make_test_memory("mem-l", "linked", &[]);
        store.insert(&m).unwrap();
        store
            .link_memory_to_room("link-room", "mem-l", "bob", "participant")
            .unwrap();

        let ids = store.get_room_memory_ids("link-room", None).unwrap();
        assert_eq!(ids, vec!["mem-l".to_string()]);
    }

    #[test]
    fn link_memory_to_room_idempotent() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("idem-room", None, "default").unwrap();
        let m = make_test_memory("mem-idem", "idempotent", &[]);
        store.insert(&m).unwrap();

        store
            .link_memory_to_room("idem-room", "mem-idem", "alice", "participant")
            .unwrap();
        store
            .link_memory_to_room("idem-room", "mem-idem", "alice", "participant")
            .unwrap();

        let ids = store.get_room_memory_ids("idem-room", None).unwrap();
        assert_eq!(ids.len(), 1);
    }

    #[test]
    fn link_memory_updates_room_updated_at() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("ts-room", None, "default").unwrap();
        let room_before = store.get_room("ts-room").unwrap().unwrap();
        let before = room_before.updated_at.clone();

        let m = make_test_memory("mem-ts", "ts", &[]);
        store.insert(&m).unwrap();

        std::thread::sleep(std::time::Duration::from_millis(10));
        store
            .link_memory_to_room("ts-room", "mem-ts", "alice", "participant")
            .unwrap();

        let room_after = store.get_room("ts-room").unwrap().unwrap();
        assert_ne!(before, room_after.updated_at);
    }

    #[test]
    fn recall_room_with_limit() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("recall-limit", None, "default").unwrap();

        for i in 0..5 {
            let m = make_test_memory(&format!("mem-rl-{i}"), &format!("content {i}"), &[]);
            store.insert(&m).unwrap();
            store
                .link_memory_to_room(
                    "recall-limit",
                    &format!("mem-rl-{i}"),
                    "alice",
                    "participant",
                )
                .unwrap();
        }

        let mems = store.recall_room("recall-limit", None, 2).unwrap();
        assert_eq!(mems.len(), 2);
    }

    #[test]
    fn recall_room_with_author_filter() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("recall-author", None, "default").unwrap();

        let m1 = make_test_memory("mem-a1", "from alice", &[]);
        let m2 = make_test_memory("mem-b1", "from bob", &[]);
        store.insert(&m1).unwrap();
        store.insert(&m2).unwrap();
        store
            .link_memory_to_room("recall-author", "mem-a1", "alice", "participant")
            .unwrap();
        store
            .link_memory_to_room("recall-author", "mem-b1", "bob", "participant")
            .unwrap();

        let alice_mems = store
            .recall_room("recall-author", Some("alice"), 0)
            .unwrap();
        assert_eq!(alice_mems.len(), 1);
        assert_eq!(alice_mems[0].id, "mem-a1");
    }

    #[test]
    fn recall_room_scoped_namespace_filter() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("ns-room", None, "default").unwrap();

        let mut hermes_mem = make_test_memory("mem-ns-hermes", "from hermes ns", &[]);
        hermes_mem.namespace = "hermes".to_string();
        let mut cmo_mem = make_test_memory("mem-ns-cmo", "from cmo ns", &[]);
        cmo_mem.namespace = "cmo".to_string();
        store.insert(&hermes_mem).unwrap();
        store.insert(&cmo_mem).unwrap();
        store
            .link_memory_to_room("ns-room", "mem-ns-hermes", "hermes", "participant")
            .unwrap();
        store
            .link_memory_to_room("ns-room", "mem-ns-cmo", "cmo", "participant")
            .unwrap();

        // No namespace → cross-namespace default (both).
        let all = store.recall_room_scoped("ns-room", None, None, 0).unwrap();
        assert_eq!(all.len(), 2);

        // Scoped to cmo → only the cmo memory.
        let cmo = store
            .recall_room_scoped("ns-room", None, Some("cmo"), 0)
            .unwrap();
        assert_eq!(cmo.len(), 1);
        assert_eq!(cmo[0].id, "mem-ns-cmo");

        // Scoped + author combined.
        let scoped = store
            .recall_room_scoped("ns-room", Some("hermes"), Some("hermes"), 10)
            .unwrap();
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].id, "mem-ns-hermes");

        // Old signature unchanged: cross-namespace default.
        let legacy = store.recall_room("ns-room", None, 0).unwrap();
        assert_eq!(legacy.len(), 2);

        // Nonexistent namespace → empty, not an error.
        let none = store
            .recall_room_scoped("ns-room", None, Some("ghost"), 0)
            .unwrap();
        assert!(none.is_empty());
    }

    #[test]
    fn recall_room_empty() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("empty-recall", None, "default").unwrap();
        let mems = store.recall_room("empty-recall", None, 10).unwrap();
        assert!(mems.is_empty());
    }

    #[test]
    fn recall_room_limit_zero_returns_all() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("recall-all", None, "default").unwrap();

        for i in 0..5 {
            let m = make_test_memory(&format!("mem-all-{i}"), &format!("content {i}"), &[]);
            store.insert(&m).unwrap();
            store
                .link_memory_to_room(
                    "recall-all",
                    &format!("mem-all-{i}"),
                    "alice",
                    "participant",
                )
                .unwrap();
        }

        let mems = store.recall_room("recall-all", None, 0).unwrap();
        assert_eq!(mems.len(), 5);
    }

    #[test]
    fn recall_room_enriches_author_in_metadata() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("author-meta", None, "default").unwrap();

        let m = make_test_memory("mem-am", "authored", &[]);
        store.insert(&m).unwrap();
        store
            .link_memory_to_room("author-meta", "mem-am", "charlie", "lead")
            .unwrap();

        let mems = store.recall_room("author-meta", None, 10).unwrap();
        assert_eq!(mems.len(), 1);
        let author = mems[0]
            .metadata
            .get("author")
            .and_then(|v| v.as_str())
            .unwrap();
        assert_eq!(author, "charlie");
    }

    #[test]
    fn recall_room_excludes_deprecated_memories() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("dep-recall", None, "default").unwrap();

        let m1 = make_test_memory("mem-rd1", "active memory", &[]);
        let mut m2 = make_test_memory("mem-rd2", "deprecated memory", &[]);
        m2.deprecated = true;
        store.insert(&m1).unwrap();
        store.insert(&m2).unwrap();
        store
            .link_memory_to_room("dep-recall", "mem-rd1", "alice", "participant")
            .unwrap();
        store
            .link_memory_to_room("dep-recall", "mem-rd2", "bob", "participant")
            .unwrap();

        let mems = store.recall_room("dep-recall", None, 0).unwrap();
        assert_eq!(mems.len(), 1, "deprecated memory should be excluded");
        assert_eq!(mems[0].id, "mem-rd1");
    }

    #[test]
    fn get_room_memory_ids_excludes_deprecated() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("dep-ids", None, "default").unwrap();

        let m1 = make_test_memory("mem-gid1", "active", &[]);
        let mut m2 = make_test_memory("mem-gid2", "deprecated", &[]);
        m2.deprecated = true;
        store.insert(&m1).unwrap();
        store.insert(&m2).unwrap();
        store
            .link_memory_to_room("dep-ids", "mem-gid1", "alice", "participant")
            .unwrap();
        store
            .link_memory_to_room("dep-ids", "mem-gid2", "alice", "participant")
            .unwrap();

        let ids = store.get_room_memory_ids("dep-ids", None).unwrap();
        assert_eq!(ids.len(), 1, "deprecated memory ID should be excluded");
        assert_eq!(ids[0], "mem-gid1");
    }

    #[test]
    fn get_room_memory_ids_with_author() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("ids-auth", None, "default").unwrap();

        let m1 = make_test_memory("mem-ia1", "a", &[]);
        let m2 = make_test_memory("mem-ia2", "b", &[]);
        store.insert(&m1).unwrap();
        store.insert(&m2).unwrap();
        store
            .link_memory_to_room("ids-auth", "mem-ia1", "alice", "participant")
            .unwrap();
        store
            .link_memory_to_room("ids-auth", "mem-ia2", "bob", "participant")
            .unwrap();

        let alice_ids = store
            .get_room_memory_ids("ids-auth", Some("alice"))
            .unwrap();
        assert_eq!(alice_ids, vec!["mem-ia1".to_string()]);

        let all_ids = store.get_room_memory_ids("ids-auth", None).unwrap();
        assert_eq!(all_ids.len(), 2);
    }

    #[test]
    fn room_stats_with_memories() {
        let store = Store::open(":memory:").unwrap();
        store
            .create_room("stats-room", Some("Stats"), "default")
            .unwrap();

        let m1 = make_test_memory("mem-s1", "c1", &[]);
        let m2 = make_test_memory("mem-s2", "c2", &[]);
        store.insert(&m1).unwrap();
        store.insert(&m2).unwrap();
        store
            .link_memory_to_room("stats-room", "mem-s1", "alice", "participant")
            .unwrap();
        store
            .link_memory_to_room("stats-room", "mem-s2", "bob", "participant")
            .unwrap();

        let stats = store.room_stats("stats-room").unwrap().unwrap();
        assert_eq!(stats.memory_count, 2);
        assert_eq!(stats.participant_count, 2);
        assert!(stats.participants.contains(&"alice".to_string()));
        assert!(stats.participants.contains(&"bob".to_string()));
        assert_eq!(stats.title, Some("Stats".to_string()));
        assert!(stats.last_activity.is_some());
    }

    #[test]
    fn room_stats_empty_room() {
        let store = Store::open(":memory:").unwrap();
        store
            .create_room("empty-stats", Some("Empty"), "default")
            .unwrap();

        let stats = store.room_stats("empty-stats").unwrap().unwrap();
        assert_eq!(stats.memory_count, 0);
        assert_eq!(stats.participant_count, 0);
        assert!(stats.participants.is_empty());
        assert!(stats.last_activity.is_none());
        assert_eq!(stats.title, Some("Empty".to_string()));
    }

    #[test]
    fn room_stats_nonexistent_returns_none() {
        let store = Store::open(":memory:").unwrap();
        let stats = store.room_stats("nope").unwrap();
        assert!(stats.is_none());
    }

    #[test]
    fn room_stats_excludes_deprecated_memories() {
        let store = Store::open(":memory:").unwrap();
        store
            .create_room("dep-stats", Some("Deprecated Stats"), "default")
            .unwrap();

        let m1 = make_test_memory("mem-d1", "active", &[]);
        let mut m2 = make_test_memory("mem-d2", "deprecated", &[]);
        m2.deprecated = true;
        store.insert(&m1).unwrap();
        store.insert(&m2).unwrap();
        store
            .link_memory_to_room("dep-stats", "mem-d1", "alice", "participant")
            .unwrap();
        store
            .link_memory_to_room("dep-stats", "mem-d2", "bob", "participant")
            .unwrap();

        let stats = store.room_stats("dep-stats").unwrap().unwrap();
        assert_eq!(stats.memory_count, 1, "deprecated memory should not count");
        assert_eq!(
            stats.participant_count, 1,
            "only alice (author of active memory) should appear"
        );
        assert!(stats.participants.contains(&"alice".to_string()));
        assert!(!stats.participants.contains(&"bob".to_string()));
    }

    // ── room_summary ────────────────────────────────────────────

    #[test]
    fn room_summary_empty_room() {
        let store = Store::open(":memory:").unwrap();
        store
            .create_room("empty-sum", Some("Empty Summary"), "default")
            .unwrap();

        let summary = store.room_summary("empty-sum").unwrap().unwrap();
        assert_eq!(summary.total_memories, 0);
        assert!(summary.participants.is_empty());
        assert!(summary.clusters.is_empty());
        assert!(summary.top_tags.is_empty());
        assert!(summary.recent_decisions.is_empty());
        assert!(summary.pinned_highlights.is_empty());
        assert_eq!(summary.time_range.earliest, "");
        assert_eq!(summary.time_range.latest, "");
    }

    #[test]
    fn room_summary_with_memories() {
        let store = Store::open(":memory:").unwrap();
        store
            .create_room("sum-room", Some("Summary Room"), "default")
            .unwrap();

        let m1 = make_test_memory_with_type(
            "mem-sm1",
            "A fact about architecture",
            &["rust", "design"],
            "fact",
        );
        let mut m2 = make_test_memory(
            "mem-sm2",
            "Chose Postgres over MySQL",
            &["database", "decision"],
        );
        m2.memory_type = "decision".to_string();
        let mut m3 = make_test_memory("mem-sm3", "Important note pinned", &["important"]);
        m3.pinned = true;

        store.insert(&m1).unwrap();
        store.insert(&m2).unwrap();
        store.insert(&m3).unwrap();
        store
            .link_memory_to_room("sum-room", "mem-sm1", "alice", "participant")
            .unwrap();
        store
            .link_memory_to_room("sum-room", "mem-sm2", "bob", "participant")
            .unwrap();
        store
            .link_memory_to_room("sum-room", "mem-sm3", "alice", "lead")
            .unwrap();

        let summary = store.room_summary("sum-room").unwrap().unwrap();
        assert_eq!(summary.total_memories, 3);
        assert!(summary.participants.contains(&"alice".to_string()));
        assert!(summary.participants.contains(&"bob".to_string()));
        assert!(!summary.time_range.earliest.is_empty());
        assert!(!summary.time_range.latest.is_empty());
        assert!(!summary.clusters.is_empty());
        assert!(!summary.top_tags.is_empty());
    }

    #[test]
    fn room_summary_decision_appears_in_recent_decisions() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("dec-room", None, "default").unwrap();

        let mut m = make_test_memory("mem-dec", "We decided to use Rust", &["decision"]);
        m.memory_type = "decision".to_string();
        store.insert(&m).unwrap();
        store
            .link_memory_to_room("dec-room", "mem-dec", "alice", "participant")
            .unwrap();

        let summary = store.room_summary("dec-room").unwrap().unwrap();
        assert_eq!(summary.recent_decisions.len(), 1);
        assert!(summary.recent_decisions[0].contains("Rust"));
    }

    #[test]
    fn room_summary_pinned_appears_in_highlights() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("pin-room", None, "default").unwrap();

        let mut m = make_test_memory("mem-pin", "Pinned highlight content", &["highlight"]);
        m.pinned = true;
        store.insert(&m).unwrap();
        store
            .link_memory_to_room("pin-room", "mem-pin", "alice", "participant")
            .unwrap();

        let summary = store.room_summary("pin-room").unwrap().unwrap();
        assert_eq!(summary.pinned_highlights.len(), 1);
        assert!(summary.pinned_highlights[0].contains("Pinned"));
    }

    #[test]
    fn room_summary_nonexistent_returns_none() {
        let store = Store::open(":memory:").unwrap();
        let summary = store.room_summary("nope").unwrap();
        assert!(summary.is_none());
    }

    // ── room_summary_document ───────────────────────────────────────────

    #[test]
    fn room_summary_document_empty_room() {
        let store = Store::open(":memory:").unwrap();
        store
            .create_room("doc-empty", Some("Doc Empty"), "default")
            .unwrap();

        let doc = store.room_summary_document("doc-empty").unwrap().unwrap();
        assert_eq!(doc.room_id, "doc-empty");
        assert!(doc.sections.is_empty());
    }

    #[test]
    fn room_summary_document_with_memories() {
        let store = Store::open(":memory:").unwrap();
        store
            .create_room("doc-room", Some("Doc Room"), "default")
            .unwrap();

        let m1 = make_test_memory("mem-doc1", "A fact here", &["fact"]);
        let mut m2 = make_test_memory("mem-doc2", "A decision was made", &["dec"]);
        m2.memory_type = "decision".to_string();
        let mut m3 = make_test_memory("mem-doc3", "Pinned important", &["pin"]);
        m3.pinned = true;

        store.insert(&m1).unwrap();
        store.insert(&m2).unwrap();
        store.insert(&m3).unwrap();
        store
            .link_memory_to_room("doc-room", "mem-doc1", "alice", "participant")
            .unwrap();
        store
            .link_memory_to_room("doc-room", "mem-doc2", "bob", "participant")
            .unwrap();
        store
            .link_memory_to_room("doc-room", "mem-doc3", "alice", "lead")
            .unwrap();

        let doc = store.room_summary_document("doc-room").unwrap().unwrap();
        assert_eq!(doc.room_id, "doc-room");
        assert!(doc.sections.len() >= 2);

        let pinned_section = doc.sections.iter().find(|s| s.heading == "Pinned");
        assert!(pinned_section.is_some());
        assert_eq!(pinned_section.unwrap().entries.len(), 1);
    }

    #[test]
    fn room_summary_document_nonexistent_returns_none() {
        let store = Store::open(":memory:").unwrap();
        let doc = store.room_summary_document("nope").unwrap();
        assert!(doc.is_none());
    }

    // ── room_documents junction table ────────────────────────────

    #[test]
    fn room_add_and_list_documents() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("rd-room", None, "default").unwrap();

        // Documents must exist before attaching to rooms
        store
            .upsert_document(&make_test_document("doc-a", "Doc A"))
            .unwrap();
        store
            .upsert_document(&make_test_document("doc-b", "Doc B"))
            .unwrap();

        store.room_add_document("rd-room", "doc-a").unwrap();
        store.room_add_document("rd-room", "doc-b").unwrap();

        let docs = store.room_list_documents("rd-room").unwrap();
        assert_eq!(docs.len(), 2);
        assert!(docs.contains(&"doc-a".to_string()));
        assert!(docs.contains(&"doc-b".to_string()));
    }

    #[test]
    fn room_add_document_idempotent() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("idem-doc-room", None, "default").unwrap();

        store
            .upsert_document(&make_test_document("doc-x", "Doc X"))
            .unwrap();
        store.room_add_document("idem-doc-room", "doc-x").unwrap();
        store.room_add_document("idem-doc-room", "doc-x").unwrap();

        let docs = store.room_list_documents("idem-doc-room").unwrap();
        assert_eq!(docs.len(), 1);
    }

    #[test]
    fn room_remove_document() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("rem-doc-room", None, "default").unwrap();

        store
            .upsert_document(&make_test_document("doc-r", "Doc R"))
            .unwrap();
        store.room_add_document("rem-doc-room", "doc-r").unwrap();
        store.room_remove_document("rem-doc-room", "doc-r").unwrap();

        let docs = store.room_list_documents("rem-doc-room").unwrap();
        assert!(docs.is_empty());
    }

    #[test]
    fn document_list_rooms() {
        let store = Store::open(":memory:").unwrap();
        store.create_room("dlr-room1", None, "default").unwrap();
        store.create_room("dlr-room2", None, "default").unwrap();

        store
            .upsert_document(&make_test_document("shared-doc", "Shared"))
            .unwrap();
        store.room_add_document("dlr-room1", "shared-doc").unwrap();
        store.room_add_document("dlr-room2", "shared-doc").unwrap();

        let rooms = store.document_list_rooms("shared-doc").unwrap();
        assert_eq!(rooms.len(), 2);
        assert!(rooms.contains(&"dlr-room1".to_string()));
        assert!(rooms.contains(&"dlr-room2".to_string()));
    }

    // ── room_summary_with_docs ────────────────────────────────────

    #[test]
    fn room_summary_with_docs_returns_documents() {
        let store = Store::open(":memory:").unwrap();
        store
            .create_room("summary-doc-room", None, "default")
            .unwrap();
        // Create documents
        store
            .upsert_document(&make_test_document("doc-alpha", "Doc Alpha"))
            .unwrap();
        store
            .upsert_document(&make_test_document("doc-beta", "Doc Beta"))
            .unwrap();
        // Link documents to room
        store
            .room_add_document("summary-doc-room", "doc-alpha")
            .unwrap();
        store
            .room_add_document("summary-doc-room", "doc-beta")
            .unwrap();
        // Get summary with docs
        let summary = store
            .room_summary_with_docs("summary-doc-room")
            .unwrap()
            .unwrap();
        assert_eq!(
            summary.referenced_documents,
            Some(vec!["doc-alpha".to_string(), "doc-beta".to_string()])
        );
    }

    #[test]
    fn room_summary_with_docs_empty_room_returns_none_docs() {
        let store = Store::open(":memory:").unwrap();
        store
            .create_room("summary-empty-room", None, "default")
            .unwrap();
        // No documents linked
        let summary = store
            .room_summary_with_docs("summary-empty-room")
            .unwrap()
            .unwrap();
        assert_eq!(summary.referenced_documents, None);
    }

    #[test]
    fn room_summary_with_docs_nonexistent_returns_none() {
        let store = Store::open(":memory:").unwrap();
        assert!(
            store
                .room_summary_with_docs("nonexistent-room")
                .unwrap()
                .is_none()
        );
    }

    // ── Cross-entity room↔document integration tests (#689 PR6) ─────────

    #[test]
    fn room_doc_enrichment_full_flow() {
        let store = Store::open(":memory:").unwrap();

        // 1. Create room.
        store
            .create_room("ce-room", Some("Cross-Entity Room"), "default")
            .unwrap();

        // 2. Create 2 documents.
        store
            .upsert_document(&make_test_document("ce-doc-alpha", "Doc Alpha"))
            .unwrap();
        store
            .upsert_document(&make_test_document("ce-doc-beta", "Doc Beta"))
            .unwrap();

        // 3. Link documents to room.
        store.room_add_document("ce-room", "ce-doc-alpha").unwrap();
        store.room_add_document("ce-room", "ce-doc-beta").unwrap();

        // 4. room_list_documents returns both.
        let docs = store.room_list_documents("ce-room").unwrap();
        assert_eq!(docs.len(), 2);
        assert!(docs.contains(&"ce-doc-alpha".to_string()));
        assert!(docs.contains(&"ce-doc-beta".to_string()));

        // 5. room_summary_with_docs returns referenced_documents.
        let summary = store.room_summary_with_docs("ce-room").unwrap().unwrap();
        let ref_docs = summary.referenced_documents.unwrap();
        assert_eq!(ref_docs.len(), 2);
        assert!(ref_docs.contains(&"ce-doc-alpha".to_string()));
        assert!(ref_docs.contains(&"ce-doc-beta".to_string()));

        // 6. document_list_rooms returns the room for each document.
        let rooms_for_alpha = store.document_list_rooms("ce-doc-alpha").unwrap();
        assert_eq!(rooms_for_alpha, vec!["ce-room".to_string()]);

        let rooms_for_beta = store.document_list_rooms("ce-doc-beta").unwrap();
        assert_eq!(rooms_for_beta, vec!["ce-room".to_string()]);
    }

    #[test]
    fn room_doc_remove_unlink() {
        let store = Store::open(":memory:").unwrap();

        store.create_room("unlink-room", None, "default").unwrap();
        store
            .upsert_document(&make_test_document("unlink-doc", "Unlink"))
            .unwrap();

        // Link then unlink.
        store
            .room_add_document("unlink-room", "unlink-doc")
            .unwrap();
        let docs_before = store.room_list_documents("unlink-room").unwrap();
        assert_eq!(docs_before.len(), 1);

        store
            .room_remove_document("unlink-room", "unlink-doc")
            .unwrap();
        let docs_after = store.room_list_documents("unlink-room").unwrap();
        assert!(docs_after.is_empty());

        // document_list_rooms should also be empty now.
        let rooms = store.document_list_rooms("unlink-doc").unwrap();
        assert!(rooms.is_empty());

        // room_summary_with_docs should return None for referenced_documents.
        let summary = store
            .room_summary_with_docs("unlink-room")
            .unwrap()
            .unwrap();
        assert_eq!(summary.referenced_documents, None);
    }

    #[test]
    fn room_doc_nonexistent_doc_rejected() {
        let store = Store::open(":memory:").unwrap();

        store.create_room("fake-doc-room", None, "default").unwrap();

        // room_add_document with a slug that doesn't exist → Validation error.
        let result = store.room_add_document("fake-doc-room", "no-such-slug");
        assert!(result.is_err());
        let err_msg = format!("{:?}", result.unwrap_err());
        assert!(
            err_msg.contains("Unknown document"),
            "expected Validation error about unknown document, got: {err_msg}"
        );
    }

    #[test]
    fn room_doc_nonexistent_room_rejected() {
        let store = Store::open(":memory:").unwrap();

        store
            .upsert_document(&make_test_document("orphan-doc", "Orphan"))
            .unwrap();

        // room_add_document with a room that doesn't exist → Validation error.
        let result = store.room_add_document("no-such-room", "orphan-doc");
        assert!(result.is_err());
        let err_msg = format!("{:?}", result.unwrap_err());
        assert!(
            err_msg.contains("Unknown room"),
            "expected Validation error about unknown room, got: {err_msg}"
        );
    }

    #[test]
    fn room_doc_shared_across_multiple_rooms() {
        let store = Store::open(":memory:").unwrap();

        store.create_room("shared-room-1", None, "default").unwrap();
        store.create_room("shared-room-2", None, "default").unwrap();
        store
            .upsert_document(&make_test_document("shared-ce-doc", "Shared"))
            .unwrap();

        store
            .room_add_document("shared-room-1", "shared-ce-doc")
            .unwrap();
        store
            .room_add_document("shared-room-2", "shared-ce-doc")
            .unwrap();

        // Document should be linked to both rooms.
        let rooms = store.document_list_rooms("shared-ce-doc").unwrap();
        assert_eq!(rooms.len(), 2);
        assert!(rooms.contains(&"shared-room-1".to_string()));
        assert!(rooms.contains(&"shared-room-2".to_string()));

        // Each room should see the document.
        let docs1 = store.room_list_documents("shared-room-1").unwrap();
        assert_eq!(docs1, vec!["shared-ce-doc".to_string()]);
        let docs2 = store.room_list_documents("shared-room-2").unwrap();
        assert_eq!(docs2, vec!["shared-ce-doc".to_string()]);
    }
}
