//! Player state, private histories and death batches. Offline only.
use super::*;
pub(super) fn fusion_fp(m: &FusionMaterial) -> Value {
    let mut v = vec![
        card(m.definition),
        json!(m.entity_id),
        json!(m.owner),
        json!(m.consumed_sequence),
        json!(m.fused_into_entity_id),
        s(m.origin.as_str()),
        origin(m.source_origin),
        ints(&m.inherited_material_ids),
    ];
    // Visibility entries only when non-default.
    if m.public_known || m.copy_source.is_some() {
        v.push(json!(m.public_known));
        v.push(m.copy_source.as_ref().map_or(Value::Null, |s| copy_source_fp(s)));
    }
    if m.fused_into_card_id != 0 {
        v.push(json!({"fused_into_card_id": m.fused_into_card_id}));
    }
    Value::Array(v)
}

pub(super) fn copy_source_fp(s: &CopySource) -> Value {
    let mut value = json!([
        Value::Array(s.candidates.iter().map(|d| card(d)).collect()),
        s.modifier_floor,
        s.public_boosts,
        s.evolutions_base,
    ]);
    if let Some(amount) = s.folded_discount {
        value.as_array_mut().unwrap().push(json!({"folded_discount":amount}));
    }
    if !s.candidate_exits.is_empty() {
        value.as_array_mut().unwrap().push(json!({"candidate_exits":s.candidate_exits}));
    }
    if s.exact_enemy_copy || !s.candidate_runtime.is_empty() {
        let runtime: Vec<_> = s.candidate_runtime.iter().map(|r| crate::projection::LiveCopyRuntime::view(r, 0)).collect();
        value.as_array_mut().unwrap().push(json!({"exact_enemy_copy":s.exact_enemy_copy,"candidate_runtime":runtime}));
    }
    if s.anonymous_slot {
        value.as_array_mut().unwrap().push(Value::Bool(true));
        if let Some(n) = s.anonymous_width {
            value.as_array_mut().unwrap().push(json!({"anonymous_width": n}));
        }
    }
    if let Some(owner) = s.candidate_owner {
        value.as_array_mut().unwrap().push(json!({"candidate_owner": owner}));
    }
    if !s.known_before.is_empty() {
        value.as_array_mut().unwrap().push(json!({"known_before": s.known_before}));
    }
    match s.selection {
        CopySelection::Independent => {}
        CopySelection::Group(id) => value.as_array_mut().unwrap().push(json!({"group": id})),
        CopySelection::Slot(id) => value.as_array_mut().unwrap().push(json!({"slot": id})),
    }
    value
}

pub(super) fn graveyard_fp(g: &GraveyardCard) -> Value {
    json!([
        card(g.definition),
        g.entity_id,
        g.owner,
        g.entered_sequence,
        s(g.entry_cause),
        g.derived,
        s(g.origin.as_str()),
        g.token,
        origin(g.source_origin)
    ])
}

pub(super) fn destroyed_follower_fp(r: &DestroyedFollowerRecord) -> Value {
    json!([
        card(r.definition),
        r.owner,
        r.death_sequence,
        s(r.cause.as_str()),
        r.derived,
        r.token,
        s(r.origin.as_str()),
        origin(r.source_origin),
        r.destroyed_turn
    ])
}

pub(super) fn destroyed_amulet_fp(r: &DestroyedAmuletRecord) -> Value {
    json!([
        card(r.definition),
        r.owner,
        r.death_sequence,
        s(r.cause.as_str()),
        r.derived,
        r.token,
        s(r.origin.as_str()),
        origin(r.source_origin),
        r.destroyed_turn,
        os(&r.play_mode_id),
        oi(r.summon_countdown)
    ])
}

pub(super) fn follower_entry_fp(r: &FollowerEntryRecord) -> Value {
    json!([card(r.definition), r.owner, r.entry_sequence, r.entered_turn, s(r.entry_cause)])
}

pub fn death_record_fp(r: Option<&DeathRecord>) -> Value {
    let r = match r {
        None => return Value::Null,
        Some(r) => r,
    };
    let mut kws: Vec<&str> = r.effective_keywords.iter().map(|k| &**k).collect();
    kws.sort();
    let mut value = json!([
        r.owner,
        r.entity_id,
        r.card_id,
        s(&r.card_name),
        s(&r.card_type),
        card(r.definition),
        s(r.cause.as_str()),
        oi(r.source_player),
        oi(r.source_entity_id),
        r.board_position,
        r.allows_last_words,
        strs(&kws),
        oi(r.attack),
        oi(r.health),
        r.evolved,
        r.super_evolved,
        Value::Array(r.granted_last_words.iter().flat_map(|g| g.iter().map(|o| op_fp(o))).collect())
    ]);
    // The extra field distinguishes a granted-only record without changing old fingerprints.
    if r.allows_last_words != r.allows_printed_last_words {
        value.as_array_mut().unwrap().push(json!(r.allows_printed_last_words));
    }
    value
}

pub fn death_batch_fp(b: Option<&DeathBatch>) -> Value {
    match b {
        None => Value::Null,
        Some(b) => json!([b.batch_id, Value::Array(b.records.iter().map(|r| death_record_fp(Some(r))).collect())]),
    }
}

fn emblem_fp(e: &EmblemInstance) -> Value {
    let mut ac = e.activation_counts.clone();
    ac.sort();
    let mut once = e.once_per_turn_used.clone();
    once.sort();
    json!({
        "emblem_id": s(&e.emblem_id),
        "definition": s(&e.definition.emblem_id),
        "entity_id": e.entity_id,
        "controller": e.controller,
        "created_sequence": e.created_sequence,
        "countdown": oi(e.countdown),
        "countdown_before": oi(e.countdown_before),
        "activation_counts": Value::Array(ac.iter().map(|(k, v)| json!([k, v])).collect()),
        "random_choice_history": history(&e.random_choice_history),
        "once_per_turn_used": ints(&once),
    })
}

fn faith_fp(f: &FaithInstance) -> Value {
    json!([
        s(f.faith_id()),
        f.source_card_id(),
        f.entity_id,
        f.controller,
        f.created_sequence,
        f.value,
        f.definition.initial_value,
        Value::Array(
            f.definition
                .triggers
                .iter()
                .map(|t| json!([s(t.trigger.as_str()), t.amount, event_filter_fp(t.event_filter.as_ref())]))
                .collect()
        ),
        Value::Array(
            f.granted_abilities
                .iter()
                .map(|a| json!([
                    s(&a.ability_id),
                    s(a.trigger.as_str()),
                    a.granted_sequence,
                    Value::Array(a.operations.iter().map(|o| op_fp(o)).collect())
                ]))
                .collect()
        ),
        f.next_granted_ability_sequence,
        f.mode_selection_bonus
    ])
}

pub(super) fn player_fp(e: &Engine, p: &PlayerState) -> Value {
    let mut m = json!({
        "class_id": p.class_id,
        "class_name": s(&p.class_name),
        "health": p.health,
        "max_health": p.max_health,
        "max_mana": p.max_mana,
        "mana": p.mana,
        "extra_pp_available": p.extra_pp_available,
        "extra_pp_uses": p.extra_pp_uses,
        "extra_pp_refresh_done": p.extra_pp_refresh_done,
        "extra_pp_active_turn": oi(p.extra_pp_active_turn),
        "fatigue": p.fatigue,
        "empty_deck_outcome": s(p.empty_deck_outcome.as_str()),
        "evolution_points": p.evolution_points,
        "super_evolution_points": p.super_evolution_points,
        "turns_started": p.turns_started,
        "evolved_this_turn": p.evolved_this_turn,
        "super_evolved_this_turn": p.super_evolved_this_turn,
        "followers_evolved_this_match": p.followers_evolved_this_match,
        "cards_played_this_turn": p.cards_played_this_turn,
        "played_card_base_costs": Value::Array(p.plays.base_costs().map(Value::from).collect()),
        "follower_attacks_this_turn": p.follower_attacks_this_turn,
        "followers_destroyed_this_turn": p.followers_destroyed_this_turn,
        "cooperation": p.cooperation,
        "shadows": p.shadows,
        "leader_barrier_charges": p.leader_barrier_charges,
        "leader_damage_modifiers": Value::Array(p.leader_damage_modifiers.iter().map(|x| json!([
            x.modifier_id, x.amount, s(x.lifetime.duration().as_str()), oi(x.lifetime.player()), oi(x.source_controller), oi(x.source_entity_id), oi(x.source_card_id), s(x.mode.as_str())
        ])).collect()),
        "next_graveyard_sequence": p.next_graveyard_sequence,
        "next_emblem_sequence": p.next_emblem_sequence,
        "next_faith_sequence": p.next_faith_sequence,
        "next_fusion_sequence": p.next_fusion_sequence,
        "deck": Value::Array(p.deck.iter().map(deck_entry_fp).collect()),
        "hand": Value::Array(p.hand.iter().map(hand_fp).collect()),
        "hand_entity_ids": Value::Array(p.hand.iter().map(|h|Value::from(h.entity_id)).collect()),
        "fusion_materials": Value::Array(p.fusion_materials.iter().map(fusion_fp).collect()),
        "board": Value::Array(p.board.iter().map(board_fp).collect()),
        "graveyard": Value::Array(p.graveyard.iter().map(graveyard_fp).collect()),
        "banished": Value::Array(p.banished.iter().map(|c| card(c)).collect()),
        "emblems": Value::Array(p.emblems.iter().map(emblem_fp).collect()),
        "faiths": Value::Array(p.faiths.iter().map(faith_fp).collect()),
    });
    if p.extra_pp_pending {
        m.as_object_mut().unwrap().insert("extra_pp_pending".into(), json!(true));
    }
    for (key, history) in [
        ("cards_used_this_turn", &p.cards_used_this_turn),
        ("attackers_this_turn", &p.attackers_this_turn),
        ("revealed_cards", &p.revealed_cards),
    ] {
        if !history.is_empty() {
            let ids: Vec<i64> = history.iter().map(|c| c.card_id).collect();
            m.as_object_mut().unwrap().insert(key.into(), ints(&ids));
        }
    }
    if !p.plays.is_empty() {
        let cards = Value::Array(p.plays.cards().map(|c| Value::from(c.card_id)).collect());
        m.as_object_mut().unwrap().insert("played_cards".into(), cards);
    }
    if !p.amulets_activated_this_turn.is_empty() {
        let ids: Vec<i64> = p.amulets_activated_this_turn.iter().map(|d| d.card_id).collect();
        m.as_object_mut().unwrap().insert("amulets_activated_this_turn".into(), ints(&ids));
    }
    if !p.deck_changes.is_empty() {
        m.as_object_mut().unwrap().insert("deck_changes".into(), json!(&*p.deck_changes));
    }
    if let Some(size) = p.initial_deck_size {
        m["initial_deck_size"] = json!(size);
    }
    if let Some(span) = p.hand_span {
        m["hand_span"] = json!(span);
    }
    if !p.hand_links.is_empty() {
        m["hand_links"] = json!(&*p.hand_links);
    }
    if !p.unplaced_copy_discounts.is_empty() {
        m["unplaced_copy_discounts"] = json!(&*p.unplaced_copy_discounts);
    }
    if p.follower_leader_attacks_this_turn != 0 || p.follower_leader_attacks_last_turn != 0 {
        m.as_object_mut().unwrap().insert(
            "follower_leader_attacks".into(),
            json!([p.follower_leader_attacks_this_turn, p.follower_leader_attacks_last_turn]),
        );
    }
    let _ = e;
    m
}
