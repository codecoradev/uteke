//! The tool list the docs publish is the one the server answers (#1889): the
//! count and the names drift silently when a tool is added.

use std::collections::BTreeSet;
use std::path::PathBuf;

fn doc(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn registry() -> BTreeSet<String> {
    let u = uteke_core::Uteke::open_with_backend(":memory:", None).unwrap();
    let answer =
        uteke_mcp::handle_jsonrpc(&u, r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#).unwrap();
    let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
    answer["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn the_documented_tools_are_the_registry() {
    let tools = registry();
    let table: BTreeSet<String> = doc("mcp.md")
        .lines()
        .filter_map(|l| l.strip_prefix("| `uteke_")?.split_once('`'))
        .map(|(name, _)| format!("uteke_{name}"))
        .collect();
    let missing: Vec<_> = tools.difference(&table).collect();
    let gone: Vec<_> = table.difference(&tools).collect();
    assert!(
        missing.is_empty() && gone.is_empty(),
        "update the tool table in docs/mcp.md: missing {missing:?}, no longer a tool {gone:?}"
    );
    for (file, sentence) in [
        ("mcp.md", "Both transports expose the same "),
        ("docker.md", "Both transports serve the same "),
    ] {
        let text = doc(file);
        let (_, after) = text
            .split_once(sentence)
            .unwrap_or_else(|| panic!("docs/{file}: no sentence starting with {sentence:?}"));
        let shown = after.split(' ').next().unwrap();
        assert_eq!(
            shown,
            tools.len().to_string(),
            "update the tool count in docs/{file}"
        );
    }
}
