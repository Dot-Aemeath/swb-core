//! Turn start/end, draw, countdowns, evolution, attack, `_choose`.

use super::effects::produces_output_binding;
use super::*;
use crate::val::ObjRef;
use crate::dict;
use crate::eval::*;
use crate::val::{Dict, Val};
use crate::illegal;

fn rec_dict(def: Card, eid: i64, owner: i64, ops: Ops, snap: SourceStateSnapshot) -> Val {
    Val::Dict(dict! {
        "definition" => Val::Card(def),
        "entity_id" => eid,
        "owner" => owner,
        "operations" => Val::Ops(ops),
        "source_snapshot" => Val::Source(Box::new(snap)),
    })
}

fn rec_parts(v: &Val) -> (Card, i64, i64, Ops, SourceStateSnapshot) {
    match v {
        Val::Dict(d) => {
            let def = match d.get("definition") {
                Some(Val::Card(c)) => *c,
                _ => unreachable!(),
            };
            let ops = match d.get("operations") {
                Some(Val::Ops(o)) => o.clone(),
                _ => unreachable!(),
            };
            let snap = match d.get("source_snapshot") {
                Some(Val::Source(s)) => (**s).clone(),
                _ => unreachable!(),
            };
            (def, d.int("entity_id").unwrap(), d.int("owner").unwrap(), ops, snap)
        }
        _ => unreachable!(),
    }
}

fn list_of(d: &Dict, k: &str) -> Vec<Val> {
    match d.get(k) {
        Some(Val::List(v)) => v.clone(),
        _ => vec![],
    }
}

impl Engine {
    // ------------------------------------------------------------ end turn

    pub fn end_turn(&mut self) {
        if self.suspended_action_state.is_some() && self.suspended_action == Some("turn_end") {
            let st = self.suspended_action_state.take().unwrap();
            self.suspended_action = None;
            self.resume_end_turn(st);
            return;
        }
        let pi = self.current_player();
        self.stabilize();
        if self.terminated() {
            return;
        }
        let records = self.collect_turn_end_records(pi);
        self.begin_last_words_deferral();
        self.dispatch_emblem_triggers("turn_end", Some(pi), None, None, None, true);
        if self.terminated() {
            self.abort_last_words_deferral();
            return;
        }
        if self.state.pending_choice.is_some() {
            self.suspend_turn_end(pi, "records", Some(records));
            return;
        }
        self.continue_turn_end_records(pi, records);
    }

    pub fn resume_end_turn(&mut self, st: Dict) {
        self.suspended_action = None;
        self.suspended_action_state = None;
        let pi = st.int("player_index").unwrap();
        let phase = st.get("phase").and_then(|v| v.as_str()).unwrap_or("records").to_string();
        match phase.as_str() {
            "records" => self.continue_turn_end_records(pi, list_of(&st, "remaining_records")),
            "last_words" => self.finish_turn_end_timing(pi),
            "transition" => self.complete_end_turn_transition(pi),
            _ => illegal!("Unknown turn-end resume phase: {phase}"),
        }
    }

    fn suspend_turn_end(&mut self, pi: i64, phase: &'static str, remaining: Option<Vec<Val>>) {
        self.suspended_action = Some("turn_end");
        let mut d = dict! {"player_index" => pi, "phase" => phase};
        if let Some(r) = remaining {
            d.set("remaining_records", Val::List(r));
        }
        self.suspended_action_state = Some(d);
    }

    pub fn source_snapshot_from_board_card(e: &BoardCard, owner: i64) -> SourceStateSnapshot {
        let d = e.definition();
        let u = e.as_unit();
        SourceStateSnapshot {
            entity_id: e.entity_id(),
            controller: owner,
            card_id: d.card_id,
            card_type: d.card_type.clone(),
            attack: u.map(|u| u.attack),
            health: u.map(|u| u.health),
            evolved: u.map_or(false, |u| u.evolved),
            super_evolved: u.map_or(false, |u| u.super_evolved),
            effective_keywords: u.map_or(vec![], |u| u.effective_keywords()),
        }
    }

    fn freeze_timing_operations(&self, ops: &[OpRef], controller: i64, sid: i64, snap: &SourceStateSnapshot) -> Ops {
        let mut c = self.ectx(controller);
        c.source_entity_id = Some(sid);
        c.source_card_id = Some(snap.card_id);
        c.source_snapshot = Some(snap);
        let mut out: Vec<OpRef> = vec![];
        for op in ops {
            if op.conditions.is_empty() || super::effects::is_meta(op.kind) {
                out.push(op.clone());
                continue;
            }
            match evaluate_conditions_without_target(&op.conditions, &c) {
                Partial::False => continue,
                Partial::True => {
                    let mut o = (**op).clone();
                    o.conditions = vec![];
                    out.push(OpRef::new(o));
                }
                Partial::DependsOnTarget => out.push(op.clone()),
            }
        }
        Ops::from(out)
    }

    fn turn_end_operations(&self, e: &BoardCard, owner: i64, ending: i64) -> Vec<OpRef> {
        let mut ops: Vec<OpRef> = vec![];
        if owner == ending && !matches!(e, BoardCard::Unit(u) if u.printed_abilities_removed) {
            ops.extend(rb().operations_for(e.definition().card_id, Trigger::TurnEnd).iter().cloned());
        }
        let timing = if owner == ending { TurnEndDestroyTiming::OwnerTurn } else { TurnEndDestroyTiming::OpponentTurn };
        if let BoardCard::Unit(u) = e {
            for g in &u.granted_turn_end_abilities {
                if g.timing == timing {
                    ops.extend(g.operations.iter().cloned());
                }
            }
            if u.turn_end_destroy_timings & timing_bit(timing) != 0 {
                ops.push(OpRef::new(Op::new(EffectKind::Destroy, TargetKind::SelfTarget)));
            }
            if u.turn_end_banish_timings & timing_bit(timing) != 0 {
                ops.push(OpRef::new(Op::new(EffectKind::Banish, TargetKind::SelfTarget)));
            }
        }
        ops
    }

    fn collect_turn_end_records(&self, ending: i64) -> Vec<Val> {
        let mut ents: Vec<(i64, &BoardCard)> = self.p(ending).board.iter().map(|e| (ending, e)).collect();
        ents.extend(self.p(1 - ending).board.iter().filter(|e| e.is_unit()).map(|e| (1 - ending, e)));
        let mut out = vec![];
        for (owner, e) in ents {
            let snap = Self::source_snapshot_from_board_card(e, owner);
            let raw = self.turn_end_operations(e, owner, ending);
            let ops = self.freeze_timing_operations(&raw, owner, e.entity_id(), &snap);
            if ops.is_empty() {
                continue;
            }
            out.push(rec_dict(e.definition(), e.entity_id(), owner, ops, snap));
        }
        out
    }

    fn continue_turn_end_records(&mut self, pi: i64, remaining: Vec<Val>) {
        let mut records = remaining;
        while !records.is_empty() {
            let r = records.remove(0);
            let (def, eid, owner, ops, snap) = rec_parts(&r);
            self.start_effects(def, Some(eid), ops, owner, "回合结束", StartOpts { source_snapshot: Some(snap), ..Default::default() });
            if self.terminated() {
                self.abort_last_words_deferral();
                return;
            }
            if self.state.pending_choice.is_some() {
                self.suspend_turn_end(pi, "records", Some(records));
                return;
            }
        }
        self.finish_turn_end_timing(pi);
    }

    fn finish_turn_end_timing(&mut self, pi: i64) {
        self.defer_last_words = false;
        if !self.flush_deferred_death_batches() {
            self.suspend_turn_end(pi, "last_words", None);
            return;
        }
        if self.terminated() {
            self.abort_last_words_deferral();
            return;
        }
        self.complete_end_turn_transition(pi);
    }

    /// `_invoke_turn_end_cards`: deck-zone Invocation checked at the end of
    /// the owner's turn, once per card id and at most once per turn number.
    fn invoke_turn_end_cards(&mut self, pi: i64) {
        if self.turn_end_invocation_turn == Some(self.turn()) {
            return;
        }
        self.turn_end_invocation_turn = Some(self.turn());
        let snapshot: Vec<DeckEntry> = self.p(pi).deck.iter().rev().cloned().collect();
        let mut seen: Vec<i64> = vec![];
        for entry in snapshot {
            let cid = entry.card.card_id;
            let turn_end = rb().invocation_for(cid).map_or(false, |d| d.trigger == Trigger::TurnEnd);
            if seen.contains(&cid) || !turn_end || !entry.card.is_follower {
                continue;
            }
            seen.push(cid);
            if !self.invocation_conditions_met(pi, cid) {
                continue;
            }
            if self.p(pi).board.len() >= self.cfg.max_board {
                break;
            }
            // `player.deck.remove(card)`: first equal entry.
            let Some(i) = self.p(pi).deck.iter().position(|e| *e == entry) else {
                crate::internal!("list.remove(x): x not in list")
            };
            self.pm(pi).deck.remove(i);
            if self.summon_follower_to_board(pi, entry.card, "invocation", None, CardOrigin::Deck, None, &[]).is_none() {
                illegal!("Invocation failed after board-space validation");
            }
        }
    }

    fn complete_end_turn_transition(&mut self, pi: i64) {
        self.expire_modifiers(ModifierDuration::UntilEndOfTurn, pi);
        self.invoke_turn_end_cards(pi);
        self.stabilize();
        if self.terminated() {
            return;
        }
        if self.state.pending_choice.is_some() {
            self.suspend_turn_end(pi, "transition", None);
            return;
        }
        self.refund_pending_extra_pp(pi);
        let mut ev = GameEvent::new(EventType::TurnEnded, pi);
        ev.metadata = dict! {"cards_played_this_turn" => self.p(pi).cards_played_this_turn};
        self.emit(ev);
        let p = self.pm(pi);
        p.cards_played_this_turn = 0;
        p.follower_attacks_this_turn = 0;
        p.cards_used_this_turn.clear();
        p.attackers_this_turn.clear();
        p.amulets_activated_this_turn.clear();
        p.follower_leader_attacks_last_turn = p.follower_leader_attacks_this_turn;
        p.follower_leader_attacks_this_turn = 0;
        p.mana = p.mana.min(p.max_mana);
        p.extra_pp_active_turn = None;
        self.state.active_player = 1 - pi;
        self.state.turn += 1;
        let cp = self.current_player();
        self.start_turn(cp);
    }

    // ------------------------------------------------------------ start turn

    pub fn start_turn(&mut self, pi: i64) {
        if self.suspended_action_state.is_some() && self.suspended_action == Some("turn_start") {
            let st = self.suspended_action_state.take().unwrap();
            self.suspended_action = None;
            self.resume_start_turn(st);
            return;
        }
        self.expire_modifiers(ModifierDuration::UntilStartOfNextTurn, pi);
        for entity in &mut self.pm(pi).board {
            if let BoardCard::Unit(u) = entity {
                u.can_attack = true;
                u.attacks_remaining = u.attacks_per_turn();
                u.rush_only = false;
                u.summoned_this_turn = false;
            }
        }
        self.stabilize();
        if self.terminated() {
            return;
        }
        for p in self.state.players.iter_mut() {
            for e in p.emblems.iter_mut() {
                e.reset_turn_limits();
            }
        }
        self.state.listener_once_per_turn_used.clear();
        let fp = self.state.first_player;
        let refresh = self.cfg.extra_pp_refresh_turn;
        let max_mana = self.cfg.max_mana;
        let p = self.pm(pi);
        p.turns_started += 1;
        p.extra_pp_active_turn = None;
        p.extra_pp_pending = false;
        let mut refreshed = None;
        if pi != fp && p.turns_started == refresh {
            p.extra_pp_refresh_done = true;
            if p.extra_pp_uses == 1 {
                p.extra_pp_available = true;
                refreshed = Some(p.turns_started);
            }
        }
        if let Some(ts) = refreshed {
            let mut ev = GameEvent::new(EventType::ExtraPpRefreshed, pi);
            ev.amount = 1;
            ev.metadata = dict! {"turns_started" => ts};
            self.emit(ev);
        }
        let p = self.pm(pi);
        p.evolved_this_turn = false;
        p.super_evolved_this_turn = false;
        p.cards_played_this_turn = 0;
        p.follower_attacks_this_turn = 0;
        p.followers_destroyed_this_turn = 0;
        p.cards_used_this_turn.clear();
        p.attackers_this_turn.clear();
        p.amulets_activated_this_turn.clear();
        p.max_mana = max_mana.min(p.max_mana + 1);
        p.mana = p.max_mana;
        self.begin_last_words_deferral();
        self.tick_countdowns(pi);
        self.tick_emblem_countdowns(pi);
        if self.terminated() {
            self.abort_last_words_deferral();
            return;
        }
        if self.state.pending_choice.is_some() {
            self.suspend_start_turn(pi, "collect_timing", None, None, None);
            return;
        }
        self.continue_start_turn_after_countdowns(pi);
    }

    fn continue_start_turn_after_countdowns(&mut self, pi: i64) {
        let board_records = self.collect_turn_start_records(pi);
        let inv: Vec<i64> = self
            .turn_start_invocation_candidates(pi)
            .into_iter()
            .filter(|&c| self.invocation_conditions_met(pi, c))
            .collect();
        self.dispatch_emblem_triggers("turn_start", Some(pi), None, None, None, true);
        if self.terminated() {
            self.abort_last_words_deferral();
            return;
        }
        if self.state.pending_choice.is_some() {
            self.suspend_start_turn(pi, "prepare_invocations", Some(board_records), Some(inv), None);
            return;
        }
        self.continue_turn_start_invocations(pi, inv, board_records, vec![]);
    }

    fn collect_turn_start_records(&mut self, pi: i64) -> Vec<Val> {
        let mut out = vec![];
        let n = self.p(pi).board.len();
        for i in 0..n {
            let (e, ops) = {
                let e = &mut self.pm(pi).board[i];
                let u = match e {
                    BoardCard::Unit(u) => u,
                    _ => continue,
                };
                let ops: Vec<OpRef> = if u.printed_abilities_removed {
                    vec![]
                } else {
                    rb().operations_for(u.definition.card_id, Trigger::TurnStart).to_vec()
                };
                (e.clone(), ops)
            };
            let snap = Self::source_snapshot_from_board_card(&e, pi);
            let ops = self.freeze_timing_operations(&ops, pi, e.entity_id(), &snap);
            if !ops.is_empty() {
                out.push(rec_dict(e.definition(), e.entity_id(), pi, ops, snap));
            }
        }
        out
    }

    fn turn_start_invocation_candidates(&self, pi: i64) -> Vec<i64> {
        self.p(pi)
            .deck
            .iter()
            .filter(|c| {
                rb().invocation_for(c.card.card_id).map_or(false, |d| d.trigger == Trigger::TurnStart) && c.card.is_follower
            })
            .map(|c| c.card.card_id)
            .collect()
    }

    fn invocation_conditions_met(&self, pi: i64, cid: i64) -> bool {
        match rb().invocation_for(cid) {
            None => false,
            Some(d) => evaluate_conditions_without_target(&d.conditions, &self.ectx(pi)) == Partial::True,
        }
    }

    fn suspend_start_turn(
        &mut self,
        pi: i64,
        phase: &'static str,
        board: Option<Vec<Val>>,
        remaining_ids: Option<Vec<i64>>,
        invoked: Option<Vec<Val>>,
    ) {
        self.suspended_action = Some("turn_start");
        let mut d = dict! {"player_index" => pi, "phase" => phase};
        if let Some(b) = board {
            d.set("board_records", Val::List(b));
        }
        if let Some(r) = remaining_ids {
            d.set("remaining_card_ids", Val::ints(&r));
        }
        if let Some(i) = invoked {
            d.set("invoked_records", Val::List(i));
        }
        self.suspended_action_state = Some(d);
    }

    fn continue_turn_start_invocations(&mut self, pi: i64, remaining: Vec<i64>, board: Vec<Val>, invoked: Vec<Val>) {
        let mut remaining = remaining;
        let mut invoked = invoked;
        while !remaining.is_empty() {
            if self.p(pi).board.len() >= self.cfg.max_board {
                break;
            }
            let eligible: Vec<i64> =
                remaining.iter().copied().filter(|cid| self.p(pi).deck.iter().any(|c| c.card.card_id == *cid)).collect();
            if eligible.is_empty() {
                break;
            }
            let mut distinct = eligible.clone();
            distinct.sort();
            distinct.dedup();
            let cid = if distinct.len() == 1 { eligible[0] } else { eligible[self.rng.choice_index(eligible.len())] };
            remaining.retain(|r| *r != cid);
            match rb().invocation_for(cid) {
                Some(d) if d.trigger == Trigger::TurnStart => {}
                _ => continue,
            }
            let di = match (0..self.p(pi).deck.len()).rev().find(|&i| self.p(pi).deck[i].card.card_id == cid) {
                None => continue,
                Some(i) => i,
            };
            if !self.p(pi).deck[di].card.is_follower {
                continue;
            }
            let entry = self.pm(pi).deck.remove(di);
            let uid = match self.summon_follower_to_board(pi, entry.card, "invocation", None, CardOrigin::Deck, None, &[]) {
                Some(u) => u,
                None => illegal!("Invocation failed after board-space validation"),
            };
            let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(uid))));
            let origin = self.find_unit(uid).origin;
            let mut ev = GameEvent::new(EventType::FollowerSummoned, pi);
            ev.source_id = Some(uid);
            ev.metadata = dict! {
                "source" => snap.clone(),
                "card_id" => cid,
                "origin" => origin.as_str(),
                "derived" => false,
                "token" => false,
                "via" => "invocation",
            };
            self.emit(ev);
            let mut ev = GameEvent::new(EventType::CardInvoked, pi);
            ev.source_id = Some(uid);
            ev.metadata = dict! {"source" => snap, "card_id" => cid, "origin" => origin.as_str()};
            self.emit(ev);
            let iops = rb().operations_for(entry.card.card_id, Trigger::Invoke).clone();
            if !iops.is_empty() {
                let e = self.find_board_entity(Some(uid)).clone();
                invoked.push(rec_dict(entry.card, uid, pi, iops, Self::source_snapshot_from_board_card(&e, pi)));
            }
            self.resolve_event_queue();
            self.stabilize();
            if self.state.pending_choice.is_some() {
                self.suspend_start_turn(pi, "invocation_scan", Some(board), Some(remaining), Some(invoked));
                return;
            }
        }
        self.finish_start_turn_timing(pi, board, invoked);
    }

    fn finish_start_turn_timing(&mut self, pi: i64, board: Vec<Val>, invoked: Vec<Val>) {
        self.defer_last_words = false;
        if !self.flush_deferred_death_batches() {
            self.suspend_start_turn(pi, "deferred_last_words", Some(board), None, Some(invoked));
            return;
        }
        if self.terminated() {
            self.abort_last_words_deferral();
            return;
        }
        self.continue_start_turn_board_records(pi, board, invoked);
    }

    fn continue_start_turn_board_records(&mut self, pi: i64, board: Vec<Val>, invoked: Vec<Val>) {
        let mut records = board;
        while !records.is_empty() {
            let r = records.remove(0);
            let (def, eid, owner, ops, snap) = rec_parts(&r);
            self.start_effects(def, Some(eid), ops, owner, "回合开始", StartOpts { source_snapshot: Some(snap), ..Default::default() });
            if self.terminated() {
                return;
            }
            if self.state.pending_choice.is_some() {
                self.suspend_start_turn(pi, "board", Some(records), None, Some(invoked));
                return;
            }
        }
        self.continue_start_turn_invoked_effects(pi, invoked);
    }

    fn continue_start_turn_invoked_effects(&mut self, pi: i64, invoked: Vec<Val>) {
        let mut records = invoked;
        while !records.is_empty() {
            let r = records.remove(0);
            let (def, eid, owner, ops, snap) = rec_parts(&r);
            self.start_effects(def, Some(eid), ops, owner, "瞬念召唤", StartOpts { source_snapshot: Some(snap), ..Default::default() });
            if self.terminated() {
                return;
            }
            if self.state.pending_choice.is_some() {
                self.suspend_start_turn(pi, "invoked_effects", None, None, Some(records));
                return;
            }
        }
        self.complete_start_turn(pi);
    }

    fn complete_start_turn(&mut self, pi: i64) {
        self.emit(GameEvent::new(EventType::TurnStarted, pi));
        self.draw(pi);
        self.stabilize();
    }

    pub fn resume_start_turn(&mut self, st: Dict) {
        self.suspended_action = None;
        self.suspended_action_state = None;
        let pi = st.int("player_index").unwrap();
        let phase = st.get("phase").and_then(|v| v.as_str()).unwrap().to_string();
        let board = list_of(&st, "board_records");
        let invoked = list_of(&st, "invoked_records");
        let ids: Vec<i64> = list_of(&st, "remaining_card_ids").iter().filter_map(|v| v.as_int()).collect();
        match phase.as_str() {
            "collect_timing" => self.continue_start_turn_after_countdowns(pi),
            "prepare_invocations" => self.continue_turn_start_invocations(pi, ids, board, vec![]),
            "invocation_scan" => self.continue_turn_start_invocations(pi, ids, board, invoked),
            "deferred_last_words" => self.finish_start_turn_timing(pi, board, invoked),
            "board" => self.continue_start_turn_board_records(pi, board, invoked),
            "invoked_effects" => self.continue_start_turn_invoked_effects(pi, invoked),
            _ => illegal!("Unknown turn-start resume phase: {phase}"),
        }
    }

    // ------------------------------------------------------------ countdowns

    fn tick_countdowns(&mut self, pi: i64) {
        let ids: Vec<i64> = self
            .p(pi)
            .board
            .iter()
            .filter_map(|e| e.as_amulet())
            .filter(|a| a.countdown.is_some())
            .map(|a| a.entity_id)
            .collect();
        for id in ids {
            // A destroyed amulet's last words may have ended the game.
            if self.terminated() {
                break;
            }
            // The amulet object is captured before ticking; it may have left.
            let still = self.p(pi).board.iter().position(|e| e.entity_id() == id);
            let cd = match still {
                Some(i) => {
                    let a = self.pm(pi).board[i].as_amulet_mut().unwrap();
                    *a.countdown.as_mut().unwrap() -= 1;
                    a.countdown.unwrap()
                }
                None => continue,
            };
            if cd <= 0 {
                self.destroy_amulet(id, Some(pi));
            }
        }
    }

    pub fn destroy_amulet(&mut self, id: i64, pi: Option<i64>) {
        let owner = match pi {
            Some(p) => p,
            None => self.entity_owner(id),
        };
        let i = match self.board_index(owner, id) {
            None => return,
            Some(i) => i,
        };
        self.pm(owner).board[i].as_amulet_mut().unwrap().pending_destroy = true;
        self.stabilize();
    }

    // ------------------------------------------------------------ draw

    pub fn draw(&mut self, pi: i64) -> Option<BoundTargetSnapshot> {
        if !self.p(pi).deck.is_empty() {
            let entry = self.pm(pi).deck.pop().unwrap();
            return Some(self.receive_drawn(pi, entry, None));
        }
        let outcome = self.p(pi).empty_deck_outcome;
        let winner = if outcome == EmptyDeckOutcome::Victory { pi } else { 1 - pi };
        self.state.winner = Some(winner);
        self.state.phase = Phase::Finished;
        let mut ev = GameEvent::new(EventType::EmptyDeckDrawResolved, pi);
        ev.metadata = dict! {"outcome" => outcome.as_str(), "winner" => winner, "reason" => "draw"};
        self.emit(ev);
        None
    }

    fn receive_drawn(&mut self, pi: i64, entry: DeckEntry, filter: Option<Option<&DeckFilter>>) -> BoundTargetSnapshot {
        let drawn_cost = entry.cost();
        let cid = entry.card.card_id;
        if self.p(pi).hand.len() < self.cfg.max_hand {
            let hid = self.append_hand_card(pi, entry, CardOrigin::Deck, None);
            let hi = self.find_hand_card(pi, hid).unwrap();
            let hc = self.p(pi).hand[hi].clone();
            let mut md = dict! {"card_id" => cid, "source" => Val::Hand(Box::new(hc.clone()))};
            if let Some(df) = filter {
                md.set("filtered", true);
                md.set("card_type_filter", df.and_then(|f| f.card_type.clone()).map_or(Val::None, Val::Str));
                md.set("class_id_filter", df.and_then(|f| f.class_id));
                md.set("class_name_filter", df.and_then(|f| f.class_name.clone()).map_or(Val::None, Val::Str));
                md.set("cost_min_filter", df.and_then(|f| f.cost_min));
                md.set("cost_max_filter", df.and_then(|f| f.cost_max));
                md.set("card_id_filter", df.and_then(|f| f.card_id));
                md.set("card_name_filter", df.and_then(|f| f.card_name.clone()).map_or(Val::None, Val::Str));
                md.set("life_min_filter", df.and_then(|f| f.life_min));
                md.set("life_max_filter", df.and_then(|f| f.life_max));
            }
            let mut ev = GameEvent::new(EventType::CardDrawn, pi);
            ev.source_id = Some(hid);
            ev.metadata = md;
            self.emit(ev);
            return Self::bound_hand_snapshot(pi, &hc);
        }
        let gc = self.send_to_graveyard(pi, entry.card, "overdraw", None, CardOrigin::Deck, None);
        Self::bound_graveyard_snapshot(&gc, Some(drawn_cost))
    }

    pub fn draw_filtered(&mut self, pi: i64, df: Option<&DeckFilter>, excluded: &[Str]) -> Option<BoundTargetSnapshot> {
        let cands: Vec<usize> = self
            .p(pi)
            .deck
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                !excluded.contains(&c.card.name)
                    && df.map_or(true, |f| deck_filter_matches_entry(f, c))
                    // A keyword filter ignores keywords the rulebook marks non-intrinsic.
                    && df.and_then(|f| f.keyword.as_ref()).map_or(true, |k| {
                        !rb().non_intrinsic_keywords(c.card.card_id).iter().any(|n| n == k)
                    })
            })
            .map(|(i, _)| i)
            .collect();
        if cands.is_empty() {
            return None;
        }
        let i = cands[self.rng.choice_index(cands.len())];
        let entry = self.pm(pi).deck.remove(i);
        Some(self.receive_drawn(pi, entry, Some(df)))
    }

    pub fn fanfare_operations(&self, uid: i64) -> Ops {
        let def = self.find_board_entity(Some(uid)).definition();
        let explicit = rb().operations_for(def.card_id, Trigger::Fanfare);
        if !explicit.is_empty() {
            return explicit.clone();
        }
        let mut ops = vec![];
        for (kind, amount, secondary) in &def.fanfare_effects {
            let mk = |k: EffectKind, t: TargetKind| {
                let mut o = Op::new(k, t);
                o.amount = *amount;
                o
            };
            let op = match &**kind {
                "draw" => Some(mk(EffectKind::Draw, TargetKind::OwnLeader)),
                "heal_leader" => Some(mk(EffectKind::HealLeader, TargetKind::OwnLeader)),
                "damage_enemy_leader" => Some(mk(EffectKind::DamageLeader, TargetKind::EnemyLeader)),
                "damage_own_leader" => Some(mk(EffectKind::DamageLeader, TargetKind::OwnLeader)),
                "restore_mana" => Some(mk(EffectKind::RestoreMana, TargetKind::OwnLeader)),
                "buff_self" => {
                    let mut o = mk(EffectKind::BuffUnit, TargetKind::SelfTarget);
                    o.secondary_amount = *secondary;
                    Some(o)
                }
                _ => None,
            };
            if let Some(o) = op {
                ops.push(OpRef::new(o));
            }
        }
        Ops::from(ops)
    }

    // ------------------------------------------------------------ evolution

    pub fn evolve_cmd(&mut self, unit_id: i64, sup: bool) {
        let key = if sup { "super_evolve" } else { "evolve" };
        if self.suspended_action_state.is_some() && self.suspended_action == Some(key) {
            self.suspended_action = None;
            self.suspended_action_state = None;
            return;
        }
        self.evolve_unit(unit_id, sup);
    }

    pub fn evolve_unit(&mut self, unit_id: i64, sup: bool) {
        let cp = self.current_player();
        let u = match self.p(cp).board.iter().find(|e| e.entity_id() == unit_id) {
            Some(BoardCard::Unit(u)) => u,
            _ => illegal!("Unit {unit_id} is not on the expected board"),
        };
        let p = self.p(cp);
        if p.evolved_this_turn || u.evolved {
            illegal!("Evolution is not available");
        }
        if sup {
            if p.super_evolution_points <= 0 {
                illegal!("No super evolution points");
            }
            if p.turns_started < self.super_evolution_unlock_turn(cp) {
                illegal!("Super evolution is not unlocked");
            }
            if p.super_evolved_this_turn {
                illegal!("Super evolution is already used this turn");
            }
        } else {
            if p.evolution_points <= 0 {
                illegal!("No evolution points");
            }
            if p.turns_started < self.evolution_unlock_turn(cp) {
                illegal!("Evolution is not unlocked");
            }
        }
        let p = self.pm(cp);
        if sup {
            p.super_evolution_points -= 1;
            p.super_evolved_this_turn = true;
        } else {
            p.evolution_points -= 1;
        }
        p.evolved_this_turn = true;
        self.apply_evolution_state(unit_id, cp, sup, if sup { "sep" } else { "ep" }, true);
        self.resolve_event_queue();
        if self.state.pending_choice.is_some() {
            self.suspended_action = Some(if sup { "super_evolve" } else { "evolve" });
            self.suspended_action_state = Some(dict! {"unit_id" => unit_id});
        }
    }

    pub fn apply_evolution_state(&mut self, uid: i64, owner: i64, sup: bool, cause: &'static str, trigger_abilities: bool) -> bool {
        let turn = self.turn();
        let u = self.find_unit_mut(uid);
        if u.evolved {
            return false;
        }
        let could = u.can_attack_leader();
        let bonus = if sup { 3 } else { 2 };
        u.evolved = true;
        u.super_evolved = sup;
        u.super_evolved_turn = if sup { Some(turn) } else { None };
        let prev_max = u.max_health;
        u.base_attack += bonus;
        u.base_health += bonus;
        u.recompute_attack();
        u.recompute_max();
        u.health += u.max_health - prev_max;
        if u.attacks_remaining > 0 {
            u.can_attack = true;
            u.rush_only = !could;
        }
        let p = self.pm(owner);
        p.followers_evolved_this_match += 1;
        for c in p.hand.iter_mut() {
            c.evolutions_while_in_hand += 1;
        }
        let evo = p.followers_evolved_this_match;
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(uid))));
        let base = dict! {
            "source" => snap,
            "cause" => cause,
            "trigger_abilities" => trigger_abilities,
            "evolutions_this_match" => evo,
            "super_evolution" => sup,
        };
        if sup && trigger_abilities {
            let mut ev = GameEvent::new(EventType::FollowerEvolved, owner);
            ev.source_id = Some(uid);
            ev.metadata = base.clone().with("counts_as_evolution", true);
            self.emit(ev);
            let mut ev = GameEvent::new(EventType::FollowerSuperEvolved, owner);
            ev.source_id = Some(uid);
            ev.metadata = base.with("counts_as_evolution", false);
            self.emit(ev);
        } else {
            let et = if sup { EventType::FollowerSuperEvolved } else { EventType::FollowerEvolved };
            let mut ev = GameEvent::new(et, owner);
            ev.source_id = Some(uid);
            ev.metadata = base.with("counts_as_evolution", true);
            self.emit(ev);
        }
        true
    }

    // ------------------------------------------------------------ attack

    fn unit_present(&self, pi: i64, id: i64, oid: u64) -> bool {
        self.p(pi).board.iter().any(|e| e.entity_id() == id && e.oid() == oid)
    }

    pub fn attack(&mut self, attacker_id: i64, target_id: Option<i64>) {
        if self.suspended_action_state.is_some() && self.suspended_action == Some("attack") {
            let st = self.suspended_action_state.clone().unwrap();
            self.resume_attack(st);
            return;
        }
        let cp = self.current_player();
        let a = match self.p(cp).board.iter().find(|e| e.entity_id() == attacker_id) {
            Some(BoardCard::Unit(u)) => u.clone(),
            _ => illegal!("Unit {attacker_id} is not on the expected board"),
        };
        if !a.can_attack || a.attacks_remaining <= 0 || reached_name_limit(&self.p(cp).attackers_this_turn, a.definition) {
            illegal!("Attacker cannot attack");
        }
        let mut guards: Vec<i64> = self
            .p(1 - cp)
            .board
            .iter()
            .filter_map(|e| e.as_unit())
            .filter(|u| u.has_guard() && Self::is_follower_attack_target(u))
            .map(|u| u.entity_id)
            .collect();
        if self.unit_ignores_ward(&a) {
            guards.clear();
        }
        let target: Option<Unit> = match target_id {
            None => {
                if !guards.is_empty() || !a.can_attack_leader() {
                    illegal!("Leader is not a legal target");
                }
                None
            }
            Some(t) => {
                if !a.can_attack_units() {
                    illegal!("Attacker cannot attack units");
                }
                let tu = match self.p(1 - cp).board.iter().find(|e| e.entity_id() == t) {
                    Some(BoardCard::Unit(u)) => u.clone(),
                    _ => illegal!("Unit {t} is not on the expected board"),
                };
                if tu.ambush_active {
                    illegal!("Cannot attack an ambush follower");
                }
                if tu.has_intimidate() {
                    illegal!("Cannot attack an intimidate follower");
                }
                if !guards.is_empty() && !guards.contains(&t) {
                    illegal!("A guard follower must be attacked");
                }
                Some(tu)
            }
        };
        self.active_super_evolution_attack = match &target {
            Some(t) if a.super_evolved => Some(SuperEvolutionAttackContext {
                controller: cp,
                attacker_id: a.entity_id,
                target_id: t.entity_id,
                attacker_card_id: a.definition.card_id,
                attacker_name: a.definition.name.clone(),
                bonus_resolved: false,
            }),
            _ => None,
        };
        self.pm(cp).attackers_this_turn.push(a.definition);
        self.pm(cp).follower_attacks_this_turn += 1;
        if target.is_none() {
            self.pm(cp).follower_leader_attacks_this_turn += 1;
        }
        let fat = self.p(cp).follower_attacks_this_turn;
        let mut ev = GameEvent::new(EventType::AttackDeclared, cp);
        ev.source_id = Some(a.entity_id);
        ev.target_id = target.as_ref().map(|t| t.entity_id);
        ev.metadata = dict! {
            "source" => Val::Board(ObjRef::of_unit(&a)),
            "target" => match &target { Some(t) => Val::Board(ObjRef::of_unit(&t)), None => Val::None },
            "follower_attacks_this_turn" => fat,
        };
        self.emit(ev);
        self.resolve_event_queue();
        // An on-attack trigger may have killed a leader: the game is over and
        // the attack does not land.
        if self.terminated() {
            return;
        }
        if self.state.pending_choice.is_some() {
            self.suspended_action = Some("attack");
            self.suspended_action_state = Some(dict! {
                "attacker_id" => a.entity_id,
                "target_id" => target.as_ref().map(|t| t.entity_id),
                "phase" => "declared",
            });
            return;
        }
        if !self.unit_present(cp, a.entity_id, a.oid) {
            return;
        }
        if let Some(t) = &target {
            if !self.unit_present(1 - cp, t.entity_id, t.oid) {
                self.find_unit_mut(a.entity_id).consume_attack();
                return;
            }
        }
        self.find_unit_mut(a.entity_id).consume_attack();
        match target {
            None => self.attack_leader(a.entity_id),
            Some(t) => {
                self.emit_combat_started(a.entity_id, t.entity_id);
                self.resolve_event_queue();
                if self.terminated() {
                    return;
                }
                if self.state.pending_choice.is_some() {
                    self.suspended_action = Some("attack");
                    self.suspended_action_state = Some(dict! {
                        "attacker_id" => a.entity_id,
                        "target_id" => t.entity_id,
                        "phase" => "combat",
                    });
                    return;
                }
                if !self.unit_present(cp, a.entity_id, a.oid) || !self.unit_present(1 - cp, t.entity_id, t.oid) {
                    return;
                }
                self.finish_attack_combat(a.entity_id, t.entity_id);
            }
        }
    }

    fn attack_leader(&mut self, aid: i64) {
        if self.terminated() {
            return;
        }
        let cp = self.current_player();
        let atk = self.find_unit(aid).attack;
        let r = self.apply_damage_full(Some(aid), None, atk, DamageType::Combat, cp, Some(aid), None);
        let u = self.find_unit_mut(aid);
        let was = u.ambush_active;
        u.ambush_active = false;
        if was {
            let mut ev = GameEvent::new(EventType::AmbushLost, cp);
            ev.source_id = Some(aid);
            self.emit(ev);
        }
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(aid))));
        let mut ev = GameEvent::new(EventType::DamageDealt, cp);
        ev.source_id = Some(aid);
        ev.amount = r.actual_amount;
        ev.metadata = dict! {"source" => snap, "target_player" => 1 - cp};
        self.emit(ev);
    }

    fn emit_combat_started(&mut self, aid: i64, tid: i64) {
        let cp = self.current_player();
        let mut ev = GameEvent::new(EventType::CombatStarted, cp);
        ev.source_id = Some(aid);
        ev.target_id = Some(tid);
        ev.metadata = dict! {
            "source" => Val::Board(ObjRef::of(self.find_board_entity(Some(aid)))),
            "target" => Val::Board(ObjRef::of(self.find_board_entity(Some(tid)))),
        };
        self.emit(ev);
    }

    fn finish_attack_combat(&mut self, aid: i64, tid: i64) {
        if self.terminated() {
            return;
        }
        let cp = self.current_player();
        if !self.p(cp).board.iter().any(|e| e.entity_id() == aid) || !self.p(1 - cp).board.iter().any(|e| e.entity_id() == tid) {
            return;
        }
        let ad = self.find_unit(aid).attack;
        let cd = self.find_unit(tid).attack;
        let rc = self.apply_damage_full(Some(tid), Some(aid), cd, DamageType::Combat, 1 - cp, Some(tid), None);
        let rt = self.apply_damage_full(Some(aid), Some(tid), ad, DamageType::Combat, cp, Some(aid), None);
        let u = self.find_unit_mut(aid);
        let was = u.ambush_active;
        u.ambush_active = false;
        if was {
            let mut ev = GameEvent::new(EventType::AmbushLost, cp);
            ev.source_id = Some(aid);
            self.emit(ev);
        }
        let sa = Val::Board(ObjRef::of(self.find_board_entity(Some(aid))));
        let st = Val::Board(ObjRef::of(self.find_board_entity(Some(tid))));
        let mut ev = GameEvent::new(EventType::DamageDealt, cp);
        ev.source_id = Some(aid);
        ev.target_id = Some(tid);
        ev.amount = rt.actual_amount;
        ev.metadata = dict! {"source" => sa.clone(), "target" => st.clone()};
        self.emit(ev);
        let mut ev = GameEvent::new(EventType::DamageDealt, 1 - cp);
        ev.source_id = Some(tid);
        ev.target_id = Some(aid);
        ev.amount = rc.actual_amount;
        ev.metadata = dict! {"source" => st, "target" => sa};
        self.emit(ev);
    }

    pub fn resume_attack(&mut self, st: Dict) {
        self.suspended_action = None;
        self.suspended_action_state = None;
        if self.terminated() {
            return;
        }
        let phase = st.get("phase").and_then(|v| v.as_str()).unwrap().to_string();
        let aid = st.int("attacker_id").unwrap();
        let tid = st.int("target_id");
        let cp = self.current_player();
        if !matches!(self.p(cp).board.iter().find(|e| e.entity_id() == aid), Some(BoardCard::Unit(_))) {
            return;
        }
        if let Some(t) = tid {
            match self.try_find_board_entity(t) {
                Some(BoardCard::Unit(_)) if self.p(1 - cp).board.iter().any(|e| e.entity_id() == t) => {}
                _ => return,
            }
        }
        if phase == "declared" {
            self.find_unit_mut(aid).consume_attack();
            match tid {
                None => {
                    self.attack_leader(aid);
                }
                Some(t) => {
                    self.emit_combat_started(aid, t);
                    self.resolve_event_queue();
                    if self.terminated() {
                        return;
                    }
                    if self.state.pending_choice.is_some() {
                        self.suspended_action = Some("attack");
                        self.suspended_action_state = Some(dict! {"attacker_id" => aid, "target_id" => t, "phase" => "combat"});
                        return;
                    }
                    if !self.p(cp).board.iter().any(|e| e.entity_id() == aid)
                        || !self.p(1 - cp).board.iter().any(|e| e.entity_id() == t)
                    {
                        return;
                    }
                    self.finish_attack_combat(aid, t);
                }
            }
        } else if phase == "combat" {
            if let Some(t) = tid {
                self.finish_attack_combat(aid, t);
            }
        }
    }

    // ------------------------------------------------------------ choose

    pub fn choose(&mut self, player_index: i64, option_id: &str) {
        let req = match &self.state.pending_choice {
            None => illegal!("There is no pending choice"),
            Some(r) => r.clone(),
        };
        let option = match req.options.iter().find(|o| &*o.option_id == option_id) {
            None => illegal!("Choice option is invalid"),
            Some(o) => o.clone(),
        };
        if &*req.continuation_id == "match_mulligan" {
            self.resolve_mulligan_choice(player_index, option_id);
            return;
        }
        if req.choice_kind == ChoiceKind::Fusion {
            self.resolve_fusion_choice(option_id, req);
            return;
        }
        if let Some(top) = self.state.effect_stack.last() {
            let fid = top.fid;
            if req.choice_kind == ChoiceKind::Mode {
                let mut selected = req.selected_options.clone();
                selected.push(option.clone());
                if (selected.len() as i64) < req.target_count {
                    let remaining: Vec<ChoiceOption> = req.options.iter().filter(|c| c.option_id != option.option_id).cloned().collect();
                    if remaining.is_empty() {
                        illegal!("Multi-mode choice has no remaining legal options");
                    }
                    let rid = self.allocate_choice_request_id();
                    let mut nr = req.clone();
                    nr.options = remaining;
                    nr.request_id = rid;
                    nr.selected_options = selected;
                    self.state.pending_choice = Some(nr);
                    return;
                }
                self.state.pending_choice = None;
                self.state.phase = Phase::Main;
                let ids: Vec<Str> = selected.iter().map(|s| s.option_id.clone()).collect();
                self.resolve_choose_one_choice(fid, &ids);
                self.continue_effects();
                self.try_spellboost_hand();
                return;
            }
            if req.choice_kind == ChoiceKind::Confirm {
                self.state.pending_choice = None;
                self.state.phase = Phase::Main;
                if &*option.option_id == "optional:yes" {
                    self.frm(fid).decision_meta.set("optional_accepted", true);
                    let ops = match self.fr(fid).decision_meta.get("optional_operations") {
                        Some(Val::Ops(o)) => o.clone(),
                        _ => empty_ops(),
                    };
                    let parent = self.fr(fid).clone();
                    let label = format!("{}/optional", parent.label);
                    self.queue_effects_from_frame(&parent, ops, &label, None);
                } else {
                    let all_opt = self.fr(fid).operations.iter().all(|o| o.kind == EffectKind::Optional);
                    self.frm(fid).decision_meta.set("optional_declined", all_opt);
                }
                self.continue_effects();
                self.try_spellboost_hand();
                return;
            }
            if req.target_count > 1 || !req.selected_options.is_empty() {
                let stid = match Self::choice_option_target_id(&option) {
                    None => illegal!("Multi-target choice option has no target identity"),
                    Some(t) => t,
                };
                if !self.choice_option_still_legal(fid, &req, &option) {
                    self.state.pending_choice = None;
                    self.state.phase = Phase::Main;
                    let f = self.frm(fid);
                    f.decision_meta.remove("pending_target_snapshots");
                    f.pending_target_ids.clear();
                    f.next_index += 1;
                    self.continue_effects();
                    self.try_spellboost_hand();
                    return;
                }
                let mut snaps: Vec<Val> = match self.fr(fid).decision_meta.get("pending_target_snapshots") {
                    Some(Val::List(v)) => v.clone(),
                    _ => vec![],
                };
                snaps.push(Val::Bound(Box::new(self.bound_choice_snapshot(fid, &req, stid))));
                let mut selected = req.selected_options.clone();
                selected.push(option.clone());
                if (selected.len() as i64) < req.target_count {
                    let remaining: Vec<ChoiceOption> = if req.allow_duplicate_targets {
                        req.options.clone()
                    } else {
                        req.options.iter().filter(|c| c.option_id != option.option_id).cloned().collect()
                    };
                    if remaining.is_empty() {
                        illegal!("Multi-target choice has no remaining legal options");
                    }
                    self.frm(fid).decision_meta.set("pending_target_snapshots", Val::List(snaps));
                    let rid = self.allocate_choice_request_id();
                    let mut nr = req.clone();
                    nr.options = remaining;
                    nr.request_id = rid;
                    nr.selected_options = selected;
                    self.state.pending_choice = Some(nr);
                    return;
                }
                let ids: Vec<Option<i64>> = selected.iter().map(Self::choice_option_target_id).collect();
                if ids.iter().any(|t| t.is_none()) {
                    illegal!("Multi-target choice option has no target identity");
                }
                let f = self.frm(fid);
                f.decision_meta.set("pending_target_snapshots", Val::List(snaps));
                f.pending_target_ids = ids.into_iter().map(|t| t.unwrap()).collect();
                self.state.pending_choice = None;
                self.state.phase = Phase::Main;
                self.continue_effects();
                self.try_spellboost_hand();
                return;
            }
            if !self.choice_option_still_legal(fid, &req, &option) {
                self.state.pending_choice = None;
                self.state.phase = Phase::Main;
                let f = self.frm(fid);
                f.pending_target_id = None;
                f.next_index += 1;
                self.continue_effects();
                self.try_spellboost_hand();
                return;
            }
            let stid = match option.leader_player_index {
                Some(l) => Some(leader_target_id(l)),
                None => option.entity_id,
            };
            self.frm(fid).pending_target_id = stid;
            let ni = self.fr(fid).next_index as usize;
            let op = self.fr(fid).operations[ni].clone();
            if let Some(t) = stid {
                if op.target_key.is_some() && !produces_output_binding(&op) {
                    let snap = self.bound_choice_snapshot(fid, &req, t);
                    self.frm(fid).decision_meta.set("pending_target_snapshots", Val::List(vec![Val::Bound(Box::new(snap))]));
                }
            }
        }
        self.state.pending_choice = None;
        self.state.phase = Phase::Main;
        if !self.state.effect_stack.is_empty() {
            self.continue_effects();
        }
        self.try_spellboost_hand();
    }
}
