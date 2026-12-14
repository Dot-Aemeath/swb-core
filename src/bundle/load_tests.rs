use super::*;

fn input() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap()
}

#[test]
fn payload_integrity_is_separate_from_file_identity() {
    let text = input();
    let mut doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    let amount = &mut doc["rules"][0]["operations"][0]["amount"];
    *amount = serde_json::Value::from(amount.as_i64().unwrap() + 8);
    let bad = doc.to_string();
    let err = Verified::parse(&bad).err().expect("changed rules must not load");
    assert!(err.contains("rules_sha256 mismatch"), "{err}");
    doc["rules_sha256"] = serde_json::Value::String(payload_digest(&bad).unwrap());
    let edited = Verified::parse(&doc.to_string()).unwrap();
    let base = Verified::parse(&text).unwrap();
    assert_ne!(edited.raw.rules_sha256, base.raw.rules_sha256);
    let spaced = Verified::parse(&format!(" {text}\n")).unwrap();
    assert_eq!(base.raw.rules_sha256, spaced.raw.rules_sha256);
    assert_ne!(base.source_sha256, spaced.source_sha256);
}

#[test]
fn misspelled_parameters_do_not_fall_back_to_defaults() {
    let mut doc: serde_json::Value = serde_json::from_str(&input()).unwrap();
    let obj = doc["rules"][0]["operations"][0].as_object_mut().unwrap();
    let old = obj.remove("amount").unwrap();
    obj.insert("amout".to_owned(), old);
    doc["rules_sha256"] = serde_json::Value::String(payload_digest(&doc.to_string()).unwrap());
    let err = Verified::parse(&doc.to_string()).err().unwrap();
    assert!(err.contains("unknown field") && err.contains("amout"), "{err}");
}

#[test]
fn unbound_programs_keep_owned_storage() {
    let mut candidate = Verified::parse(&input()).unwrap();
    candidate.raw.programs(|ops| {
        if !ops.is_empty() {
            assert!(matches!(ops, Ops::A(_)));
            assert!(ops.iter().all(|op| matches!(op, OpRef::A(_))));
        }
    });
}
