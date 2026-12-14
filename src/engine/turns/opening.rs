//! Capture start conditions once. A reaction may pause any of the later
//! windows; it cannot re-open a completed one or grant an earlier slot.
use super::*;
use std::collections::VecDeque;

type Batch = VecDeque<Frozen>;

#[derive(Clone)]
pub(super) struct Capture {
    pub board: Batch,
    pub eligible: Vec<i64>,
    pub emblem_words: Vec<crate::engine::pending::EmblemWords>,
    pub invocation_checks: Vec<i64>,
    pub deck_size: usize,
    pub deck_step: usize,
}

#[derive(Clone)]
pub(super) enum Start {
    Begin,
    Refresh,
    Countdowns(Capture),
    Tick { captured: Capture, amulets: VecDeque<i64> },
    EmblemWords(Capture),
    Prepare(Capture),
    Scan { remaining: Vec<i64>, board: Batch, invoked: Batch },
    LastWords { board: Batch, invoked: Batch },
    Board { remaining: Batch, invoked: Batch },
    Invoked(Batch),
    Draw,
}

impl Engine {
    pub(super) fn advance_start(&mut self, pi: i64, stage: Start) -> RuleResult<Option<Start>> {
        use Start::*;
        Ok(Some(match stage {
            Begin => {
                self.open_turn(pi)?;
                Refresh
            }
            Refresh => Countdowns(self.refresh_and_capture(pi)?),
            Countdowns(mut captured) => {
                captured.emblem_words = self.collect_emblem_countdowns(pi)?;
                let amulets = self
                    .p(pi)
                    .board
                    .iter()
                    .filter_map(BoardCard::as_amulet)
                    .filter(|a| a.countdown.is_some())
                    .map(|a| a.entity_id)
                    .collect();
                Tick { captured, amulets }
            }
            Tick { captured, mut amulets } => {
                if let Some(id) = amulets.pop_front() {
                    self.tick_countdown(pi, id)?;
                    Tick { captured, amulets }
                } else {
                    if let Some(events) = self.resolution.deferred_start_summons.take().filter(|events| !events.is_empty())
                    {
                        self.state.event_queue.extend(events);
                        self.settle()?;
                    }
                    EmblemWords(captured)
                }
            }
            EmblemWords(mut captured) => {
                self.run_emblem_last_words(pi, std::mem::take(&mut captured.emblem_words))?;
                Prepare(captured)
            }
            Prepare(timing) => {
                // A crest can fill the last slot or change the deck before this
                // scan. It cannot retroactively change the opening condition.
                let p = self.p(pi);
                if timing.eligible.is_empty()
                    && p.board.len() < self.cfg.max_board
                    && p.deck.len() == timing.deck_size
                    && p.deck_step() == timing.deck_step
                {
                    self.note_missing_invocations(pi, timing.invocation_checks);
                }
                Scan { remaining: timing.eligible, board: timing.board, invoked: Batch::new() }
            }
            Scan { mut remaining, board, mut invoked } => {
                if self.invoke_next(pi, &mut remaining, &mut invoked)? {
                    Scan { remaining, board, invoked }
                } else {
                    LastWords { board, invoked }
                }
            }
            LastWords { board, invoked } => {
                if self.end_last_words_deferral()? {
                    Board { remaining: board, invoked }
                } else {
                    LastWords { board, invoked }
                }
            }
            Board { mut remaining, invoked } => {
                if let Some(record) = remaining.pop_front() {
                    record.run(self, "回合开始")?;
                    Board { remaining, invoked }
                } else {
                    Invoked(invoked)
                }
            }
            Invoked(mut remaining) => {
                if let Some(record) = remaining.pop_front() {
                    record.run(self, "瞬念召唤")?;
                    Invoked(remaining)
                } else {
                    Draw
                }
            }
            Draw => {
                self.emit(GameEvent::new(EventType::TurnStarted, pi));
                self.draw(pi)?;
                self.stabilize()?;
                return Ok(None);
            }
        }))
    }

    fn open_turn(&mut self, pi: i64) -> RuleResult {
        // Both sides can lose followers in either half-turn. Expiry itself
        // can cause a death, and already runs under the new turn number.
        for player in &mut self.state.players {
            player.followers_destroyed_this_turn = 0;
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
        self.stabilize()?;
        Ok(())
    }

    fn refresh_and_capture(&mut self, pi: i64) -> RuleResult<Capture> {
        for p in self.state.players.iter_mut() {
            for e in p.emblems.iter_mut() {
                e.reset_turn_limits();
            }
        }
        if !self.state.listener_once_per_turn_used.is_empty() {
            self.state.listener_once_per_turn_used = Default::default();
        }
        let fp = self.state.first_player();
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
        p.cards_used_this_turn.clear();
        p.attackers_this_turn.clear();
        p.amulets_activated_this_turn.clear();
        p.max_mana = max_mana.min(p.max_mana + 1);
        p.mana = p.max_mana;
        self.begin_last_words_deferral()?;
        let invocation_checks = self.public_invocation_checks(pi, Trigger::TurnStart);
        let timing = Capture {
            board: self.collect_turn_start_records(pi),
            eligible: self.turn_start_invocation_candidates(pi, &invocation_checks),
            emblem_words: vec![],
            invocation_checks,
            deck_size: self.p(pi).deck.len(),
            deck_step: self.p(pi).deck_step(),
        };
        // Turn-start crests see the occupied slots before countdowns.
        // Only entry reactions wait, not the summons themselves.
        self.resolution.deferred_start_summons = Some(vec![]);
        self.dispatch_emblem_triggers("turn_start", Some(pi), None, None, None, true)?;
        Ok(timing)
    }

    fn collect_turn_start_records(&self, pi: i64) -> Batch {
        let mut out = Batch::new();
        for e in &self.p(pi).board {
            let Some(u) = e.as_unit().filter(|u| !u.printed_abilities_removed) else { continue };
            let raw = rb().operations_for(u.definition.card_id, Trigger::TurnStart);
            if raw.is_empty() {
                continue;
            }
            let source = Self::source_snapshot_from_board_card(e, pi);
            let ops = self.freeze_timing_operations(raw, pi, e.entity_id(), &source);
            if !ops.is_empty() {
                out.push_back(Frozen { card: e.definition(), entity: e.entity_id(), owner: pi, ops, source });
            }
        }
        out
    }

    fn tick_countdown(&mut self, pi: i64, id: i64) -> RuleResult {
        // A previous reaction can remove or replace the recorded amulet.
        let Some(left) = self
            .pm(pi)
            .board
            .iter_mut()
            .find(|e| e.entity_id() == id)
            .and_then(BoardCard::as_amulet_mut)
            .and_then(|a| a.countdown.as_mut())
        else {
            return Ok(());
        };
        *left -= 1;
        if *left <= 0 {
            self.destroy_amulet(id, Some(pi))?;
        }
        Ok(())
    }

    pub fn destroy_amulet(&mut self, id: i64, pi: Option<i64>) -> RuleResult {
        let owner = match pi {
            Some(p) => p,
            None => self.entity_owner(id)?,
        };
        let i = match self.board_index(owner, id) {
            None => return Ok(()),
            Some(i) => i,
        };
        self.pm(owner).board[i].as_amulet_mut().unwrap().pending_destroy = true;
        self.stabilize()?;
        Ok(())
    }
}
