//! Captured only in the offline, instrumented fixture compiler.
//! The production engine and the BLOOD test executable never load this code.
use crate::engine::Engine;
use crate::env::{Env, Mask};
use crate::state::*;
use serde_json::{json, Value};
use std::cell::Cell;
use std::io::Write;
use std::sync::OnceLock;

thread_local! { static INSIDE: Cell<bool> = const { Cell::new(false) }; }

fn directory() -> Option<&'static str> {
    static DIR: OnceLock<Option<String>> = OnceLock::new();
    let path=DIR.get_or_init(|| std::env::var("SWB_FIXTURE_DIR").ok()).as_deref()?;
    // The complete-catalog tests are transcribed as loops in BLOOD.
    match std::thread::current().name() {
        Some("bundle_plays_and_turn_transitions_settle" | "catalog_actions_agree_with_direct_commands_at_cost_boundaries") => None,
        _ => Some(path),
    }
}

fn observation(g: &Engine, seat:i64, page:usize) -> Value {
    if std::env::var_os("SWB_FIXTURE_OBS").is_none() {return Value::Null}
    let mut v3=vec![0u8;crate::obs::OBS_V3_SIZE];
    let mut v4=vec![0u8;crate::obs_v4::OBS_V4_SIZE];
    let ok3=crate::obs::encode_v3_with_page(g,seat,page,&mut v3).is_ok();
    let ok4=crate::obs_v4::encode_v4_from_engine(g,seat,page,&Default::default(),&mut v4).is_ok();
    json!({"v3":ok3.then_some(v3),"v4":ok4.then_some(v4)})
}

fn grant(ops: &crate::types::Ops) -> Value {
    json!(ops.iter().map(|op| json!([
        op.kind.as_str(),op.target.as_str(),op.amount,op.secondary_amount,op.card_id
    ])).collect::<Vec<_>>())
}

fn board(b: &BoardCard) -> Value {
    match b {
        BoardCard::Unit(u) => json!({
            "id":u.definition.card_id,"e":u.entity_id,"generated":u.origin.is_derived(),
            "atk":u.attack,"hp":u.health,"max":u.max_health,
            "ready":u.can_attack,"remaining":u.attacks_remaining,"capacity":u.attacks_per_turn(),
            "evo":u.evolved,"super":u.super_evolved,"super_at":u.super_evolved_turn,
            "rush":u.rush_only,"barrier":u.barrier_charges,"ambush":u.ambush_active,"fresh":u.summoned_this_turn,
            "kw":u.effective_rt(),"given":u.permanent_keywords,"removed":u.removed_keywords,
            "immune":u.effect_destroy_immunity,"no_last":u.last_words_removed,"silenced":u.printed_abilities_removed,
            "leave_destroy":u.turn_end_destroy_timings,"leave_banish":u.turn_end_banish_timings,
            "granted":u.granted_last_words.len(),"turn_end":u.granted_turn_end_abilities.len(),
            "words_at_death":u.granted_last_words.iter().map(grant).collect::<Vec<_>>(),
            "at_turn_end":u.granted_turn_end_abilities.iter().map(|a| json!([a.timing.as_str(),grant(&a.operations)])).collect::<Vec<_>>(),
            "deficit":u.attack_deficit(),
            "restrictions":u.attack_restrictions.iter().map(|v| json!([v.restriction.as_str(),v.lifetime])).collect::<Vec<_>>(),
            "mods":u.stat_modifiers.iter().map(|m| json!([m.attack_delta,m.health_delta,m.lifetime])).collect::<Vec<_>>(),
            "temporary_kw":u.temporary_keywords.iter().map(|t| json!([t.keyword.bit(),t.lifetime])).collect::<Vec<_>>(),
            "bans":u.attack_restrictions.iter().map(|v| v.restriction.as_str()).collect::<Vec<_>>(),
            "targeting":u.targeting_restrictions.len(),
            "temporary":u.temporary_keywords.iter().map(|t| t.keyword.bit()).collect::<Vec<_>>(),
            "removed_now":u.temporary_keyword_removals.iter().map(|t| t.keyword.bit()).collect::<Vec<_>>(),
            "random":u.random_choice_history.iter().map(|(k,v)| (k.as_ref() as &str,v)).collect::<Vec<_>>(),
            "fusion":u.fused_material_ids,"origin":u.origin.as_str(),
        }),
        BoardCard::Amulet(a) => json!({
            "id":a.definition.card_id,"e":a.entity_id,"generated":a.origin.is_derived(),"amulet":true,
            "countdown":a.countdown,"crystal":a.play_mode_id.as_deref(),"earth":a.earth_sigil_count,
            "clue":a.clue_count,"entered":a.entered_turn,"used":a.activated_turn,"pending":a.pending_destroy,
            "fusion":a.fused_material_ids,"origin":a.origin.as_str(),
        }),
    }
}

fn hand(h: &HandCard) -> Value {
    json!({
        "id":h.card_id(),"e":h.entity_id,"cost":h.current_cost(),"atk":h.attack(),"hp":h.life(),
        "spells":h.spellboost_count,"origin":h.origin.as_str(),"generated":h.origin.is_derived(),
        "fused":h.fusion_used_turn,"fusion":h.fused_material_ids,"boosts":h.evolutions_while_in_hand,
        "bonus":h.union_burst_gauge_bonus,"kw":h.effective_rt(),"given":h.permanent_keywords,
        "removed":h.removed_keywords,"granted":h.granted_last_words.len(),"immune":h.effect_destroy_immunity,
        "no_last":h.last_words_removed,"shown":h.public_known,"modified":h.cost_modifiers.len(),
        "source":h.copy_source.is_some(),"stats":h.stat_modifiers.len(),
        "words_at_death":h.granted_last_words.iter().map(grant).collect::<Vec<_>>(),
        "mods":h.stat_modifiers.iter().map(|m| json!([m.attack_delta,m.health_delta,m.lifetime])).collect::<Vec<_>>(),
        "price":h.cost_modifiers.iter().map(|m| json!([m.mode.as_str(),m.amount,m.lifetime])).collect::<Vec<_>>(),
    })
}

fn player(g: &Engine, seat: i64) -> Value {
    let p = g.p(seat);
    let emblems = p.emblems.iter().map(|a| json!({
        "cid":a.source_card_id(),"id":a.emblem_id.as_ref() as &str,"e":a.entity_id,"countdown":a.countdown,
        "before":a.countdown_before,"progress":a.activation_counts,"used":a.once_per_turn_used,
        "random":a.random_choice_history.iter().map(|(k,v)| (k.as_ref() as &str,v)).collect::<Vec<_>>(),
    })).collect::<Vec<_>>();
    let faiths = p.faiths.iter().map(|a| json!({
        "cid":a.source_card_id(),"e":a.entity_id,"value":a.value,"bonus":a.mode_selection_bonus,
        "grants":a.granted_abilities.iter().map(|x| x.ability_id.as_ref() as &str).collect::<Vec<_>>(),
    })).collect::<Vec<_>>();
    let deck = p.deck.iter().map(|d| json!([
        d.card.card_id,d.cost(),d.attack(),d.life(),d.mods.as_ref().map_or(0, |m| m.spellboost_count)
    ])).collect::<Vec<_>>();
    let gy = p.graveyard.iter().map(|r| json!([r.definition.card_id,r.entity_id,r.entry_cause,r.derived,r.token])).collect::<Vec<_>>();
    let dead = g.state.destroyed_followers.iter().filter(|r| r.owner==seat).map(|r| json!([
        r.definition.card_id,r.destroyed_turn,r.cause.as_str(),r.derived,r.token
    ])).collect::<Vec<_>>();
    let lost = g.state.destroyed_amulets.iter().filter(|r| r.owner==seat).map(|r| json!([
        r.definition.card_id,r.destroyed_turn,r.cause.as_str(),r.derived,r.token,r.play_mode_id.as_deref(),r.summon_countdown
    ])).collect::<Vec<_>>();
    let entered = g.state.follower_entries.iter().filter(|r| r.owner==seat).map(|r| json!([
        r.definition.card_id,r.entered_turn,r.entry_cause
    ])).collect::<Vec<_>>();
    let mods = p.leader_damage_modifiers.iter().map(|m| json!([m.mode.as_str(),m.amount])).collect::<Vec<_>>();
    let consumed = p.fusion_materials.iter().map(|r| json!([
        r.definition.card_id,r.entity_id,r.fused_into_entity_id,r.fused_into_card_id,r.inherited_material_ids,r.public_known
    ])).collect::<Vec<_>>();
    let mut val = json!({
        "class":p.class_id,"hand":p.hand.iter().map(hand).collect::<Vec<_>>(),
        "board":p.board.iter().map(board).collect::<Vec<_>>(),"deck":deck,
        "grave":gy,"dead":dead,"lost":lost,"entered":entered,
        "banished":p.banished.iter().map(|c| c.card_id).collect::<Vec<_>>(),
        "emblems":emblems,"faiths":faiths,"fusion":consumed,"hp":p.health,"max_hp":p.max_health,
        "maximum":p.max_mana,"mana":p.mana,"bonus":p.extra_pp_available,"uses":p.extra_pp_uses,
        "extra_at":p.extra_pp_active_turn,"pending":p.extra_pp_pending,"empty":p.empty_deck_outcome.as_str(),
        "ep":p.evolution_points,"sep":p.super_evolution_points,"turns":p.turns_started,
        "evolved":p.evolved_this_turn,"super_used":p.super_evolved_this_turn,"evolved_count":p.followers_evolved_this_match,
        "played":p.cards_played_this_turn,"attacks":p.follower_attacks_this_turn,"destroyed":p.followers_destroyed_this_turn,
        "face_count":p.follower_leader_attacks_this_turn,"previous_face":p.follower_leader_attacks_last_turn,
        "rally":p.cooperation,"shadows":p.shadows,"barrier":p.leader_barrier_charges,"mods":mods,
    });
    val["uses_list"] = json!(p.cards_used_this_turn.iter().map(|c|c.card_id).collect::<Vec<_>>());
    val["attackers"] = json!(p.attackers_this_turn.iter().map(|c|c.card_id).collect::<Vec<_>>());
    val["activated"] = json!(p.amulets_activated_this_turn.iter().map(|c|c.card_id).collect::<Vec<_>>());
    val["plays"] = json!(p.plays.iter().map(|r|[r.definition.card_id,r.base_cost]).collect::<Vec<_>>());
    val
}

fn options(v: &[ChoiceOption]) -> Vec<Value> {
    v.iter().map(|o| json!([o.option_id.as_ref() as &str,o.entity_id,o.leader_player_index])).collect()
}

fn snapshot(g: &Engine, page: usize) -> Value {
    let st = &g.state;
    let pending = st.pending_choice().map(|r| json!({
        "player":r.player_index,"kind":r.choice_kind.as_str(),"need":r.target_count,"source":r.continuation_id.to_string(),
        "dup":r.allow_duplicate_targets,"options":options(&r.options),"selected":options(&r.selected_options),
        "depth":st.effect_stack().len(),"page":page,
    }));
    let mask = Env::enumerate(g,page,|_,_|{}).ok().map(bits);
    json!({
        "turn":g.turn(),"first":st.first_player(),"active":g.current_player(),"winner":st.winner(),
        "next":st.next_entity_id,"decision":g.decision_player(),"pending":pending,"mask":mask,
        "players":[player(g,0),player(g,1)],"rng":g.rng.state_words(),
        "seen":st.listener_activation_counts.as_ref(),"used":st.listener_once_per_turn_used.as_ref(),
        "depth":st.effect_stack().len(),"queue":st.event_queue().len(),"phase":st.phase().as_str(),
        "obs":[observation(g,0,page),observation(g,1,page)],
        "notices":st.event_queue().iter().map(|ev| json!([
            ev.etype.as_str(),ev.player_index,ev.source_id,ev.target_id,ev.amount,
            ev.metadata.int("card_id"),
            ev.listener_sources.as_ref().map(|v|v.iter().map(|src|src.entity).collect::<Vec<_>>()),
            ev.emblem_sources,
        ])).collect::<Vec<_>>(),
    })
}

fn bits(mask: Mask) -> Vec<usize> {
    mask.iter().enumerate().filter_map(|(i,&v)| if v { Some(i) } else { None }).collect()
}

pub(crate) struct Capture {
    before: Value,
    events: bool,
    first: usize,
    seq: u64,
    operation: Value,
}

fn open(g: &mut Engine, page: usize, operation: Value) -> Option<Capture> {
    directory()?;
    if INSIDE.with(|flag| flag.replace(true)) { return None; }
    let before = snapshot(g,page);
    let record = Capture { before,events:g.record_events,first:g.recorded_events.len(),seq:g.next_event_seq,operation };
    g.record_events = true;
    Some(record)
}

pub(crate) fn begin(g: &mut Engine, page: usize, action: usize) -> Option<Capture> {
    open(g,page,json!({"action":action}))
}

pub(crate) fn command(g: &mut Engine, c: &Command) -> Option<Capture> {
    if directory().is_none() || INSIDE.with(|x| x.get()) { return None; }
    let mut action = None;
    let _ = Env::enumerate(g,0,|a,cmd| { if c==&cmd { action=a; } });
    open(g,0,json!({"action":action,"command":format!("{:?}",c)}))
}

pub(crate) fn end(g: &mut Engine, page: usize, record: Option<Capture>, ok: bool) {
    let Some(record)=record else {return};
    let after = snapshot(g,page);
    let events = &g.recorded_events[record.first..];
    save(json!({"before":record.before,"after":after,"operation":record.operation,"ok":ok,"events":events}));
    if !record.events {
        g.record_events = false;
        g.recorded_events.truncate(record.first);
        g.next_event_seq = record.seq;
    }
    INSIDE.with(|x|x.set(false));
}

pub(crate) fn mask(g: &Engine,page:usize,mask:Mask) {
    if directory().is_none() || INSIDE.with(|x|x.get()) {return}
    save(json!({"before":snapshot(g,page),"operation":{"mask":bits(mask)}}));
}

fn save(v: Value) {
    let thread = std::thread::current();
    let suite = std::env::current_exe().unwrap();
    let name = suite.file_stem().unwrap().to_str().unwrap().split('-').next().unwrap();
    let test = thread.name().unwrap_or("unknown").replace("::","__");
    let path=std::path::Path::new(directory().unwrap()).join(format!("{name}.{test}.jsonl"));
    let mut f=std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
    writeln!(f,"{}",v).unwrap();
}
