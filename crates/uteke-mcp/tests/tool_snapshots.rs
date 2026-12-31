//! What a client gets from every tool (#1755): the advertised list, and the
//! answers to a fixed run of calls that uses each tool at least once and
//! breaks each one at least once.
//!
//! A change that is meant is accepted with `UTEKE_MCP_BLESS=1 cargo test -p
//! uteke-mcp --test tool_snapshots`; the diff of the two files is then the
//! change a client sees.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use uteke_core::Uteke;
use uteke_core::test_support::{open_keyword, seed_skill_library};
use uteke_mcp::{Access, handle_jsonrpc_as};

fn ask(u: &Uteke, access: Access, method: &str, params: Value) -> Value {
    let raw = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string();
    serde_json::from_str(&handle_jsonrpc_as(u, &raw, access).unwrap()).unwrap()
}

/// Compare with the committed file, or write it when blessing.
fn check(file: &str, now: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(file);
    if std::env::var_os("UTEKE_MCP_BLESS").is_some() {
        std::fs::write(&path, now).unwrap();
        return;
    }
    // Git may check the file out with CRLF.
    let then = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\r\n", "\n");
    if let Some((line, (then, now))) = (1..)
        .zip(then.lines().zip(now.lines()))
        .find(|(_, (a, b))| a != b)
    {
        panic!(
            "{file} line {line} changed.\nwas: {then}\nnow: {now}\nIf this is meant, see the top of this file."
        );
    }
    assert_eq!(then.len(), now.len(), "{file} has a different length");
}

#[test]
fn the_tool_list_is_the_committed_one() {
    let u = Uteke::open_with_backend(":memory:", None).unwrap();
    let mut out = String::new();
    for access in [Access::Full, Access::ReadOnly] {
        let answer = ask(&u, access, "tools/list", json!({}));
        out += &format!("{access:?}\n");
        for tool in answer["result"]["tools"].as_array().unwrap() {
            // The schemas once; for the read-only caller the names are enough.
            match access {
                Access::Full => out += &format!("{tool}\n"),
                Access::ReadOnly => out += &format!("{}\n", tool["name"]),
            }
        }
    }
    check("tools-list.txt", &out);
}

/// Hide what differs between runs: ids, times and durations.
struct Mask(Vec<String>);

impl Mask {
    fn learn(&mut self, u: &Uteke) {
        let mut ids: Vec<String> = Vec::new();
        ids.extend(
            u.list(None, 100, 0, None)
                .unwrap()
                .into_iter()
                .map(|m| m.id),
        );
        ids.extend(
            u.list_deprecated(None, 100)
                .unwrap()
                .into_iter()
                .map(|m| m.id),
        );
        ids.extend(u.doc_list(None, 100).unwrap().into_iter().map(|d| d.id));
        for id in ids {
            if !self.0.contains(&id) {
                self.0.push(id);
            }
        }
    }

    fn hide(&self, text: &str) -> String {
        let mut text = text.to_string();
        for id in &self.0 {
            text = text.replace(id.as_str(), "<id>");
        }
        for id in &self.0 {
            text = text.replace(&id[..8], "<short id>");
        }
        hide_times(&text)
    }
}

/// `2026-12-31` with the time that follows it, and `(12ms)`.
fn hide_times(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let digits = |from: usize, n: usize| {
        chars.len() >= from + n && chars[from..from + n].iter().all(char::is_ascii_digit)
    };
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let date = digits(i, 4)
            && chars.get(i + 4) == Some(&'-')
            && digits(i + 5, 2)
            && chars.get(i + 7) == Some(&'-')
            && digits(i + 8, 2);
        if date {
            i += 10;
            if matches!(chars.get(i), Some('T' | ' '))
                && digits(i + 1, 2)
                && chars.get(i + 3) == Some(&':')
            {
                i += 1;
                // `..` separates two times.
                while chars
                    .get(i)
                    .is_some_and(|c| c.is_ascii_digit() || ":.+-Z".contains(*c))
                    && !chars[i..].starts_with(&['.', '.'])
                {
                    i += 1;
                }
            }
            out += "<time>";
        } else if chars[i] == '(' && digits(i + 1, 1) {
            let end = (i + 1..chars.len())
                .find(|&j| !chars[j].is_ascii_digit())
                .unwrap_or(chars.len());
            if chars[end..].starts_with(&['m', 's', ')']) {
                out += "(<ms>)";
                i = end + 3;
            } else {
                out.push('(');
                i += 1;
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

struct Run {
    u: Uteke,
    mask: Mask,
    used: BTreeSet<String>,
    out: String,
}

impl Run {
    fn call(&mut self, tool: &str, args: Value) {
        self.mask.learn(&self.u);
        let answer = ask(
            &self.u,
            Access::Full,
            "tools/call",
            json!({"name": tool, "arguments": args}),
        );
        self.mask.learn(&self.u);
        let result = &answer["result"];
        let head = match result["isError"].as_bool() {
            Some(false) => "ok",
            Some(true) => "tool error",
            None => "protocol error",
        };
        let text = result["content"][0]["text"]
            .as_str()
            .or(answer["error"]["message"].as_str())
            .unwrap();
        self.used.insert(tool.to_string());
        self.out += &self
            .mask
            .hide(&format!("## {tool} {args}\n{head}\n{text}\n\n"));
    }

    /// The id of the memory with this content.
    fn id(&self, content: &str) -> String {
        let all = self.u.list(None, 100, 0, None).unwrap();
        all.into_iter().find(|m| m.content == content).unwrap().id
    }
}

const POSTGRES: &str = "Orders are stored in Postgres 18";
const SQLITE: &str = "Orders are stored in SQLite";
const DEPLOY: &str = "Deploy the billing service on Tuesday";
const TYPO: &str = "Deploy the billing service on Tuesdya";

#[test]
fn every_tool_answers_as_committed() {
    let u = open_keyword();
    seed_skill_library(&u);
    let mut r = Run {
        u,
        mask: Mask(Vec::new()),
        used: BTreeSet::new(),
        out: String::new(),
    };

    r.call("uteke_remember", json!({"content": SQLITE, "tags": ["db"]}));
    r.call(
        "uteke_remember",
        json!({"content": POSTGRES, "tags": ["db", "orders"], "type": "decision", "room": "backend",
               "source": "https://example.com/adr/7", "author": "planner"}),
    );
    r.call(
        "uteke_remember",
        json!({"content": DEPLOY, "tags": ["ops"], "room": "backend"}),
    );
    r.call("uteke_remember", json!({"content": TYPO}));
    r.call(
        "uteke_remember",
        json!({"content": "The staging key rotates monthly", "namespace": "side"}),
    );
    let (old, new) = (r.id(SQLITE), r.id(POSTGRES));
    let (deploy, typo) = (r.id(DEPLOY), r.id(TYPO));

    r.call(
        "uteke_recall",
        json!({"query": "orders stored", "explain": true}),
    );
    r.call(
        "uteke_recall",
        json!({"query": "orders stored", "pack": true, "budget_chars": 200}),
    );
    r.call("uteke_recall", json!({"query": "zebra", "min_score": 0.9}));
    r.call("uteke_search", json!({"query": "billing", "limit": 2}));
    r.call("uteke_list", json!({"tag": "db", "include_meta": true}));
    r.call("uteke_get", json!({"id": new}));
    r.call(
        "uteke_update",
        json!({"id": deploy, "tags": ["ops", "weekly"], "importance": 0.7}),
    );
    r.call("uteke_pin", json!({"id": deploy}));
    r.call("uteke_unpin", json!({"id": deploy}));
    r.call(
        "uteke_supersede",
        json!({"old_id": old, "new_id": new, "reason": "wrong"}),
    );
    r.call("uteke_provenance", json!({"id": new}));
    r.call("uteke_timeline", json!({"id": new, "limit": 5}));
    r.call("uteke_contradictions", json!({}));
    r.call("uteke_contradictions_undo", json!({"id": old}));
    r.call("uteke_forget", json!({"id": typo, "reason": "wrong"}));
    r.call("uteke_remember", json!({"content": TYPO}));

    r.call(
        "uteke_graph_add_edge",
        json!({"source": deploy, "target": new, "edge_type": "relates"}),
    );
    r.call("uteke_graph", json!({}));
    r.call(
        "uteke_graph_remove_edge",
        json!({"source": deploy, "target": new}),
    );

    r.call(
        "uteke_doc_create",
        json!({"slug": "guide", "content": "# Guide\n\nHow we store orders"}),
    );
    r.call(
        "uteke_doc_create",
        json!({"slug": "guide/deploy", "title": "Deploy", "content": "Billing goes out weekly", "parent": "guide"}),
    );
    r.call(
        "uteke_doc_update",
        json!({"id": "guide", "title": "The guide"}),
    );
    r.call("uteke_doc_get", json!({"id_or_slug": "guide"}));
    r.call("uteke_doc_list", json!({}));
    r.call(
        "uteke_doc_search",
        json!({"query": "store orders", "mode": "fts"}),
    );
    r.call("uteke_doc_similar", json!({"text": "How we store orders"}));
    r.call("uteke_doc_move", json!({"id": "guide/deploy"}));

    for op in ["search", "list", "show", "similar"] {
        let args = match op {
            "search" => json!({"query": "deploy", "mode": "fts"}),
            "show" => json!({"slug": "deploy"}),
            "similar" => json!({"text": "deploy a service"}),
            _ => json!({"limit": 2}),
        };
        r.call(&format!("uteke_skill_{op}"), args);
    }

    r.call(
        "uteke_room_create",
        json!({"room_id": "ops", "title": "Operations"}),
    );
    r.call(
        "uteke_room_update",
        json!({"room_id": "ops", "description": "Runbooks"}),
    );
    r.call(
        "uteke_room_link_memory",
        json!({"memory_id": new, "room_id": "ops"}),
    );
    r.call(
        "uteke_room_memory_move",
        json!({"memory_id": deploy, "from_room": "backend", "to_room": "ops"}),
    );
    r.call(
        "uteke_room_add_document",
        json!({"room_id": "ops", "doc_slug": "guide"}),
    );
    r.call("uteke_room_list_documents", json!({"room_id": "ops"}));
    r.call("uteke_doc_list_rooms", json!({"doc_slug": "guide"}));
    r.call("uteke_room_list", json!({"name": "oper"}));
    r.call("uteke_room_memories", json!({"room_id": "backend"}));
    r.call(
        "uteke_room_recall",
        json!({"room_id": "ops", "query": "billing deploy"}),
    );
    r.call("uteke_room_search", json!({"query": "billing"}));
    r.call("uteke_room_stats", json!({"room_id": "ops"}));
    r.call("uteke_room_summary", json!({"room_id": "ops"}));
    r.call("uteke_room_summary_document", json!({"room_id": "ops"}));
    r.call("uteke_room_document", json!({"room_id": "ops"}));
    r.call(
        "uteke_room_remove_document",
        json!({"room_id": "ops", "doc_slug": "guide"}),
    );
    r.call(
        "uteke_room_rename",
        json!({"from": "ops", "to": "operations"}),
    );
    r.call("uteke_room_delete", json!({"room_id": "operations"}));

    r.call("uteke_tags_list", json!({}));
    r.call(
        "uteke_tags_rename",
        json!({"old_tag": "ops", "new_tag": "operations"}),
    );
    r.call("uteke_tags_delete", json!({"tag": "weekly"}));
    r.call(
        "uteke_namespace_rename",
        json!({"from": "side", "to": "aside"}),
    );
    r.call("uteke_stats", json!({}));
    r.call("uteke_context", json!({}));
    r.call("uteke_dream", json!({"phases": ["lint", "dedup"]}));
    r.call(
        "uteke_namespace_delete",
        json!({"name": "aside", "strategy": "deprecate"}),
    );
    r.call("uteke_doc_delete", json!({"id": "guide"}));
    r.call("uteke_verify", json!({}));
    r.call("uteke_repair", json!({}));
    r.call(
        "uteke_capture",
        json!({"session_id": "s", "role": "user", "content": "hello"}),
    );

    let listed: BTreeSet<String> =
        ask(&r.u, Access::Full, "tools/list", json!({}))["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect();
    let unused: Vec<_> = listed.difference(&r.used).collect();
    assert!(unused.is_empty(), "add a call for {unused:?}");

    // No arguments at all: the missing one is named, or the default is used.
    // The tools that change or rebuild the whole store were run above.
    for tool in &listed {
        r.call(tool, json!({}));
    }
    r.call("uteke_nothing", json!({}));
    check("tool-results.txt", &r.out);
}
