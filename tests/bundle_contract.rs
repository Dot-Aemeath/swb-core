//! Parsing a candidate is separate from binding process-global references.
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Barrier;
use swb_core::bundle::{bundle, inspect_bundle, is_loaded, load_bundle};
use swb_core::refs::{OpRef, Ops};

const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json");

/// Independent JSON walk. It knows no table names or nested branch fields.
fn input_counts(v: &Value, depth: usize, kinds: &mut BTreeMap<String, usize>, depths: &mut BTreeMap<usize, usize>) {
    match v {
        Value::Array(a) => {
            for child in a {
                input_counts(child, depth, kinds, depths)
            }
        }
        Value::Object(obj) => {
            let mut d = depth;
            if let (Some(Value::String(name)), Some(_)) = (obj.get("kind"), obj.get("target")) {
                d += 1;
                *kinds.entry(name.clone()).or_default() += 1;
                *depths.entry(d).or_default() += 1;
            }
            for child in obj.values() {
                input_counts(child, d, kinds, depths);
            }
        }
        _ => {}
    }
}

fn installed(ops: &Ops, seen: &mut BTreeMap<String, usize>) {
    assert!(matches!(ops, Ops::S(_)));
    for op in ops.iter() {
        assert!(matches!(op, OpRef::S(_)));
        *seen.entry(op.kind.as_str().to_string()).or_default() += 1;
        for branch in op.branches() {
            installed(branch, seen);
        }
    }
}

#[test]
fn inspection_concurrent_installation_and_every_nested_branch_agree() {
    assert!(!is_loaded());
    let report = inspect_bundle(PATH).unwrap();
    assert!(!is_loaded());
    let mut kinds = BTreeMap::new();
    let mut depths = BTreeMap::new();
    let doc = serde_json::from_slice(&std::fs::read(PATH).unwrap()).unwrap();
    input_counts(&doc, 0, &mut kinds, &mut depths);
    assert_eq!(report.operations, kinds.values().sum::<usize>());
    assert_eq!(report.depths, depths);
    assert_eq!(report.max_depth, *depths.last_key_value().unwrap().0);
    assert_eq!(report.kinds.len(), kinds.len());
    for (k, n) in &report.kinds {
        assert_eq!(kinds[*k], *n);
    }
    let gate = Barrier::new(8);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                gate.wait();
                let loaded = load_bundle(PATH).unwrap();
                assert!(std::ptr::eq(loaded, bundle()));
                assert_eq!(loaded.source_sha256, report.source_sha256);
            });
        }
    });
    let b = bundle();
    assert_eq!(b.rules_sha256, report.rules_sha256);
    let mut actual = BTreeMap::new();
    for ops in b.rules.values() {
        installed(ops, &mut actual);
    }
    for x in b.play_modes.values().flatten() {
        installed(&x.operations, &mut actual);
    }
    for x in b.listener_defs.values().flatten() {
        installed(&x.operations, &mut actual);
    }
    for x in b.union_burst_defs.values().flatten() {
        installed(&x.operations, &mut actual);
    }
    for e in b.emblem_defs.values() {
        for ops in [&e.on_gain, &e.on_expire, &e.last_words] {
            installed(ops, &mut actual);
        }
        for x in &e.triggers {
            installed(&x.operations, &mut actual);
        }
    }
    assert_eq!(actual, kinds);
    assert_eq!(inspect_bundle(PATH).unwrap(), report);
    assert!(std::ptr::eq(b, bundle()));
}

/// A future rule can gate a random branch or its condition on the
/// listener counter. All such uses must retain the counter in public keys.
#[test]
fn nested_random_programs_preserve_activation_progress() {
    use serde_json::json;
    use swb_core::types::CardListenerDefinition;
    let hit = json!({"type":"listener_activation_count_equals","value":2});
    let inner = json!({"kind":"damage_leader","target":"own_leader","amount":1,"conditions":[hit]});
    for outer in [
        json!({"kind":"random_choice","target":"own_leader","random_choice_options":[{"option_id":"one","label":"pick","operations":[inner]}]}),
        json!({"kind":"random_choice","target":"own_leader","random_choice_options":[{"option_id":"two","label":"pick","conditions":[hit]}]}),
        json!({"kind":"random_distribute","target":"own_leader","random_distribution_operations":[[inner]]}),
        json!({"kind":"conditional","target":"own_leader","then_operations":[inner]}),
    ] {
        let listener: CardListenerDefinition = serde_json::from_value(json!({
            "card_id":999956,"event":"turn_ended","zone":"board","operations":[outer]
        }))
        .unwrap();
        assert!(listener.tracks_progress(), "{outer}");
    }
    let simple: CardListenerDefinition = serde_json::from_value(json!({
        "card_id":999956,"event":"turn_ended","zone":"board",
        "operations":[{"kind":"damage_leader","target":"own_leader","amount":1}]
    }))
    .unwrap();
    assert!(!simple.tracks_progress());
}
