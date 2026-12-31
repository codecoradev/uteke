use super::decode_remember_args;
use serde_json::json;

#[test]
fn an_omitted_type_is_left_to_inference_and_author_stays_raw() {
    let r = decode_remember_args(&json!({"content": "x"})).unwrap();
    assert_eq!(r.memory_type, None);
    assert_eq!(r.metadata, None);
    assert_eq!(r.author, None);
    assert_eq!(r.room, None);
}

#[test]
fn blank_content_a_non_string_type_and_odd_tags_are_errors() {
    assert_eq!(
        decode_remember_args(&json!({"content": "  "})).unwrap_err(),
        "Validation error: Content must not be empty"
    );
    assert_eq!(
        decode_remember_args(&json!({"content": "x", "type": 5})).unwrap_err(),
        "Invalid 'type': expected a string"
    );
    assert_eq!(
        decode_remember_args(&json!({"content": "x", "tags": ["a", 1]})).unwrap_err(),
        "Invalid 'tags': expected an array of strings"
    );
    assert!(
        decode_remember_args(&json!({"content": "x", "bogus": true}))
            .unwrap_err()
            .starts_with("Unknown argument 'bogus'. Supported: author, ")
    );
}

#[test]
fn an_unknown_type_is_refused_before_any_write() {
    let e = decode_remember_args(&json!({"content": "x", "type": "bogus"})).unwrap_err();
    assert!(e.starts_with("Unknown memory type 'bogus'"), "{e}");
}

#[test]
fn missing_content_message_is_unchanged() {
    assert_eq!(
        decode_remember_args(&json!({"tags": ["a"]})).unwrap_err(),
        "Missing 'content'"
    );
}
