//! Card identity, modifiers and the current state in each zone.
use super::*;
fn cost_mod(m: &CostModifier) -> Value {
    json!([m.modifier_id, s(m.mode.as_str()), m.amount, s(m.lifetime.duration().as_str()), oi(m.lifetime.player())])
}
fn stat_mod(m: &StatModifier) -> Value {
    json!([m.modifier_id, m.attack_delta, m.health_delta, s(m.lifetime.duration().as_str()), oi(m.lifetime.player())])
}
fn kw_mod(m: &KeywordModifier) -> Value {
    json!([s(m.keyword.as_str()), s(m.lifetime.duration().as_str()), oi(m.lifetime.player())])
}
fn rt_sorted(mask: crate::kw::RtMask) -> Value {
    strs(&crate::kw::rt_names_sorted(mask))
}
fn ops_list(v: &[Ops]) -> Value {
    Value::Array(v.iter().map(|g| Value::Array(g.iter().map(|o| op_fp(o)).collect())).collect())
}

pub fn deck_entry_fp(e: &DeckEntry) -> Value {
    match &e.mods {
        None => card(e.card),
        Some(m) => {
            let mut v = json!({
                "zone_type": "DeckCard",
                "definition": card(e.card),
                "current_cost": e.cost(),
                "attack": oi(e.attack()),
                "life": oi(e.life()),
                "cost_modifiers": Value::Array(m.cost_modifiers.iter().map(cost_mod).collect()),
                "stat_modifiers": Value::Array(m.stat_modifiers.iter().map(stat_mod).collect()),
            });
            if m.spellboost_count != 0 {
                v.as_object_mut().unwrap().insert("spellboost_count".into(), json!(m.spellboost_count));
            }
            v
        }
    }
}

pub fn hand_fp(c: &HandCard) -> Value {
    let mut v = json!({
        "zone_type": "HandCard",
        "definition": card(c.definition),
        "entity_id": c.entity_id,
        "current_cost": c.current_cost(),
        "spellboost_count": c.spellboost_count,
        "spellboost_cost_reduction": c.spellboost_cost_reduction(),
        "cannot_be_played": c.cannot_be_played(),
        "origin": s(c.origin.as_str()),
        "source_origin": origin(c.source_origin),
        "cost_modifiers": Value::Array(c.cost_modifiers.iter().map(cost_mod).collect()),
        "stat_modifiers": Value::Array(c.stat_modifiers.iter().map(stat_mod).collect()),
        "fused_material_ids": ints(&c.fused_material_ids),
        "fusion_used_turn": oi(c.fusion_used_turn),
        "evolutions_while_in_hand": c.evolutions_while_in_hand,
        "union_burst_gauge_bonus": c.union_burst_gauge_bonus,
        "effective_keywords": strs(&c.effective_keywords()),
        "printed_keyword_overrides": rt_sorted(c.definition.passive.excluded),
        "permanent_keywords": rt_sorted(c.permanent_keywords),
        "temporary_keywords": Value::Array(c.temporary_keywords.iter().map(kw_mod).collect()),
        "removed_keywords": rt_sorted(c.removed_keywords),
        "temporary_keyword_removals": Value::Array(c.temporary_keyword_removals.iter().map(|m| json!([s(m.keyword.as_str()), s(m.lifetime.duration().as_str()), m.lifetime.player()])).collect()),
        "granted_last_words": ops_list(&c.granted_last_words),
        "effect_destroy_immunity": c.effect_destroy_immunity,
    });
    // Pack 9/10 keys appear only when non-default (old fingerprints unchanged).
    if c.restore_removed_keywords != 0 {
        v.as_object_mut().unwrap().insert("restore_removed_keywords".into(), rt_sorted(c.restore_removed_keywords));
    }
    if c.last_words_removed {
        v.as_object_mut().unwrap().insert("last_words_removed".into(), json!(true));
    }
    // Visibility keys, also only when non-default. web_room rejects resuming a
    // room recorded by another native build (identity check), so fingerprints of
    // old logs need not match these.
    if c.public_known {
        v.as_object_mut().unwrap().insert("public_known".into(), json!(true));
    }
    if let Some(r) = &c.public_runtime {
        v.as_object_mut().unwrap().insert(
            "public_runtime".into(),
            json!([r.modifier_ids, r.spellboost, r.evolutions, r.union_bonus, r.tutor_source,]),
        );
        if let Some(step) = r.deck_step {
            v.as_object_mut().unwrap().insert("draw_step".into(), json!(step));
        }
        if r.uncertainty != Default::default() {
            v["hand_uncertainty"] = json!(r.uncertainty);
        }
        if r.abilities != Default::default() {
            let a = r.abilities;
            v.as_object_mut()
                .unwrap()
                .insert("public_hand_abilities".into(), json!([a.added, a.one_of, a.last_words_removed]));
        }
    }
    if let Some(src) = &c.copy_source {
        v.as_object_mut().unwrap().insert("copy_source".into(), copy_source_fp(src));
    }
    v
}

fn timings(mask: u8) -> Value {
    let mut v = vec![];
    // sorted by value: "opponent_turn" < "owner_turn"
    if mask & TIMING_OPPONENT != 0 {
        v.push(s("opponent_turn"));
    }
    if mask & TIMING_OWNER != 0 {
        v.push(s("owner_turn"));
    }
    Value::Array(v)
}

pub(super) fn history(h: &[(Str, Vec<i64>)]) -> Value {
    let mut v: Vec<&(Str, Vec<i64>)> = h.iter().collect();
    v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    Value::Array(v.iter().map(|(k, ids)| json!([s(k), ints(ids)])).collect())
}

pub fn board_fp(e: &BoardCard) -> Value {
    let mut m = Map::new();
    let (zt, def, eid, org, so, fused) = match e {
        BoardCard::Unit(u) => ("Unit", u.definition, u.entity_id, u.origin, u.source_origin, &u.fused_material_ids),
        BoardCard::Amulet(a) => ("Amulet", a.definition, a.entity_id, a.origin, a.source_origin, &a.fused_material_ids),
    };
    m.insert("zone_type".into(), s(zt));
    m.insert("definition".into(), card(def));
    m.insert("entity_id".into(), json!(eid));
    m.insert("origin".into(), s(org.as_str()));
    m.insert("source_origin".into(), origin(so));
    m.insert("fused_material_ids".into(), ints(fused));
    match e {
        BoardCard::Unit(u) => {
            let ins = |m: &mut Map<String, Value>, k: &str, v: Value| {
                m.insert(k.into(), v);
            };
            ins(&mut m, "attack", json!(u.attack));
            ins(&mut m, "health", json!(u.health));
            ins(&mut m, "max_health", json!(u.max_health));
            ins(&mut m, "base_attack", json!(u.base_attack));
            ins(&mut m, "base_health", json!(u.base_health));
            ins(&mut m, "can_attack", json!(u.can_attack));
            ins(&mut m, "attacks_remaining", json!(u.attacks_remaining));
            ins(&mut m, "attacks_per_turn", json!(u.attacks_per_turn()));
            ins(
                &mut m,
                "attack_capacity_modifiers",
                Value::Array(
                    u.attack_capacity_modifiers
                        .iter()
                        .map(|x| json!([x.attacks_per_turn, s(x.lifetime.duration().as_str()), oi(x.lifetime.player())]))
                        .collect(),
                ),
            );
            ins(&mut m, "evolved", json!(u.evolved));
            ins(&mut m, "super_evolved", json!(u.super_evolved));
            ins(&mut m, "super_evolved_turn", oi(u.super_evolved_turn));
            ins(&mut m, "rush_only", json!(u.rush_only));
            ins(&mut m, "barrier_charges", json!(u.barrier_charges));
            ins(&mut m, "ambush_active", json!(u.ambush_active));
            ins(&mut m, "summoned_this_turn", json!(u.summoned_this_turn));
            ins(&mut m, "permanent_keywords", rt_sorted(u.permanent_keywords));
            ins(&mut m, "temporary_keywords", Value::Array(u.temporary_keywords.iter().map(kw_mod).collect()));
            ins(&mut m, "removed_keywords", rt_sorted(u.removed_keywords));
            if u.restore_removed_keywords != 0 {
                ins(&mut m, "restore_removed_keywords", rt_sorted(u.restore_removed_keywords));
            }
            ins(
                &mut m,
                "temporary_keyword_removals",
                Value::Array(
                    u.temporary_keyword_removals
                        .iter()
                        .map(|x| {
                            json!([
                                s(x.keyword.as_str()),
                                s(x.lifetime.duration().as_str()),
                                x.lifetime.player(),
                                x.restore_barrier_charge,
                                x.restore_ambush
                            ])
                        })
                        .collect(),
                ),
            );
            ins(&mut m, "stat_modifiers", Value::Array(u.stat_modifiers.iter().map(stat_mod).collect()));
            ins(
                &mut m,
                "attack_restrictions",
                Value::Array(
                    u.attack_restrictions
                        .iter()
                        .map(|x| {
                            json!([s(x.restriction.as_str()), s(x.lifetime.duration().as_str()), oi(x.lifetime.player())])
                        })
                        .collect(),
                ),
            );
            ins(
                &mut m,
                "targeting_restrictions",
                Value::Array(
                    u.targeting_restrictions
                        .iter()
                        .map(|x| {
                            json!([s(x.restriction.as_str()), s(x.lifetime.duration().as_str()), oi(x.lifetime.player())])
                        })
                        .collect(),
                ),
            );
            ins(&mut m, "printed_abilities_removed", json!(u.printed_abilities_removed));
            ins(&mut m, "last_words_removed", json!(u.last_words_removed));
            ins(&mut m, "granted_last_words", ops_list(&u.granted_last_words));
            ins(&mut m, "effect_destroy_immunity", json!(u.effect_destroy_immunity));
            ins(&mut m, "turn_end_destroy_timings", timings(u.turn_end_destroy_timings));
            ins(&mut m, "turn_end_banish_timings", timings(u.turn_end_banish_timings));
            ins(
                &mut m,
                "granted_turn_end_abilities",
                Value::Array(
                    u.granted_turn_end_abilities
                        .iter()
                        .map(|g| {
                            json!([s(g.timing.as_str()), Value::Array(g.operations.iter().map(|o| op_fp(o)).collect())])
                        })
                        .collect(),
                ),
            );
            ins(&mut m, "random_choice_history", history(&u.random_choice_history));
        }
        BoardCard::Amulet(a) => {
            m.insert("countdown".into(), oi(a.countdown));
            m.insert("play_mode_id".into(), os(&a.play_mode_id));
            m.insert("earth_sigil_count".into(), json!(a.earth_sigil_count));
            m.insert("entered_turn".into(), json!(a.entered_turn));
            m.insert("activated_turn".into(), oi(a.activated_turn));
            m.insert("pending_destroy".into(), json!(a.pending_destroy));
            if a.clue_count != 0 || a.definition.has_ability(crate::kw::AbilityKeyword::Clue) {
                m.insert("clue_count".into(), json!(a.clue_count));
            }
        }
    }
    Value::Object(m)
}
