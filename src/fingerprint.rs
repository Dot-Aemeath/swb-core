//! Privileged diagnostic snapshots. Tuple order, optional suffixes and
//! representations are part of the replay comparison format.
//! Never use these values in policy input or public inference.
mod cards;
mod players;
mod rules;
use cards::history;
pub use cards::{board_fp, deck_entry_fp, hand_fp};
use players::{
    copy_source_fp, destroyed_amulet_fp, destroyed_follower_fp, follower_entry_fp, fusion_fp, graveyard_fp, player_fp,
};
pub use players::{death_batch_fp, death_record_fp};
use rules::event_filter_fp;
pub use rules::{cond_fp, expr_fp, op_fp};

use serde_json::{json, Map, Value};

use crate::bundle::Card;
use crate::engine::Engine;
use crate::state::*;
use crate::types::*;
use crate::val::{Dict, Val};

fn s(x: &str) -> Value {
    Value::String(x.to_string())
}
fn os(x: &Option<Str>) -> Value {
    match x {
        None => Value::Null,
        Some(v) => s(v),
    }
}
fn oi(x: Option<i64>) -> Value {
    match x {
        None => Value::Null,
        Some(v) => json!(v),
    }
}
fn ob(x: Option<bool>) -> Value {
    match x {
        None => Value::Null,
        Some(v) => json!(v),
    }
}
fn ints(v: &[i64]) -> Value {
    Value::Array(v.iter().map(|&i| json!(i)).collect())
}
fn card(c: Card) -> Value {
    json!(c.card_id)
}
fn origin(o: Option<CardOrigin>) -> Value {
    match o {
        None => Value::Null,
        Some(o) => s(o.as_str()),
    }
}
fn strs(v: &[&str]) -> Value {
    Value::Array(v.iter().map(|x| s(x)).collect())
}

fn choice_opt(o: &ChoiceOption) -> Value {
    json!([s(&o.option_id), s(&o.label), oi(o.entity_id), oi(o.leader_player_index)])
}

pub fn choice_fp(c: Option<&ChoiceRequest>) -> Value {
    match c {
        None => Value::Null,
        Some(c) => json!({
            "player_index": c.player_index,
            "prompt": s(&c.prompt),
            "continuation_id": s(&c.continuation_id.to_string()),
            "choice_kind": s(c.choice_kind.as_str()),
            "request_id": c.request_id,
            "target_count": c.target_count,
            "allow_duplicate_targets": c.allow_duplicate_targets,
            "selected_options": Value::Array(c.selected_options.iter().map(choice_opt).collect()),
            "options": Value::Array(c.options.iter().map(choice_opt).collect()),
        }),
    }
}

fn source_fp(x: &SourceStateSnapshot) -> Value {
    let mut k: Vec<&str> = x.effective_keywords.iter().map(|s| &**s).collect();
    k.sort();
    json!([
        x.entity_id,
        x.controller,
        x.card_id,
        s(&x.card_type),
        oi(x.attack),
        oi(x.health),
        x.evolved,
        x.super_evolved,
        strs(&k)
    ])
}

pub struct Fp<'a> {
    pub e: &'a Engine,
}

impl<'a> Fp<'a> {
    fn live(&self, b: &crate::val::ObjRef) -> Value {
        // Python references the live object, which may have left play.
        match self.e.resolve_object(b) {
            Some(x) => board_fp(x),
            None => json!(["unresolved_object", b.eid]),
        }
    }

    fn bound(&self, b: &BoundTargetSnapshot) -> Value {
        let mut v = json!([
            b.entity_id,
            b.controller,
            s(&b.zone),
            b.card_id,
            s(&b.card_type),
            s(&b.card_name),
            b.cost,
            oi(b.attack),
            card(b.definition)
        ]);
        if let Some(r) = &b.board_object {
            v.as_array_mut().unwrap().push(self.live(r));
        }
        v
    }

    pub fn event(&self, ev: &GameEvent) -> Value {
        let mut v = json!([
            s(ev.etype.as_str()),
            ev.player_index,
            oi(ev.source_id),
            oi(ev.target_id),
            ev.amount,
            self.dict(&ev.metadata),
            match &ev.listener_sources {
                None => Value::Null,
                Some(v) => Value::Array(
                    v.iter()
                        .map(|source| {
                            let mut entry =
                                json!([source.owner, s(source.zone.as_str()), source.entity, source.card.card_id]);
                            // Preserve eligibility after a same-id transform, without
                            // exposing allocation order as part of the object identity.
                            if source.zone == ListenerZone::Board
                                && !self.e.try_find_board_entity(source.entity).is_some_and(|u| u.oid() == source.oid)
                            {
                                entry.as_array_mut().unwrap().push(Value::Bool(false));
                            }
                            entry
                        })
                        .collect()
                ),
            },
            match &ev.emblem_sources {
                None => Value::Null,
                Some(v) => Value::Array(v.iter().map(|(a, b)| json!([a, b])).collect()),
            }
        ]);
        if !ev.copy_slots.is_empty() {
            v.as_array_mut().unwrap().push(json!({"copy_slots":ev.copy_slots}));
        }
        // An empty snapshot permits no faiths. None defers to current sources.
        if let Some(fs) = &ev.faith_sources {
            v.as_array_mut()
                .unwrap()
                .push(Value::Array(fs.iter().map(|(o, eid, seqs)| json!([o, eid, ints(seqs)])).collect()));
        }
        v
    }

    /// `_fingerprint_value(dict)`: pairs sorted by repr(key).
    pub fn dict(&self, d: &Dict) -> Value {
        let mut items: Vec<&(&'static str, Val)> = d.0.iter().collect();
        items.sort_by(|a, b| a.0.cmp(b.0));
        Value::Array(items.iter().map(|(k, v)| json!([s(k), self.val(v)])).collect())
    }

    pub fn val(&self, v: &Val) -> Value {
        match v {
            Val::None => Value::Null,
            Val::Bool(b) => json!(b),
            Val::Int(i) => json!(i),
            Val::Str(x) => s(x),
            Val::List(v) => Value::Array(v.iter().map(|x| self.val(x)).collect()),
            Val::Set(v) => {
                let mut items: Vec<Value> = v.iter().map(|x| self.val(x)).collect();
                items.sort_by_key(|x| x.to_string());
                Value::Array(items)
            }
            Val::Dict(d) => self.dict(d),
            Val::IntDict(d) => {
                let mut items: Vec<&(i64, Val)> = d.iter().collect();
                items.sort_by_key(|(k, _)| k.to_string());
                Value::Array(items.iter().map(|(k, v)| json!([k, self.val(v)])).collect())
            }
            Val::Card(c) => card(c),
            Val::Op(o) => op_fp(o),
            Val::Ops(o) => Value::Array(o.iter().map(|x| op_fp(x)).collect()),
            Val::Board(b) => self.live(b),
            Val::Hand(h) => {
                match self.e.state.players.iter().flat_map(|p| p.hand.iter()).find(|c| c.entity_id == h.entity_id) {
                    Some(live) => hand_fp(live),
                    None => hand_fp(h),
                }
            }
            Val::Event(e) => self.event(e),
            Val::Frame(f) => self.frame(f),
            Val::Death(d) => death_record_fp(Some(d)),
            Val::Batch(b) => death_batch_fp(Some(b)),
            Val::Choice(c) => choice_fp(Some(c)),
            Val::Option(o) => choice_opt(o),
            Val::Bound(b) => self.bound(b),
            Val::Source(x) => source_fp(x),
            Val::Graveyard(g) => graveyard_fp(g),
            Val::Origin(o) => s(o.as_str()),
            Val::Enum(x) => s(x),
            Val::ChooseOpt(o) => json!(["ChooseOneOption", s(&o.option_id), s(&o.label)]),
        }
    }

    fn sorted_bindings(&self, bindings: &TargetBindings, value: impl Fn(&TargetBinding) -> Value) -> Value {
        let mut items: Vec<_> = bindings.iter().collect();
        items.sort_by(|a, b| a.key.cmp(&b.key));
        Value::Array(items.into_iter().map(|b| json!([s(&b.key), value(b)])).collect())
    }

    pub fn frame(&self, f: &EffectFrame) -> Value {
        let mut v = json!({
            "controller": f.controller,
            "source_card_id": f.source_card_id,
            "source_name": s(&f.source_name),
            "source_entity_id": oi(f.source_entity_id),
            "source_card": card(f.source_card),
            "source_snapshot": match &f.source_snapshot { None => Value::Null, Some(x) => source_fp(x) },
            "source_spellboost_count": f.source_spellboost_count,
            "source_cost": f.source_cost,
            "distributed_value": f.distributed_value,
            "operations": Value::Array(f.operations.iter().map(|o| op_fp(o)).collect()),
            "fusion_materials": Value::Array(f.fusion_materials.iter().map(fusion_fp).collect()),
            "label": s(&f.label),
            "next_index": f.next_index,
            "pending_target_id": oi(f.pending_target_id),
            "pending_target_ids": ints(&f.pending_target_ids),
            "move_source_to_graveyard": f.move_source_to_graveyard,
            "all_target_ids": ints(&f.all_target_ids),
            "all_target_index": f.all_target_index,
            "defer_stabilize": f.defer_stabilize,
            "auto_resolve_choices": f.auto_resolve_choices,
            "hand_source_entity_id": oi(f.hand_source_entity_id),
            "hand_source_origin": origin(f.hand_source_origin),
            "hand_source_origin_parent": origin(f.hand_source_origin_parent),
            "target_bindings": self.sorted_bindings(&f.target_bindings, |b| Value::Array(b.ids().map(Value::from).collect())),
            "target_binding_operations": self.sorted_bindings(&f.target_bindings, |b| op_fp(&b.operation)),
            "target_binding_snapshots": self.sorted_bindings(&f.target_bindings, |b| Value::Array(b.snapshots.iter().map(|s| self.bound(s)).collect())),
            "decision_meta": self.dict(&f.decision_snapshot()),
            "emblem_batch_id": oi(f.emblem_batch_id),
            "emblem_activation_owner": oi(f.emblem_activation_owner),
            "emblem_activation_entity_id": oi(f.emblem_activation_entity_id),
            "emblem_activation_trigger_index": oi(f.emblem_activation_trigger_index),
            "listener_batch_id": oi(f.listener_batch_id),
            "listener_activation_owner": oi(f.listener.map(|a|a.source.owner)),
            "listener_activation_zone": f.listener.map_or(Value::Null,|a|s(a.source.zone.as_str())),
            "listener_activation_entity_id": oi(f.listener.map(|a|a.source.entity)),
            "listener_activation_card_id": oi(f.listener.map(|a|a.source.card.card_id)),
            "listener_activation_definition_index": oi(f.listener.map(|a|a.index as i64)),
            "listener_activation_count": f.listener_activation_count,
            "event_source_entity_id": oi(f.event_source_entity_id),
            "event_source_base_cost": oi(f.event_source_base_cost),
            "attack_target_entity_id": oi(f.attack_target_entity_id),
            "emblem_expiration_batch_id": oi(f.emblem_expiration_batch_id),
            "expiring_emblem_owner": oi(f.expiring_emblem_owner),
            "expiring_emblem_entity_id": oi(f.expiring_emblem_entity_id),
            "amulet_activation": f.amulet_activation,
        });
        if let Some(obj) = &f.event_source_object {
            v["event_source_object"] = self.live(obj);
        }
        if let Some(ro) = f.rally_override {
            v.as_object_mut().unwrap().insert("rally_override".into(), json!(ro));
        }
        if !f.deferred_events.is_empty() {
            v.as_object_mut().unwrap().insert(
                "deferred_events".into(),
                Value::Array(f.deferred_events.iter().map(|ev| self.event(ev)).collect()),
            );
        }
        if f.is_subframe {
            v.as_object_mut().unwrap().insert("is_subframe".into(), json!(true));
        }
        if !f.deferred_discards.is_empty() {
            v.as_object_mut().unwrap().insert(
                "deferred_discards".into(),
                Value::Array(
                    f.deferred_discards
                        .iter()
                        .map(|d| json!([d.card.card_id, d.entity_id, d.cost, d.spellboost]))
                        .collect(),
                ),
            );
        }
        if !f.deferred_merges.is_empty() {
            v.as_object_mut().unwrap().insert(
                "deferred_merges".into(),
                Value::Array(f.deferred_merges.iter().map(|&(eid, pi)| json!([eid, pi])).collect()),
            );
        }
        v
    }

    fn batches(&self, v: &[(i64, Dict)]) -> Value {
        let mut items: Vec<&(i64, Dict)> = v.iter().collect();
        items.sort_by_key(|(k, _)| *k);
        Value::Array(items.iter().map(|(k, d)| json!([k, self.dict(d)])).collect())
    }

    pub fn fingerprint(&self) -> Value {
        let e = self.e;
        let st = &e.state;
        let mut lac = st.listener_activation_counts.to_vec();
        lac.sort();
        let mut lop = st.listener_once_per_turn_used.to_vec();
        lop.sort();
        let mut dc = e.resolution().death_causes.clone();
        dc.sort_by_key(|(k, _)| *k);
        let state = json!({
            "active_player": st.active_player(),
            "first_player": st.first_player(),
            "mulligan_completed": st.mulligan_completed(),
            "turn": st.turn(),
            "phase": s(st.phase().as_str()),
            "winner": oi(st.winner()),
            "resolution_steps": st.resolution_steps,
            "next_entity_id": st.next_entity_id,
            "next_death_sequence": st.next_death_sequence,
            "next_follower_entry_sequence": st.next_follower_entry_sequence,
            "players": Value::Array(st.players.iter().map(|p| player_fp(e, p)).collect()),
            "event_queue": Value::Array(st.event_queue.iter().map(|x| self.event(x)).collect()),
            "pending_choice": choice_fp(st.pending_choice()),
            "effect_stack": Value::Array(st.effect_stack.iter().map(|f| self.frame(f)).collect()),
            "death_queue": Value::Array(st.death_queue.iter().map(|b| death_batch_fp(Some(b))).collect()),
            "destroyed_followers": Value::Array(st.destroyed_followers.iter().map(destroyed_follower_fp).collect()),
            "destroyed_amulets": Value::Array(st.destroyed_amulets.iter().map(destroyed_amulet_fp).collect()),
            "follower_entries": Value::Array(st.follower_entries.iter().map(follower_entry_fp).collect()),
            "listener_activation_counts": Value::Array(lac.iter().map(|((a, b, c), v)| json!([[a, b, c], v])).collect()),
            "listener_once_per_turn_used": Value::Array(lop.iter().map(|(a, b, c)| json!([a, b, c])).collect()),
        });
        let mut internals = json!({
            "death_causes": Value::Array(dc.iter().map(|(k, c)| json!([k, s(c.as_str())])).collect()),
            "suspended_batch": death_batch_fp(e.resolution().suspended_batch.as_ref().map(|w|&w.batch)),
            "suspended_record": death_record_fp(e.suspended_record()),
            "suspended_lw_records": Value::Array(e.remaining_last_words().map(|r| death_record_fp(Some(r))).collect()),
            "defer_last_words": e.resolution().defer_last_words,
            "deferred_death_batches": Value::Array(e.resolution().deferred_death_batches.iter().map(|window| json!([death_batch_fp(Some(&window.batch)), Value::Array(window.remaining().map(|r| death_record_fp(Some(r))).collect())])).collect()),
            "suspended_action": match e.suspended_action() { None => Value::Null, Some(a) => s(a) },
            "suspended_action_state": match &e.action_snapshot() { None => Value::Null, Some(d) => self.dict(d) },
            "suspended_event_state": match e.resolution().suspended_event_stack.as_slice() {
                [] => Value::Null,
                [d] => self.dict(&d.snapshot()),
                stack => Value::Array(stack.iter().map(|d| self.dict(&d.snapshot())).collect()),
            },
            "spellboost_pending": oi(e.resolution().pending_boost()),
            "pending_spellboost_player": e.resolution().boost.source().player,
            "pending_spellboost_source_card_id": e.resolution().boost.source().card,
            "pending_spellboost_source_entity_id": oi(e.resolution().boost.source().entity),
            "emblem_batches": self.batches(&e.resolution().emblem_batches.snapshots()),
            "next_emblem_batch_id": e.resolution().emblem_batches.next_id(),
            "listener_batches": self.batches(&e.resolution().listener_batches.snapshots()),
            "next_listener_batch_id": e.resolution().listener_batches.next_id(),
            "emblem_expiration_batches": self.batches(&e.resolution().emblem_expiration_batches.snapshots()),
            "next_emblem_expiration_batch_id": e.resolution().emblem_expiration_batches.next_id(),
            "stabilizing": e.resolution().stabilizing,
            "next_modifier_id": e.next_modifier_id,
            "next_choice_request_id": e.next_choice_request_id,
            "active_super_evolution_attack": match &e.resolution().active_super_evolution_attack {
                None => Value::Null,
                Some(a) => json!([a.controller, a.attacker_id, a.target_id, a.attacker_card_id, s(&a.attacker_name), a.bonus_resolved]),
            },
        });
        if let Some(turn) = e.turn_end_invocation_turn {
            internals["turn_end_invocation_turn"] = json!(turn);
        }
        if let Some(events) = &e.resolution().deferred_start_summons {
            internals["deferred_start_summons"] = Value::Array(events.iter().map(|ev| self.event(ev)).collect());
        }
        if !e.resolution().deferred_departures.is_empty() {
            internals["deferred_departures"] = Value::Array(
                e.resolution().deferred_departures.iter().map(|(id, ev)| json!([id, self.event(ev)])).collect(),
            );
        }
        let words = e.rng.state_words();
        json!({
            "state": state,
            "internals": internals,
            "rng_state": [3, words, Value::Null],
        })
    }
}

/// Privileged replay comparison, including observations and action paging.
/// Unlike the upstream engine snapshot this covers the decision returned
/// by Env. Never use this value to select an action. Cache IDs, log sinks
/// and step counters are intentionally not identities of a position.
#[cfg(feature = "environment")]
pub fn replay_fingerprint(env: &crate::env::Env) -> Value {
    let e = &env.core;
    let mut value = Fp { e }.fingerprint();
    let extra = &mut value["internals"];
    if env.graveyard_page != 0 {
        extra["graveyard_page"] = json!(env.graveyard_page);
    }
    if env.truncated {
        extra["truncated"] = Value::Bool(true);
    }
    if let Some(u) = &env.v4_unknown {
        extra["v4_unknown"] = json!([
            u.format_id,
            u.global_unknown,
            u.hand_unknown,
            u.board_unknown,
            &u.action_unknown[..],
            u.emblem_unknown,
            u.faith_unknown
        ]);
    }
    if !e.public_log.is_empty() {
        extra["public_log"] = json!(&*e.public_log);
    }
    if !e.public_banished.is_empty() {
        extra["public_banished"] = json!(&*e.public_banished);
    }
    if !e.public_tutors.is_empty() {
        extra["public_tutors"] = json!(&*e.public_tutors);
    }
    extra["game_config"] = json!(e.cfg);
    extra["deck_lists"] = json!(e.deck_lists.each_ref().map(|cards| cards.iter().map(|x| x.card_id).collect::<Vec<_>>()));
    value
}
