//! #1336 — name filter for `uteke_room_list`.
use super::*;

fn room(id: &str, title: Option<&str>) -> uteke_core::Room {
    uteke_core::Room {
        id: id.to_string(),
        title: title.map(str::to_string),
        namespace: "ns".to_string(),
        created_at: String::new(),
        updated_at: String::new(),
        description: None,
    }
}

fn ids(rooms: Vec<uteke_core::Room>) -> Vec<String> {
    rooms.into_iter().map(|r| r.id).collect()
}

fn sample() -> Vec<uteke_core::Room> {
    vec![
        room("gadio", None),
        room("project-gadio", None),
        room("project:gadio", Some("Gadio dev log")),
        room("uteke", Some("Memory engine")),
    ]
}

#[test]
fn matches_id_and_title_case_insensitively() {
    assert_eq!(
        ids(filter_rooms_by_name(sample(), Some("GADIO"))),
        ["gadio", "project-gadio", "project:gadio"]
    );
    // title-only match
    assert_eq!(
        ids(filter_rooms_by_name(sample(), Some("engine"))),
        ["uteke"]
    );
}

#[test]
fn blank_or_missing_name_keeps_everything() {
    assert_eq!(filter_rooms_by_name(sample(), None).len(), 4);
    assert_eq!(filter_rooms_by_name(sample(), Some("  ")).len(), 4);
}

#[test]
fn no_match_returns_empty_and_schema_advertises_name() {
    assert!(filter_rooms_by_name(sample(), Some("zzz")).is_empty());
    let tool = tool_room_list();
    assert!(tool["inputSchema"]["properties"]["name"].is_object());
    assert!(tool["inputSchema"]["properties"]["namespace"].is_object());
}
