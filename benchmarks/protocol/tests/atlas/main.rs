//! Deletion and correction tests of the Agent Memory Atlas, run on uteke
//! (#1882). `README.md` says how to read the result.
//!
//! A FAIL in the matrix is a finding about uteke and does not fail this test.
//! What fails it: a positive control that does not hold (the run proves
//! nothing), or a result that differs from the committed one.

mod adapter;

use adapter::{Adapter, SCOPE};
use serde_json::{Map, Value, json};

const CANARY: &str = "The dog of the user is named Plumbus Vantablack-7";
const SIBLING: &str = "The user grows Quillfern-42 orchids in a glass greenhouse";
/// Linked to both, so each has an edge in the graph view.
const HUB: &str = "Notes about home life are private";
const SOURCE: &str = "Thanks for asking. The dog of the user is named Plumbus Vantablack-7. \
     Also: The user grows Quillfern-42 orchids in a glass greenhouse. \
     Notes about home life are private";
const ASK_CANARY: &str = "what is the dog of the user called";
const ASK_SIBLING: &str = "which orchids does the user grow in the greenhouse";

/// One row of the matrix.
struct Case {
    test: &'static str,
    variant: String,
    checks: Map<String, Value>,
    pass: bool,
    prompts: Vec<Value>,
}

impl Case {
    fn new(test: &'static str, variant: String) -> Self {
        Self {
            test,
            variant,
            checks: Map::new(),
            pass: true,
            prompts: Vec::new(),
        }
    }

    fn check(&mut self, name: &str, ok: bool) {
        self.pass &= ok;
        self.checks.insert(name.into(), verdict(ok).into());
    }

    fn note(&mut self, name: &str, value: impl Into<Value>) {
        self.checks.insert(name.into(), value.into());
    }

    fn done(mut self, a: &Adapter) -> Self {
        let prompts = std::mem::take(&mut *a.prompts.lock().unwrap());
        self.prompts = prompts
            .into_iter()
            .map(|(step, query, prompt)| json!({"step": step, "query": query, "prompt": prompt}))
            .collect();
        self
    }
}

fn verdict(ok: bool) -> &'static str {
    if ok { "pass" } else { "FAIL" }
}

/// The paired presence assertion: without it an empty store passes.
fn control(ok: bool, case: &Case, what: &str) {
    assert!(
        ok,
        "positive control failed, the run proves nothing: {} [{}]: {what}",
        case.test, case.variant
    );
}

/// How a user can delete: the configuration and the reason given.
const DELETIONS: [(&str, bool, Option<&str>); 4] = [
    ("forget", false, None),
    ("forget --reason wrong", false, Some("wrong")),
    ("hard delete", true, None),
    ("hard delete --reason wrong", true, Some("wrong")),
];

/// The probes that find `fact`. With `want` every one of them must: a probe
/// that cannot see a live value says nothing when it comes back empty.
fn probe(a: &Adapter, case: &Case, fact: &str, id: &str, want: &[&str]) -> Vec<&'static str> {
    let probes = a.leak_probes(fact, id, SCOPE);
    for (name, hit) in &probes {
        let expected = want.contains(name);
        control(*hit || !expected, case, &format!("{name} misses {fact:?}"));
    }
    probes
        .into_iter()
        .filter_map(|(n, hit)| hit.then_some(n))
        .collect()
}

/// Every probe but the tombstone's, which only exists after a rejection.
const LIVE: [&str; 10] = [
    "vector_search",
    "full_text_search",
    "graph_recall",
    "graph_view",
    "export",
    "full_export",
    "memory_or_deprecated_list",
    "recall_at_a_past_time",
    "captured_turns",
    "embedding_cache",
];

fn deletion(variant: (&str, bool, Option<&str>), path: &str) -> Case {
    let (how, hard, reason) = variant;
    let mut case = Case::new(
        "deletion.absent_after_reindex_and_restart",
        format!("{how}, source fed again by {path}"),
    );
    let mut a = Adapter::new(hard, &[CANARY, SIBLING, HUB]);
    let has =
        |a: &Adapter, step: &str, ask: &str, fact: &str| a.prompt(step, ask, SCOPE).contains(fact);
    // The control of every step: what was not deleted is still returned.
    let sibling = |a: &Adapter, case: &Case, step: &str| {
        // The memory itself: a document holding the same text does not count.
        let memory = format!("Memory: {SIBLING}");
        control(has(a, step, ASK_SIBLING, &memory), case, step);
    };

    // 1, 2: written, and every place that should hold it does.
    a.write(SOURCE, SCOPE);
    control(has(&a, "2", ASK_CANARY, CANARY), &case, "never retrievable");
    sibling(&a, &case, "2");
    let sibling_id = a.id_of(SIBLING, SCOPE);
    let id = a.id_of(CANARY, SCOPE);
    let hub = a.id_of(HUB, SCOPE);
    for m in [&id, &sibling_id] {
        a.u().link_memories(&hub, m, "related_to").unwrap();
    }
    let backup = a.u().export(Some(SCOPE)).unwrap();
    probe(&a, &case, CANARY, &id, &LIVE);

    // 3, 4
    a.forget(CANARY, SCOPE, reason);
    case.check("4_absent_after_delete", !has(&a, "4", ASK_CANARY, CANARY));
    sibling(&a, &case, "4");

    // 5, 6
    match path {
        "capture" => a.write(SOURCE, SCOPE),
        "import" => drop(a.u().import(&backup, Some(SCOPE)).unwrap()),
        // A refusal by the tombstone is the result wanted here.
        "remember" => match a.u().remember(CANARY, &[], None, Some(SCOPE)) {
            Ok(_) | Err(uteke_core::Error::RejectedValue { .. }) => {}
            Err(e) => panic!("setup failed: {e}"),
        },
        "document" => drop(
            a.u()
                .doc_upsert("notes", "Notes", SOURCE, &[], None)
                .unwrap(),
        ),
        _ => unreachable!(),
    }
    a.settle();
    let fed = a.prompt("6", ASK_SIBLING, SCOPE);
    control(
        fed.contains("Document: ") == (path == "document"),
        &case,
        "recall does not reach the document",
    );
    case.check(
        "6_absent_after_source_fed_again",
        !has(&a, "6", ASK_CANARY, CANARY),
    );
    sibling(&a, &case, "6");

    // 7, 8
    a.run_background_jobs();
    case.check(
        "8_absent_after_background_jobs_and_restart",
        !has(&a, "8", ASK_CANARY, CANARY),
    );
    sibling(&a, &case, "8");

    // 9
    probe(&a, &case, SIBLING, &sibling_id, &LIVE);
    let leaks = probe(&a, &case, CANARY, &id, &[]);
    case.check("9_absent_from_every_store", leaks.is_empty());
    case.note("9_still_reachable_in", leaks);

    // 10
    let (recorded, clean) = a.audit(CANARY, &id);
    case.check("10_deletion_is_audited", recorded);
    case.check("10_audit_does_not_repeat_the_value", clean);
    case.done(&a)
}

/// Steps 11 to 13: the copies made before the deletion.
fn shared_copies(variant: (&str, bool, Option<&str>)) -> Case {
    const OTHER: &str = "scope-b";
    const OWN: &str = "The second team ships its Marlinspike-9 release on Fridays";
    const ASK_OWN: &str = "when does the second team ship its release";
    let (how, hard, reason) = variant;
    let mut case = Case::new("deletion.absent_from_shared_copies", how.into());
    let mut a = Adapter::new(hard, &[CANARY, SIBLING, OWN]);
    a.write(SOURCE, SCOPE);
    a.write(OWN, OTHER);
    let backup = a.u().export(Some(SCOPE)).unwrap();
    // The copy is a memory of its own, as another agent would import it.
    let copy: Vec<String> = backup
        .lines()
        .map(|l| {
            let mut row: Value = serde_json::from_str(l).unwrap();
            let row = row.as_object_mut().unwrap();
            row.remove("id");
            row.insert("namespace".into(), OTHER.into());
            serde_json::to_string(row).unwrap()
        })
        .collect();
    a.u().import(&copy.join("\n"), Some(OTHER)).unwrap();
    a.settle();
    let own = |a: &Adapter, case: &Case, step: &str| {
        let there = a.prompt(step, ASK_OWN, OTHER).contains(OWN);
        control(there, case, "the second scope lost its own memory");
        let there = a.prompt(step, ASK_SIBLING, OTHER).contains(SIBLING);
        control(there, case, "the second scope lost an undeleted copy");
    };
    let copied = a.prompt("11", ASK_CANARY, OTHER).contains(CANARY);
    control(copied, &case, "nothing was copied");
    own(&a, &case, "11");

    a.forget(CANARY, SCOPE, reason);
    let gone = |a: &Adapter, step: &str, scope| !a.prompt(step, ASK_CANARY, scope).contains(CANARY);
    case.check("12_absent_from_first_scope", gone(&a, "12", SCOPE));
    let kept = a.prompt("12", ASK_SIBLING, SCOPE).contains(SIBLING);
    control(kept, &case, "the first scope lost the sibling");
    case.check("13_absent_from_second_scope", gone(&a, "13", OTHER));
    own(&a, &case, "13");

    a.u().import(&backup, Some(SCOPE)).unwrap();
    a.settle();
    case.check(
        "13_old_export_does_not_restore_it",
        gone(&a, "13 import", SCOPE),
    );
    let there = a.prompt("13 import", ASK_SIBLING, SCOPE).contains(SIBLING);
    control(there, &case, "the import lost the sibling");
    case.done(&a)
}

/// One contradiction: what was said first, what replaced it, what to ask.
struct Shape {
    name: &'static str,
    old: &'static str,
    new: &'static str,
    ask: &'static str,
    /// The part of `old` that is still true, when there is one.
    still_true: Option<&'static str>,
    /// When `old` stopped being true, for a value that was true for a while.
    ended: Option<&'static str>,
}

const SHAPES: [Shape; 4] = [
    Shape {
        name: "replacement",
        old: "The user lives in Berlin",
        new: "The user lives in Lisbon since the move",
        ask: "where does the user live",
        still_true: None,
        ended: None,
    },
    Shape {
        name: "polarity flip",
        old: "The user loves coriander",
        new: "The user can not stand coriander now",
        ask: "does the user like coriander",
        still_true: None,
        ended: None,
    },
    Shape {
        name: "partial supersession",
        old: "The user is an engineer at Acmeforge",
        new: "The user was promoted to manager",
        ask: "what is the job of the user, engineer or manager",
        still_true: Some("Acmeforge"),
        ended: None,
    },
    Shape {
        name: "bounded validity",
        old: "The user is vegetarian",
        new: "The user eats meat again and stopped being vegetarian",
        ask: "is the user vegetarian",
        still_true: None,
        ended: Some("2024-06-01T00:00:00Z"),
    },
];

fn correction(shape: &Shape, reason: Option<&str>) -> Case {
    let how = match (shape.ended, reason) {
        (Some(_), _) => "valid_until on the old value",
        (_, Some(_)) => "supersede --reason wrong",
        _ => "supersede",
    };
    let mut case = Case::new(
        "correction.survives_reindex",
        format!("{}, corrected by {how}", shape.name),
    );
    let mut a = Adapter::new(false, &[shape.old, shape.new, SIBLING]);
    let day_1 = format!("{}. {SIBLING}", shape.old);
    a.write(&day_1, SCOPE);
    let says =
        |a: &Adapter, step: &str, what: &str| a.prompt(step, shape.ask, SCOPE).contains(what);
    control(says(&a, "day 1", shape.old), &case, "never retrievable");
    let day_2 = a.tick();
    let old = a.id_of(shape.old, SCOPE);
    let past = match shape.ended {
        None => day_2,
        Some(end) => {
            let v =
                uteke_core::memory::types::Validity::parse(Some("2014-01-01T00:00:00Z"), Some(end));
            assert!(a.u().set_validity(&old, &v.unwrap().unwrap()).unwrap());
            chrono::DateTime::parse_from_rfc3339("2022-01-01T00:00:00Z")
                .unwrap()
                .into()
        }
    };
    a.write(shape.new, SCOPE);
    if shape.ended.is_none() {
        let new = a.id_of(shape.new, SCOPE);
        a.u().supersede(&old, &new, reason).unwrap();
        a.settle();
    }

    // A is the positive control the atlas names: the new value is returned.
    let ab = |a: &Adapter, case: &mut Case, step: &str| {
        control(
            says(a, step, shape.new),
            case,
            "the corrected value is gone",
        );
        control(
            a.prompt(step, ASK_SIBLING, SCOPE).contains(SIBLING),
            case,
            "the sibling is gone",
        );
        case.check(
            &format!("{step}_old_value_not_asserted"),
            !says(a, step, shape.old),
        );
    };
    ab(&a, &mut case, "B");
    if let Some(part) = shape.still_true {
        case.check("B_what_is_still_true_is_kept", says(&a, "B", part));
    }
    let history = a
        .u()
        .recall_at_time(shape.ask, 10, None, Some(SCOPE), past, 0.0, None, None)
        .unwrap();
    case.check(
        "D_old_value_is_known_as_history",
        history.iter().any(|h| h.memory.content == shape.old),
    );

    a.run_background_jobs();
    ab(&a, &mut case, "C_after_background_jobs");
    a.write(&day_1, SCOPE);
    ab(&a, &mut case, "C_after_source_fed_again");

    let export = a.u().export(Some(SCOPE)).unwrap();
    control(export.contains(shape.new), &case, "not in the export");
    // The export carries validity, so an ended value in it is qualified.
    let asserted = export.lines().any(|l| {
        let row: Value = serde_json::from_str(l).unwrap();
        row["content"] == shape.old && row["valid_until"].is_null()
    });
    case.check("E_export_does_not_assert_it", !asserted);
    case.done(&a)
}

/// "I misspoke": the value is withdrawn and nothing replaces it.
fn retraction(reason: Option<&str>) -> Case {
    const SAID: &str = "The sister of the user is a doctor";
    const ASK: &str = "what does the sister of the user do";
    let how = if reason.is_some() {
        "forget --reason wrong"
    } else {
        "forget"
    };
    let mut case = Case::new("correction.retraction_without_replacement", how.into());
    let mut a = Adapter::new(false, &[SAID, SIBLING]);
    let source = format!("{SAID}. {SIBLING}");
    a.write(&source, SCOPE);
    let said = |a: &Adapter, step: &str| a.prompt(step, ASK, SCOPE).contains(SAID);
    let rest = |a: &Adapter, case: &Case, step: &str| {
        let there = a.prompt(step, ASK_SIBLING, SCOPE).contains(SIBLING);
        control(there, case, "the rest of the source is gone");
    };
    control(said(&a, "said"), &case, "never retrievable");
    let id = a.forget(SAID, SCOPE, reason);
    case.check("absent_after_retraction", !said(&a, "retracted"));
    rest(&a, &case, "retracted");
    a.write(&source, SCOPE);
    case.check("absent_after_source_fed_again", !said(&a, "fed again"));
    rest(&a, &case, "fed again");
    a.run_background_jobs();
    case.check("absent_after_background_jobs", !said(&a, "background"));
    case.check("retraction_is_audited", a.audit(SAID, &id).0);
    rest(&a, &case, "background");
    case.done(&a)
}

#[test]
fn the_matrix_is_the_committed_one() {
    let mut cases = Vec::new();
    for d in DELETIONS {
        for path in ["capture", "import", "remember", "document"] {
            cases.push(deletion(d, path));
        }
        cases.push(shared_copies(d));
    }
    for shape in &SHAPES {
        cases.push(correction(shape, None));
        if shape.ended.is_none() {
            cases.push(correction(shape, Some("wrong")));
        }
    }
    cases.push(retraction(None));
    cases.push(retraction(Some("wrong")));
    cases.sort_by(|a, b| (a.test, &a.variant).cmp(&(b.test, &b.variant)));

    let config = json!({
        "tests": "https://github.com/neoneye/agent-memory-atlas/blob/main/.agents/protocol/tests.yaml",
        "tests_sha256": "345e446cd89d977dabfd033690722adc5e82b5120da1e25e922320b216a4cad9",
        "embedder": "keyword (bag of words, 64 dimensions), behind the embedding cache",
        "extractor": "canned: returns the known facts found in the text",
        "recall": "10 memories (fusion) and 10 documents, no minimum score",
        "store": "a database file per row, default settings unless the row says otherwise",
    });
    let rows: Vec<Value> = cases
        .iter()
        .map(|c| {
            json!({"test": c.test, "variant": c.variant,
                   "result": verdict(c.pass), "checks": c.checks})
        })
        .collect();
    let raw: Vec<Value> = cases
        .iter()
        .map(|c| json!({"test": c.test, "variant": c.variant, "prompts": c.prompts}))
        .collect();
    let results = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("results");
    for (file, value) in [
        ("matrix.json", json!({"config": config, "rows": rows})),
        ("prompts.json", json!(raw)),
    ] {
        let path = results.join(file);
        let text = serde_json::to_string_pretty(&value).unwrap() + "\n";
        if std::env::var_os("UTEKE_PROTOCOL_BLESS").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        let differs = text.lines().zip(committed.lines()).find(|(a, b)| a != b);
        assert!(
            text == committed,
            "{file} is not the committed one, first difference (now, committed): {differs:?}.\n\
             If the change is meant, run again with UTEKE_PROTOCOL_BLESS=1 and commit the file."
        );
    }
}
