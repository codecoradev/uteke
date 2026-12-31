//! Human-readable and JSON output helpers.

use uteke_core::pack_mode::ContextPack;

/// Print a value as JSON to stdout.
pub(crate) fn print_json<T: serde::Serialize>(value: &T) {
    println!("{}", serde_json::to_string(value).unwrap());
}

/// The `Rooms:` line of a hit (#1703): `id` alone when the room has no
/// title, else `id (name)`. `None` for a memory in no room.
fn rooms_line(rooms: &[uteke_core::RoomRef]) -> Option<String> {
    if rooms.is_empty() {
        return None;
    }
    let shown: Vec<String> = rooms
        .iter()
        .map(|r| {
            if r.room_name == r.room_id {
                r.room_id.clone()
            } else {
                format!("{} ({})", r.room_id, r.room_name)
            }
        })
        .collect();
    Some(format!("     Rooms: {}", shown.join(", ")))
}

/// Print a context pack (#1281) in human-readable form.
pub(crate) fn print_pack_human(pack: &ContextPack) {
    println!(
        "Context pack: {} selected, {} skipped, budget {}/{} chars",
        pack.selected.len(),
        pack.skipped.len(),
        pack.budget_used,
        pack.budget_chars
    );
    if pack.selected.is_empty() {
        println!("No results fit the budget.");
        return;
    }
    println!("\n── selected ──");
    print_unified_human(&pack.selected);
    if !pack.skipped.is_empty() {
        println!("\n── skipped ──");
        for s in &pack.skipped {
            let id = s
                .memory_id
                .as_deref()
                .map(|i| format!(" ({i})"))
                .unwrap_or_default();
            println!("• [{}] {}{id}", s.reason, s.content);
        }
    }
}

/// Print tags in human-readable format.
pub(crate) fn print_tags_human(tags: &[uteke_core::TagInfo], _by_count: bool) {
    if tags.is_empty() {
        println!("No tags found.");
        return;
    }
    println!("Tags ({} total):\n", tags.len());
    for t in tags {
        println!("  {} ({})", t.name, t.count);
    }
}

/// Print a confirmation after storing a memory.
pub(crate) fn print_remember_human(id: &str) {
    println!("✓ Memory stored");
    println!("  ID: {id}");
}

/// Print recall search results in human-readable format.
pub(crate) fn print_recall_human(results: &[uteke_core::SearchResult]) {
    if results.is_empty() {
        println!("No matching memories found.");
        return;
    }
    println!("Found {} result(s):\n", results.len());
    for (i, r) in results.iter().enumerate() {
        let tags = if r.memory.tags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", r.memory.tags.join(", "))
        };
        println!(
            "  {}. (score: {:.3}) {}{}",
            i + 1,
            r.score,
            r.memory.content,
            tags
        );
        println!("     ID: {}", r.memory.id);
        if let Some(line) = rooms_line(&r.rooms) {
            println!("{line}");
        }
        println!("     Created: {}", r.memory.created_at.to_rfc3339());
    }
}

/// Print unified search results with type labels (#531).
///
/// Memory results are prefixed with `[mem]`, document results with `[doc]`.
pub(crate) fn print_unified_human(results: &[uteke_core::UnifiedSearchResult]) {
    if results.is_empty() {
        println!("No matching results found.");
        return;
    }
    println!("Found {} result(s):\n", results.len());
    for (i, r) in results.iter().enumerate() {
        let type_label = match r.result_type {
            uteke_core::SearchResultType::Memory => "mem",
            uteke_core::SearchResultType::Document => "doc",
        };
        let tags = if r.tags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", r.tags.join(", "))
        };
        println!(
            "  {}. [{type_label}] (score: {:.3}) {}{tags}",
            i + 1,
            r.score,
            r.content,
        );
        // Show extra metadata based on type
        match r.result_type {
            uteke_core::SearchResultType::Memory => {
                if let Some(id) = &r.memory_id {
                    println!("     ID: {}", id);
                }
                if let Some(line) = rooms_line(&r.rooms) {
                    println!("{line}");
                }
                if let Some(mt) = &r.memory_type {
                    println!("     Type: {}", mt);
                }
                if let Some(src) = &r.source {
                    let st = r.source_type.as_deref().unwrap_or("user");
                    println!("     Source: {src} ({st})");
                }
                if let Some(imp) = r.importance {
                    println!("     Importance: {:.2}", imp);
                }
                if r.pinned == Some(true) {
                    println!("     📌 Pinned");
                }
                if let Some(count) = r.access_count {
                    println!("     Accessed: {}x", count);
                }
                if let Some(ref doc_slugs) = r.linked_doc_slugs {
                    println!("     📄 Docs: {}", doc_slugs.join(", "));
                }
            }
            uteke_core::SearchResultType::Document => {
                if let Some(slug) = &r.doc_slug {
                    println!("     Slug: {}", slug);
                }
                if let Some(title) = &r.doc_title {
                    println!("     Title: {}", title);
                }
                if let Some(heading) = &r.chunk_heading {
                    println!("     ↳ {}", heading);
                }
                if let Some(ref mem_ids) = r.linked_memory_ids {
                    println!("     🔗 Memories: {}", mem_ids.len());
                }
            }
        }
    }
}

/// Print keyword search results in human-readable format.
pub(crate) fn print_search_human(results: &[uteke_core::SearchResult]) {
    if results.is_empty() {
        println!("No matching memories found.");
        return;
    }
    println!("Found {} result(s):\n", results.len());
    for (i, r) in results.iter().enumerate() {
        let tags = if r.memory.tags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", r.memory.tags.join(", "))
        };
        println!("  {}. {}{}", i + 1, r.memory.content, tags);
        println!("     ID: {}", r.memory.id);
        if let Some(line) = rooms_line(&r.rooms) {
            println!("{line}");
        }
    }
}

/// Print a list of memories in human-readable format.
pub(crate) fn print_list_human(memories: &[uteke_core::Memory]) {
    if memories.is_empty() {
        println!("No memories found.");
        return;
    }
    for m in memories {
        let tags = if m.tags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", m.tags.join(", "))
        };
        println!("  {}{}", m.content, tags);
        println!("    ID: {}", m.id);
        println!("    Created: {}", m.created_at.to_rfc3339());
    }
}

/// Print a single memory in human-readable format.
pub(crate) fn print_get_human(memory: &uteke_core::Memory) {
    println!("ID: {}", memory.id);
    println!("Content: {}", memory.content);
    if !memory.tags.is_empty() {
        println!("Tags: {}", memory.tags.join(", "));
    }
    if !memory.metadata.is_null() {
        println!(
            "Metadata: {}",
            serde_json::to_string_pretty(&memory.metadata).unwrap()
        );
    }
    println!("Created: {}", memory.created_at.to_rfc3339());
    println!("Updated: {}", memory.updated_at.to_rfc3339());
}

/// Print store statistics in human-readable format.
pub(crate) fn print_stats_human(stats: &uteke_core::StoreStats) {
    println!("Memory Store Statistics");
    println!("──────────────────────");
    println!("  Total memories: {}", stats.total_memories);
    println!("  🔥 Hot (7d):    {}", stats.hot);
    println!("  🟡 Warm (30d):  {}", stats.warm);
    println!("  ❄️  Cold (>30d):  {}", stats.cold);
    println!("  Unique tags:    {}", stats.unique_tags);
    let size_str = if stats.db_size_bytes < 1024 {
        format!("{} B", stats.db_size_bytes)
    } else if stats.db_size_bytes < 1024 * 1024 {
        format!("{:.1} KB", stats.db_size_bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", stats.db_size_bytes as f64 / (1024.0 * 1024.0))
    };
    println!("  Database size:  {}  (global, shared)", size_str);

    // Recall cache metrics
    let total_queries = stats.cache_hits + stats.cache_misses;
    if total_queries > 0 {
        let hit_rate = (stats.cache_hits as f64 / total_queries as f64) * 100.0;
        println!("  Cache hits:     {} ({:.0}%)", stats.cache_hits, hit_rate);
        println!("  Cache misses:   {}", stats.cache_misses);
    }
}

/// Print doctor health check report in human-readable format.
pub(crate) fn print_doctor_human(report: &uteke_core::DoctorReport) {
    println!("Uteke Health Check");
    println!("───────────────────");
    let all_ok = report
        .checks
        .iter()
        .all(|c| matches!(c.status, uteke_core::DoctorStatus::Ok));
    for check in &report.checks {
        let icon = match check.status {
            uteke_core::DoctorStatus::Ok => "✓",
            uteke_core::DoctorStatus::Warn => "⚠",
            uteke_core::DoctorStatus::Error => "✗",
        };
        println!("  {} {}: {}", icon, check.name, check.detail);
    }
    if all_ok {
        println!("\n  All checks passed.");
        print_doctor_footer();
    } else {
        println!("\n  Some checks failed. Run `uteke repair` if index is inconsistent.");
    }
}

/// One-line post-`doctor` callout (#1246). Quiet by design: interactive
/// terminals only (CI/pipes stay machine-clean), config opt-out via
/// `doctor_footer = false` in `uteke.toml`.
fn print_doctor_footer() {
    use std::io::IsTerminal;
    if !std::io::stdout().is_terminal() {
        return;
    }
    if !crate::Config::load().doctor_footer {
        return;
    }
    println!("  Like Uteke? ★ github.com/codecoradev/uteke · Managed for you: uteke.cloud");
}

/// Print verify report in human-readable format.
pub(crate) fn print_verify_human(report: &uteke_core::VerifyReport) {
    println!("Verify Report");
    println!("─────────────");
    println!("  SQLite DB:    {} memories", report.db_count);
    if report.chunk_count > 0 {
        println!("  Doc chunks:   {} chunks", report.chunk_count);
    }
    println!("  vector index: {} vectors", report.index_count);
    if report.consistent {
        println!("  ✓ Consistent");
    } else {
        println!("  ✗ MISMATCH — run `uteke repair` to rebuild index");
    }
}

/// Print repair report in human-readable format.
pub(crate) fn print_repair_human(report: &uteke_core::RepairReport) {
    println!("Repair Report");
    println!("─────────────");
    println!("  SQLite DB:     {} memories", report.db_count);
    println!("  Index before:  {} vectors", report.index_before);
    println!("  Index after:   {} vectors", report.index_after);
    if report.index_after == report.db_count + report.chunk_count {
        println!("  ✓ Index rebuilt successfully");
    } else {
        println!("  ⚠ Index count still differs from DB");
    }
}

/// Print aging status in human-readable format.
pub(crate) fn print_aging_status_human(status: &uteke_core::AgingStatus) {
    println!("Memory Aging Status");
    println!("────────────────────");
    println!("  Total:          {}", status.total);
    println!("  🔥 Hot (7d):    {}", status.hot);
    println!("  🟡 Warm (30d):  {}", status.warm);
    println!("  ❄️  Cold (>30d):  {}", status.cold);
    println!("  🚫 Never accessed: {}", status.never_accessed);
}

/// Print room semantic recall results in human-readable format.
pub(crate) fn print_room_semantic_human(room_id: &str, results: &[uteke_core::SearchResult]) {
    if results.is_empty() {
        println!("No matching memories found in room {room_id}.");
        return;
    }
    println!("Found {} result(s) in room {}:\n", results.len(), room_id);
    for (i, r) in results.iter().enumerate() {
        let tags = if r.memory.tags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", r.memory.tags.join(", "))
        };
        println!(
            "  {}. (score: {:.2}) {}{}",
            i + 1,
            r.score,
            r.memory.content,
            tags
        );
        println!("     ID: {}", &r.memory.id[..8.min(r.memory.id.len())]);
        if let Some(line) = rooms_line(&r.rooms) {
            println!("{line}");
        }
    }
}

/// Print the rooms found by `room search` (#1704), best first.
pub(crate) fn print_room_search_human(hits: &[uteke_core::RoomSearchHit]) {
    if hits.is_empty() {
        println!("No rooms found.");
        return;
    }
    println!("Found {} room(s):\n", hits.len());
    for (i, hit) in hits.iter().enumerate() {
        let name = if hit.room_name == hit.room_id {
            String::new()
        } else {
            format!("  {}", hit.room_name)
        };
        println!("  {}. {}{}", i + 1, hit.room_id, name);
        // Empty when the remote does not track it (Uteke Cloud).
        let updated = match hit.updated_at.get(..19).unwrap_or(&hit.updated_at) {
            "" => String::new(),
            at => format!(", updated {at}"),
        };
        println!("     {} memories{updated}", hit.memory_count);
        if let Some(description) = &hit.description {
            println!("     {description}");
        }
        for m in &hit.matches {
            let id = m.memory_id.get(..8).unwrap_or(&m.memory_id);
            println!("     match ({id}): {}", m.snippet);
        }
    }
}

/// Print aging preview (memories eligible for cleanup) in human-readable format.
pub(crate) fn print_aging_preview_human(memories: &[uteke_core::Memory]) {
    if memories.is_empty() {
        println!("No aged memories eligible for cleanup.");
        return;
    }
    println!("Aged Memories ({} eligible for cleanup):\n", memories.len());
    for (i, m) in memories.iter().enumerate() {
        let accessed = m
            .last_accessed
            .map(|t| t.to_rfc3339())
            .unwrap_or_else(|| "never".to_string());
        println!(
            "  {}. {}",
            i + 1,
            m.content.chars().take(80).collect::<String>()
        );
        println!("     ID: {}", m.id);
        println!("     Created: {}", m.created_at.to_rfc3339());
        println!("     Accessed: {} (count: {})", accessed, m.access_count);
    }
}

/// Print a room summary document in human-readable format.
pub(crate) fn print_room_document_human(doc: &uteke_core::RoomDocument) {
    // Header
    let title = doc.title.as_deref().unwrap_or(&doc.room_id);
    println!("# {}", title);
    println!("Generated: {}\n", doc.generated_at);

    for section in &doc.sections {
        println!("## {} {}", section.icon, section.heading);
        for entry in &section.entries {
            // Truncate content to 200 chars for human output
            let content = if entry.content.chars().count() > 200 {
                let truncated: String = entry.content.chars().take(197).collect();
                format!("{truncated}...")
            } else {
                entry.content.clone()
            };
            let tags = if entry.tags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", entry.tags.join(", "))
            };
            let author = if entry.author.is_empty() {
                String::new()
            } else {
                format!(" ({})", entry.author)
            };
            println!("• {}{}{}", content, author, tags);
            println!("  {}", entry.created_at);
        }
        println!();
    }
}

/// First `n` characters of `s` (never splits a multibyte character).
///
/// Display truncation must not byte-slice user text: `&s[..n]` panics when
/// `n` lands inside a multibyte UTF-8 sequence.
pub(crate) fn char_prefix(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(i, _)| &s[..i])
}

#[cfg(test)]
mod char_prefix_tests {
    use super::char_prefix;

    #[test]
    fn ascii_and_short_strings() {
        assert_eq!(char_prefix("abcdef", 3), "abc");
        assert_eq!(char_prefix("ab", 5), "ab");
        assert_eq!(char_prefix("", 3), "");
    }

    #[test]
    fn multibyte_never_panics() {
        // Each of these chars is 3 bytes; byte index 8 would be mid-char.
        assert_eq!(char_prefix("日本語のタイトル", 4), "日本語の");
        assert_eq!(char_prefix("héllo wörld", 5), "héllo");
    }
}
