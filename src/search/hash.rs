//! Cheap transposition key over the strategically relevant state. Used only
//! to merge permutations inside one turn search (attack orders etc.).

use std::hash::{Hash, Hasher};

use crate::env::Env;
use crate::state::*;
use crate::types::Ops;

struct Fx(u64);

const FX_K: u64 = 0x51_7c_c1_b7_27_22_0a_95;

impl Fx {
    #[inline(always)]
    fn mix(&mut self, x: u64) {
        self.0 = (self.0.rotate_left(5) ^ x).wrapping_mul(FX_K);
    }
}

impl Hasher for Fx {
    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            self.mix(u64::from_ne_bytes(bytes[..8].try_into().unwrap()));
            bytes = &bytes[8..];
        }
        if bytes.len() >= 4 {
            self.mix(u32::from_ne_bytes(bytes[..4].try_into().unwrap()) as u64);
            bytes = &bytes[4..];
        }
        for &b in bytes {
            self.mix(b as u64);
        }
    }
    #[inline(always)]
    fn write_u8(&mut self, x: u8) {
        self.mix(x as u64);
    }
    #[inline(always)]
    fn write_u16(&mut self, x: u16) {
        self.mix(x as u64);
    }
    #[inline(always)]
    fn write_u32(&mut self, x: u32) {
        self.mix(x as u64);
    }
    #[inline(always)]
    fn write_u64(&mut self, x: u64) {
        self.mix(x);
    }
    #[inline(always)]
    fn write_u128(&mut self, x: u128) {
        self.mix(x as u64);
        self.mix((x >> 64) as u64);
    }
    #[inline(always)]
    fn write_usize(&mut self, x: usize) {
        self.mix(x as u64);
    }
    #[inline(always)]
    fn write_i8(&mut self, x: i8) {
        self.mix(x as u8 as u64);
    }
    #[inline(always)]
    fn write_i16(&mut self, x: i16) {
        self.mix(x as u16 as u64);
    }
    #[inline(always)]
    fn write_i32(&mut self, x: i32) {
        self.mix(x as u32 as u64);
    }
    #[inline(always)]
    fn write_i64(&mut self, x: i64) {
        self.mix(x as u64);
    }
    #[inline(always)]
    fn write_i128(&mut self, x: i128) {
        self.write_u128(x as u128);
    }
    #[inline(always)]
    fn write_isize(&mut self, x: isize) {
        self.mix(x as u64);
    }
    #[inline(always)]
    fn finish(&self) -> u64 {
        self.0
    }
}

pub fn state_key(env: &Env) -> u64 {
    key(env, None)
}

/// Opposing hand identities are included only in publicly revealed slots.
/// Equal for the real state and any determinization of it.
pub fn public_key(env: &Env, viewer: i64) -> u64 {
    key(env, Some(viewer))
}

// Same two facts as the owner's live hand/board/graveyard. The exact
// parent card and, for the other viewer, even the copy are private.
fn hash_parent(origin: CardOrigin, source: Option<CardOrigin>, h: &mut Fx) {
    let copy = super::live::has_copy_source(origin, source);
    let token = source == Some(CardOrigin::Token);
    if copy || token {
        (copy, token).hash(h);
    }
}

#[inline]
fn hash_grants(grants: &[Ops], h: &mut Fx) {
    h.mix(grants.len() as u64);
    if grants.is_empty() {
        return;
    }
    for ops in grants {
        h.mix(ops.len() as u64);
        for op in ops.iter() {
            (op.kind, op.target, op.amount, op.secondary_amount, op.card_id, &op.emblem_id).hash(h);
        }
    }
}

#[inline]
fn hash_modifiers(costs: &[CostModifier], stats: &[StatModifier], h: &mut Fx) {
    // Allocation IDs can differ across otherwise equivalent play orders.
    h.mix(costs.len() as u64);
    for m in costs {
        (m.mode as u8, m.amount, m.lifetime.duration() as u8, m.lifetime.player()).hash(h);
    }
    h.mix(stats.len() as u64);
    for m in stats {
        (m.attack_delta, m.health_delta, m.lifetime.duration() as u8, m.lifetime.player()).hash(h);
    }
}

#[inline]
fn deck_entry(d: &DeckEntry) -> u64 {
    let mut h = Fx(d.card.card_id as u64);
    if let Some(m) = &d.mods {
        m.spellboost_count.hash(&mut h);
        hash_modifiers(&m.cost_modifiers, &m.stat_modifiers, &mut h);
    }
    h.finish()
}

#[inline]
fn hash_temporary_keywords<'a>(
    grants: impl Iterator<Item = &'a KeywordModifier> + Clone,
    removals: &[KeywordRemovalModifier],
    h: &mut Fx,
) {
    let count = grants.clone().count();
    h.mix(count as u64);
    if count > 0 {
        for m in grants {
            (m.keyword, m.lifetime.duration() as u8, m.lifetime.player()).hash(h);
        }
    }
    h.mix(removals.len() as u64);
    for m in removals {
        (
            m.keyword,
            m.lifetime.duration() as u8,
            m.lifetime.player().unwrap_or(-1),
            m.restore_barrier_charge,
            m.restore_ambush,
        )
            .hash(h);
    }
}

#[inline]
fn hash_name_limits(history: &[crate::bundle::Card], h: &mut Fx) {
    // The rule uses a count per name, independent of attack order.
    let len = history.len();
    h.mix(len as u64);
    match len {
        0 => {}
        1 => h.mix(history[0].card_id as u64),
        2..=32 => {
            let mut buf = [0i64; 32];
            for (dst, c) in buf[..len].iter_mut().zip(history) {
                *dst = c.card_id;
            }
            buf[..len].sort_unstable();
            for &id in &buf[..len] {
                h.mix(id as u64);
            }
        }
        _ => {
            let mut names = history.iter().map(|c| c.card_id).collect::<Vec<_>>();
            names.sort_unstable();
            for id in names {
                h.mix(id as u64);
            }
        }
    }
}

#[inline]
fn hash_fusion(st: &GameState, ids: &[i64], viewer: Option<i64>, h: &mut Fx) {
    h.mix(ids.len() as u64);
    if ids.is_empty() {
        return;
    }
    for id in ids {
        // Entity numbers are local to a reconstruction. Only the material's
        // definition and the form that consumed it matter to future effects.
        if let Some(m) = st.players.iter().flat_map(|p| p.fusion_materials.iter()).find(|m| m.entity_id == *id) {
            m.fused_into_card_id.hash(h);
            if viewer.is_none() || viewer == Some(m.owner) || m.public_known {
                m.definition.card_id.hash(h);
            }
        }
    }
}

fn hash_public_listeners(st: &GameState, eid: i64, cid: i64, h: &mut Fx) {
    // Match by entity, hash by slot and definition. Hidden hand listeners
    // and allocator IDs are not part of the public position.
    if st.listener_activation_counts.is_empty() {
        return;
    }
    for &((source, card, index), count) in st.listener_activation_counts.iter() {
        if source == eid
            && card == cid
            && crate::bundle::bundle().listeners_for(cid).get(index as usize).is_some_and(|d| d.tracks_progress())
        {
            let used = st.listener_once_per_turn_used.contains(&(eid, cid, index));
            (index, count, used).hash(h);
        }
    }
}

/// Choices bind local object numbers. Rebuilding from a player's observation
/// can give the very same target a different number. Keep leader sentinels
/// and zone/seat/slot, never the allocator or a private opposing hand slot.
fn reference(st: &GameState, viewer: Option<i64>, id: i64) -> (u8, i64, usize) {
    if viewer.is_none() || id <= 0 {
        return (0, id, 0);
    }
    for (i, p) in st.players.iter().enumerate() {
        let owner = i as i64;
        if let Some(slot) = p.board.iter().position(|b| b.entity_id() == id) {
            return (1, owner, slot);
        }
        if let Some(slot) = p
            .visible_hand(viewer.is_none() || viewer == Some(owner))
            .iter()
            .position(|h| (viewer == Some(owner) || h.public_known) && h.entity_id == id)
        {
            return (2, owner, slot);
        }
        if let Some(slot) =
            p.graveyard.iter().position(|g| (viewer == Some(owner) || g.identity_public()) && g.entity_id == id)
        {
            return (3, owner, slot);
        }
        if let Some(slot) = p.emblems.iter().position(|e| e.entity_id == id) {
            return (4, owner, slot);
        }
        if let Some(slot) = p.faiths.iter().position(|f| f.entity_id == id) {
            return (5, owner, slot);
        }
    }
    // A spell or a departed source may no longer occupy a visible zone.
    (6, 0, 0)
}

#[inline]
fn hash_attack_bans(bans: &[AttackRestrictionModifier], h: &mut Fx) {
    // All copies of the same restriction are removed together. A permanent
    // instance dominates any shorter ones, as in live::view.
    h.mix(bans.is_empty() as u64);
    if !bans.is_empty() {
        use AttackRestriction::*;
        for r in [CannotAttack, CannotAttackLeader, CannotAttackUnits, CannotAttackUnlessOverflow] {
            let matching = bans.iter().filter(|m| m.restriction == r);
            if matching.clone().any(|m| m.lifetime == ModifierLifetime::PERMANENT) {
                (r as u8, 255u8).hash(h);
            } else {
                for m in matching {
                    (r as u8, m.lifetime.duration() as u8, m.lifetime.player()).hash(h);
                }
            }
        }
    }
}

fn key(env: &Env, viewer: Option<i64>) -> u64 {
    let st = &env.core.state;
    let mut h = Fx(0xcbf2_9ce4_8422_2325);
    st.turn().hash(&mut h);
    st.first_player().hash(&mut h);
    st.active_player().hash(&mut h);
    st.winner().hash(&mut h);
    (st.phase() as u8).hash(&mut h);
    if let Some(r) = st.pending_choice() {
        r.player_index.hash(&mut h);
        if let Some(attack) = env.core.suspended_attack() {
            // The declaration is public, even during the other player's
            // choice. A transformed replacement cannot resume combat.
            let participant = |obj: crate::val::ObjRef, seat: i64| {
                let slot =
                    st.players[seat as usize].board.iter().position(|b| b.entity_id() == obj.eid && b.oid() == obj.oid);
                Some((obj.card.card_id, slot))
            };
            let attacker = participant(attack.attacker, st.active_player());
            let defender = attack.target.and_then(|target| participant(target, 1 - st.active_player()));
            let bonus = env.core.resolution().active_super_evolution_attack.as_ref().map(|a| a.bonus_resolved);
            (Some(attack.phase.label()), attacker, defender, bonus).hash(&mut h);
        }
        if viewer.is_none() || viewer == Some(r.player_index) {
            // Sibling choices can have identical request IDs and option
            // counts while leaving different targets for the next step.
            let target = |id| reference(st, viewer, id);
            for (id, ev) in &env.core.resolution().deferred_departures {
                (target(*id), ev.etype.as_str(), ev.player_index, ev.metadata.int("card_id")).hash(&mut h);
                for source in ev.listener_sources.iter().flatten() {
                    if source.zone != crate::types::ListenerZone::Hand || viewer.is_none() || viewer == Some(source.owner) {
                        (source.owner, source.zone.as_str(), target(source.entity), source.card.card_id).hash(&mut h);
                    }
                }
            }
            (r.choice_kind, r.target_count, r.allow_duplicate_targets).hash(&mut h);
            // Two different cards can fuse with exactly the same hand slots.
            // The source is private until the player confirms the fusion.
            r.fusion_entity_id().map(target).hash(&mut h);
            for options in [&r.selected_options, &r.options] {
                options.len().hash(&mut h);
                for o in options {
                    (o.entity_id.map(target), o.leader_player_index).hash(&mut h);
                    if o.entity_id.is_none() {
                        o.option_id.hash(&mut h);
                    }
                }
            }
            env.graveyard_page.hash(&mut h);
            for f in &st.effect_stack {
                (f.source_card_id, f.source_entity_id.map(target), f.next_index, f.source_spellboost_count).hash(&mut h);
                for d in &f.deferred_discards {
                    (d.card.card_id, target(d.entity_id), d.cost, d.spellboost).hash(&mut h);
                }
                f.target_bindings.iter().len().hash(&mut h);
                for binding in f.target_bindings.iter() {
                    (&binding.key, binding.snapshots.len()).hash(&mut h);
                    for id in binding.ids() {
                        target(id).hash(&mut h);
                    }
                }
                f.pending_target_id.map(target).hash(&mut h);
                f.pending_target_ids.len().hash(&mut h);
                for &id in &f.pending_target_ids {
                    target(id).hash(&mut h);
                }
            }
        }
    }
    if viewer.is_none() {
        env.core.rng.digest().hash(&mut h);
        st.listener_once_per_turn_used.hash(&mut h);
        st.listener_activation_counts.hash(&mut h);
    }
    for (pi, p) in st.players.iter().enumerate() {
        // Live history is ordered within a seat. Its cross-seat interleaving
        // cannot be recovered and does not affect per-player history rules.
        if viewer.is_some() {
            for t in env.core.public_tutors.iter().filter(|t| t.owner == pi as u8) {
                t.hash(&mut h);
            }
        }
        for r in st.follower_entries.iter().filter(|r| r.owner == pi as i64) {
            h.mix(r.definition.card_id as u64);
            h.mix(r.entered_turn as u64);
            h.mix(r.cause_v4 as u64);
        }
        for r in st.destroyed_followers.iter().filter(|r| r.owner == pi as i64) {
            h.mix(r.definition.card_id as u64);
            h.mix(r.destroyed_turn as u64);
            h.mix(r.cause as u64);
        }
        for r in st.destroyed_amulets.iter().filter(|r| r.owner == pi as i64) {
            (r.definition.card_id, &r.play_mode_id, r.destroyed_turn, r.cause).hash(&mut h);
        }
        let hidden_hand = viewer.is_some_and(|v| v != pi as i64);
        if let Some(v) = viewer {
            // Match the multiset used by the public deck posterior. Its
            // source event order does not depend on hidden draw positions.
            let rlen = p.revealed_cards.len();
            h.mix(rlen as u64);
            if rlen > 0 {
                if rlen <= 64 {
                    let mut buf = [0i64; 64];
                    for (dst, c) in buf[..rlen].iter_mut().zip(p.revealed_cards.iter()) {
                        *dst = c.card_id;
                    }
                    buf[..rlen].sort_unstable();
                    for &id in &buf[..rlen] {
                        h.mix(id as u64);
                    }
                } else {
                    let mut revealed: Vec<_> = p.revealed_cards.iter().map(|c| c.card_id).collect();
                    revealed.sort_unstable();
                    for id in revealed {
                        h.mix(id as u64);
                    }
                }
            }
            if let Some(size) = p.initial_deck_size {
                size.hash(&mut h);
            }
            if !p.hand_links.is_empty() {
                p.hand_links.hash(&mut h);
            }
            if !p.unplaced_copy_discounts.is_empty() {
                p.unplaced_copy_discounts.hash(&mut h);
            }
            for m in p.fusion_materials.iter() {
                super::live::visible_material(m, p, pi as i64, v).hash(&mut h);
            }
        }
        // A failed tutor and a spell without a target can leave identical
        // decks but reveal different constraints on future samples.
        if !p.deck_changes.is_empty() {
            p.deck_changes.hash(&mut h);
        }
        p.class_id.hash(&mut h);
        p.health.hash(&mut h);
        p.max_health.hash(&mut h);
        p.turns_started.hash(&mut h);
        p.mana.hash(&mut h);
        p.max_mana.hash(&mut h);
        p.evolution_points.hash(&mut h);
        p.super_evolution_points.hash(&mut h);
        p.evolved_this_turn.hash(&mut h);
        p.super_evolved_this_turn.hash(&mut h);
        p.extra_pp_available.hash(&mut h);
        p.extra_pp_pending.hash(&mut h);
        (p.extra_pp_active_turn == Some(st.turn())).hash(&mut h);
        p.extra_pp_uses.hash(&mut h);
        p.followers_evolved_this_match.hash(&mut h);
        p.followers_destroyed_this_turn.hash(&mut h);
        p.follower_attacks_this_turn.hash(&mut h);
        p.follower_leader_attacks_this_turn.hash(&mut h);
        p.follower_leader_attacks_last_turn.hash(&mut h);
        p.shadows.hash(&mut h);
        p.cooperation.hash(&mut h);
        p.cards_played_this_turn.hash(&mut h);
        hash_name_limits(&p.cards_used_this_turn, &mut h);
        hash_name_limits(&p.attackers_this_turn, &mut h);
        hash_name_limits(&p.amulets_activated_this_turn, &mut h);
        p.plays.len().hash(&mut h);
        for cost in p.plays.base_costs() {
            h.mix(cost as u64);
        }
        p.leader_barrier_charges.hash(&mut h);
        p.leader_damaged_this_turn.hash(&mut h);
        for m in &p.leader_damage_modifiers {
            if m.lifetime.duration() == crate::types::ModifierDuration::WhileSourceInPlay {
                let Some(source) = env.core.leader_damage_source_slot(m) else { continue };
                source.hash(&mut h);
            }
            (m.mode as u8, m.amount, m.lifetime.duration() as u8, m.lifetime.player()).hash(&mut h);
        }
        p.deck.len().hash(&mut h);
        if viewer.is_none() {
            for d in &p.deck {
                h.mix(deck_entry(d));
            }
        } else if !hidden_hand {
            let dlen = p.deck.len();
            if dlen <= 64 {
                let mut buf = [0u64; 64];
                for (dst, d) in buf[..dlen].iter_mut().zip(&p.deck) {
                    *dst = deck_entry(d);
                }
                buf[..dlen].sort_unstable();
                for &x in &buf[..dlen] {
                    h.mix(x);
                }
            } else {
                let mut deck: Vec<_> = p.deck.iter().map(deck_entry).collect();
                deck.sort_unstable();
                for x in deck {
                    h.mix(x);
                }
            }
        }
        p.empty_deck_outcome.hash(&mut h);
        p.graveyard.len().hash(&mut h);
        for g in p.graveyard.iter() {
            if !hidden_hand || g.identity_public() {
                let own = !hidden_hand;
                let token = g.token && (own || g.definition.is_token());
                let derived = g.origin.derived_for(g.definition, g.source_origin, g.derived, own);
                // Same facts as the graveyard encoders. In particular,
                // a private grant must look like a draw to the opponent.
                (g.definition.card_id, token, derived).hash(&mut h);
                if own && g.identity_public() {
                    hash_parent(g.origin, g.source_origin, &mut h);
                }
            }
            h.mix(g.cause_v4 as u64);
        }
        p.banished.len().hash(&mut h);
        // Replacement banishes may have different public causes even
        // when the final board is identical. Never key a private exit by
        // its identity or attempt to reconstruct the hidden interleaving.
        for r in env.core.public_banished.iter().filter(|r| r.owner == pi as u8 && r.flags & 1 != 0) {
            (r.card, r.cause).hash(&mut h);
        }
        p.emblems.len().hash(&mut h);
        for e in &p.emblems {
            (&e.emblem_id, e.countdown, e.countdown_before, &e.activation_counts, &e.once_per_turn_used).hash(&mut h);
            e.random_choice_history.hash(&mut h);
            if viewer.is_some() {
                hash_public_listeners(st, e.entity_id, e.source_card_id(), &mut h);
            }
        }
        for f in &p.faiths {
            (f.faith_id(), f.value, f.mode_selection_bonus).hash(&mut h);
            for ability in &f.granted_abilities {
                ability.ability_id.hash(&mut h);
            }
        }
        p.hand.len().hash(&mut h);
        if let Some(span) = p.public_hand_span() {
            span.hash(&mut h);
        }
        if let Some(observer) = viewer.filter(|&v| v != pi as i64) {
            let hand = p.visible_hand(false);
            if p.hand.iter().any(|c| !c.public_known && c.copy_source.is_none() && c.public_runtime.is_some()) {
                let costs = super::live::hidden_costs(&hand, observer);
                if !costs.is_empty() {
                    costs.hash(&mut h);
                }
            }
            if p.hand.iter().any(|c| !c.public_known && c.copy_source.is_some()) {
                super::live::constraints(&hand, observer, false).hash(&mut h);
            }
            for (slot, c) in hand.iter().enumerate().filter(|(_, c)| c.public_known) {
                (slot, c.card_id(), c.public_origin(), c.fusion_used_turn == Some(st.turn())).hash(&mut h);
                c.public_runtime.as_ref().map_or((0, 0, 0), |r| (r.spellboost, r.evolutions, r.union_bonus)).hash(&mut h);
                if let Some(a) = c.public_runtime.as_ref().map(|r| r.abilities).filter(|a| *a != Default::default()) {
                    (3u8, a).hash(&mut h);
                }
                if let Some(u) = c.public_runtime.as_ref().map(|r| r.uncertainty).filter(|u| *u != Default::default()) {
                    (4u8, u).hash(&mut h);
                }
                for m in c.public_cost_modifiers() {
                    (1u8, m.mode as u8, m.amount, m.lifetime.duration() as u8, m.lifetime.player()).hash(&mut h);
                }
                for m in c.public_stat_modifiers() {
                    (2u8, m.attack_delta, m.health_delta, m.lifetime.duration() as u8, m.lifetime.player()).hash(&mut h);
                }
                0u8.hash(&mut h);
                hash_fusion(st, &c.fused_material_ids, viewer, &mut h);
            }
        } else {
            for c in &p.hand {
                (c.card_id(), c.current_cost(), c.attack(), c.life(), c.effective_rt()).hash(&mut h);
                (c.spellboost_count, c.union_burst_gauge(p.turns_started), c.fusion_used_turn == Some(st.turn()))
                    .hash(&mut h);
                (c.public_known, c.last_words_removed, c.effect_destroy_immunity).hash(&mut h);
                // Only the holder sees a private copy or a transformed
                // token. Do not include the private ID of its parent.
                if c.origin != CardOrigin::Deck {
                    c.origin.hash(&mut h);
                }
                hash_parent(c.origin, c.source_origin, &mut h);
                if let Some(u) = c.public_runtime.as_ref().map(|r| r.uncertainty).filter(|u| *u != Default::default()) {
                    (4u8, u).hash(&mut h);
                }
                hash_fusion(st, &c.fused_material_ids, viewer, &mut h);
                hash_modifiers(&c.cost_modifiers, &c.stat_modifiers, &mut h);
                hash_temporary_keywords(c.temporary_keywords.iter(), &c.temporary_keyword_removals, &mut h);
                hash_grants(&c.granted_last_words, &mut h);
            }
        }
        p.board.len().hash(&mut h);
        for b in &p.board {
            hash_fusion(st, b.fused_material_ids(), viewer, &mut h);
            if viewer.is_some() {
                hash_public_listeners(st, b.entity_id(), b.definition().card_id, &mut h);
            }
            b.origin().for_viewer(b.definition(), b.source_origin(), !hidden_hand).hash(&mut h);
            if !hidden_hand {
                hash_parent(b.origin(), b.source_origin(), &mut h);
            }
            match b {
                BoardCard::Unit(u) => {
                    1u8.hash(&mut h);
                    u.definition.card_id.hash(&mut h);
                    u.attack.hash(&mut h);
                    u.health.hash(&mut h);
                    u.max_health.hash(&mut h);
                    // Displayed stats are clamped. At the floor, modifiers and
                    // current stats alone cannot predict the next buff or evolution.
                    if !u.stat_modifiers.is_empty() && (u.attack == 0 || u.max_health == 1) {
                        (u.base_attack, u.base_health).hash(&mut h);
                    }
                    u.can_attack.hash(&mut h);
                    u.attacks_remaining.hash(&mut h);
                    u.evolved.hash(&mut h);
                    u.super_evolved.hash(&mut h);
                    // The public observation exposes this turn, not the age
                    // of an earlier super evolution. Protection is unchanged.
                    (u.super_evolved_turn == Some(st.turn())).hash(&mut h);
                    u.effective_rt().hash(&mut h);
                    u.barrier_charges.hash(&mut h);
                    u.ambush_active.hash(&mut h);
                    u.rush_only.hash(&mut h);
                    (
                        u.summoned_this_turn,
                        u.can_attack_leader_with_mana(p.max_mana),
                        u.can_attack_units_with_mana(p.max_mana),
                        u.attacks_per_turn(),
                        u.ignores_ward,
                        (u.extra_tribes, u.reanimated),
                    )
                        .hash(&mut h);
                    hash_grants(&u.granted_attack_abilities, &mut h);
                    (u.forces_enemy_ability_target(), u.cannot_be_enemy_targeted()).hash(&mut h);
                    (u.printed_abilities_removed, u.last_words_removed, u.effect_destroy_immunity).hash(&mut h);
                    (u.turn_end_destroy_timings, u.turn_end_banish_timings).hash(&mut h);
                    u.random_choice_history.hash(&mut h);
                    u.granted_turn_end_abilities.len().hash(&mut h);
                    for g in &u.granted_turn_end_abilities {
                        g.timing.hash(&mut h);
                        hash_grants(std::slice::from_ref(&g.operations), &mut h);
                    }
                    hash_modifiers(&[], &u.stat_modifiers, &mut h);
                    hash_temporary_keywords(u.visible_temporary_keywords(), &u.temporary_keyword_removals, &mut h);
                    hash_attack_bans(&u.attack_restrictions, &mut h);
                    for m in &u.targeting_restrictions {
                        (m.restriction as u8, m.lifetime.duration() as u8, m.lifetime.player()).hash(&mut h);
                    }
                    for m in &u.attack_capacity_modifiers {
                        (m.attacks_per_turn, m.lifetime.duration() as u8, m.lifetime.player()).hash(&mut h);
                    }
                    hash_grants(&u.granted_last_words, &mut h);
                }
                BoardCard::Amulet(a) => {
                    2u8.hash(&mut h);
                    a.definition.card_id.hash(&mut h);
                    a.countdown.hash(&mut h);
                    (a.activated_turn == Some(st.turn())).hash(&mut h);
                    (a.earth_sigil_count, a.clue_count, &a.play_mode_id).hash(&mut h);
                }
            }
        }
    }
    h.finish()
}
