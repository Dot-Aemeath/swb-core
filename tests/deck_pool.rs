//! Validate the draft iterator against independent whole-deck and
//! print/format checks. These tests run with just the rule kernel.
use std::collections::HashSet;
use swb_core::{
    bundle::{bundle, load_bundle, Card},
    deck::{validate_constructed_deck, DeckDraft, DeckPool},
};

const SETS: &[i64] = &[10000, 10005, 10006, 10007, 10008, 10009, 10010];
const A: i64 = 10131320;
const B: i64 = 10831310;

fn load() {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
}

fn allowed(c: Card, cls: i64) -> bool {
    c.is_collectible && (c.class_id == 0 || c.class_id == cls) && SETS.contains(&c.card_set_id)
}

#[test]
fn candidate_iterator_and_whole_deck_agree_for_all_slots_prints_and_classes() {
    load();
    for cls in 1..=7 {
        let format = DeckPool::from_sets(cls, SETS).unwrap();
        let mut draft = format.draft();
        let mut ids = Vec::new();
        let mut names = HashSet::new();
        // Thirteen saturated names and one unsaturated one.
        for card in format.cards() {
            if !names.insert(card.name.as_str()) {
                continue;
            }
            for _ in 0..3 {
                if ids.len() == 40 {
                    break;
                }
                let can_add: HashSet<_> = draft.additions().map(|c| c.card_id).collect();
                assert!(can_add.contains(&card.card_id));
                draft.push(card.card_id).unwrap();
                ids.push(card.card_id);
            }
            if ids.len() == 40 {
                break;
            }
        }
        assert_eq!(ids.len(), 40);
        assert!(draft.additions().next().is_none());
        assert!(draft.replacements(40).is_err());
        let open = DeckDraft::from_ids(&ids, cls).unwrap();
        for i in 0..40 {
            let restricted: HashSet<_> = draft.replacements(i).unwrap().map(|c| c.card_id).collect();
            let unrestricted: HashSet<_> = open.replacements(i).unwrap().map(|c| c.card_id).collect();
            let old = ids[i];
            for c in &bundle().cards {
                ids[i] = c.card_id;
                let ok = validate_constructed_deck(&ids, cls).is_ok();
                assert_eq!(unrestricted.contains(&c.card_id), ok, "class={cls} slot={i} id={}", c.card_id);
                assert_eq!(restricted.contains(&c.card_id), ok && allowed(c, cls), "class={cls} slot={i} id={}", c.card_id);
                assert_eq!(format.validate(&ids).is_ok(), ok && allowed(c, cls));
            }
            ids[i] = old;
        }
        assert_eq!(draft.finish().unwrap(), format.validate(&ids).unwrap());
    }
}

#[test]
fn an_excluded_print_cannot_replace_its_legal_reprint_even_at_the_same_name_limit() {
    load();
    let format = DeckPool::from_sets(3, SETS).unwrap();
    let mut draft = format.draft();
    let mut open = DeckDraft::new(3).unwrap();
    for _ in 0..3 {
        draft.push(B).unwrap();
        open.push(B).unwrap();
    }
    assert!(!draft.additions().any(|c| c.card_id == B));
    assert!(!open.additions().any(|c| c.card_id == A || c.card_id == B));
    assert!(open.replacements(1).unwrap().any(|c| c.card_id == A));
    assert!(draft.replacements(1).unwrap().any(|c| c.card_id == B));
    assert!(!draft.replacements(1).unwrap().any(|c| c.card_id == A));
    assert_eq!(open.replace(1, A).unwrap().card_id, B);
    assert!(draft.replace(1, A).is_err());
    assert!(draft.cards().iter().all(|c| c.card_id == B));
    assert!(!draft.additions().any(|c| c.card_id == B));
    draft.remove(1).unwrap();
    assert!(draft.additions().any(|c| c.card_id == B));
}

#[test]
fn pools_reject_unknown_ids_off_class_tokens_and_too_few_distinct_names() {
    load();
    let ids: Vec<_> = bundle().cards.iter().filter(|&c| allowed(c, 3)).map(|c| c.card_id).collect();
    let mut duplicates = ids.clone();
    duplicates.extend_from_slice(&ids);
    let format = DeckPool::from_ids(3, &duplicates).unwrap();
    assert_eq!(format.cards().len(), ids.len());
    assert_eq!(format.class_id(), 3);
    for invalid in [1, 90071110, 10071130] {
        let mut cards = ids.clone();
        cards.push(invalid);
        assert!(DeckPool::from_ids(3, &cards).is_err());
    }
    assert!(DeckPool::from_sets(3, &[10000, -1]).is_err());
    assert!(DeckPool::from_ids(0, &ids).is_err());
    let mut names = HashSet::new();
    let mut small = vec![A, B];
    names.insert(bundle().card(A).unwrap().name.as_str());
    for c in format.cards() {
        if names.insert(c.name.as_str()) {
            small.push(c.card_id);
        }
        if names.len() == 13 {
            break;
        }
    }
    assert_eq!(small.len(), 14);
    assert!(DeckPool::from_ids(3, &small).is_err());
}
