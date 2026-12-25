//! Persistent records of entering play, destruction and graveyard arrival.
//! Recording a graveyard entry also emits the associated shadow change.
use super::*;
use crate::dict;

impl Engine {
    #[allow(clippy::too_many_arguments)]
    pub(in crate::engine) fn send_to_graveyard_full(
        &mut self,
        pi: i64,
        card: Card,
        cause: &'static str,
        source_entity_id: Option<i64>,
        derived: bool,
        origin: CardOrigin,
        token: bool,
        source_origin: Option<CardOrigin>,
    ) -> GraveyardCard {
        let eid = match source_entity_id {
            Some(e) => e,
            None => self.state.allocate_entity_id(),
        };
        let p = self.pm(pi);
        let seq = p.next_graveyard_sequence;
        p.next_graveyard_sequence += 1;
        let gc = GraveyardCard::new(card, eid, pi, seq, cause, derived, origin, token, source_origin);
        hist_mut(&mut p.graveyard).push(gc.clone());
        let before = p.shadows;
        p.add_shadows(1);
        let after = p.shadows;
        let mut ev = GameEvent::new(EventType::GraveyardEntered, pi);
        ev.source_id = source_entity_id;
        ev.amount = 1;
        if self.record_events || rb().has_listener_event(EventType::GraveyardEntered) {
            ev.metadata = dict! {
                "card_id" => card.card_id,
                "entity_id" => eid,
                "cause" => cause,
                "derived" => gc.derived,
                "origin" => origin.as_str(),
                "token" => gc.token,
                "shadows_before" => before,
                "shadows_after" => after,
            };
        }
        self.emit(ev);
        let mut ev = GameEvent::new(EventType::ShadowsChanged, pi);
        ev.amount = 1;
        if self.record_events || rb().has_listener_event(EventType::ShadowsChanged) {
            ev.metadata = dict! {"change" => "gain", "shadows_before" => before, "shadows_after" => after};
        }
        self.emit(ev);
        gc
    }

    pub fn send_to_graveyard(
        &mut self,
        pi: i64,
        card: Card,
        cause: &'static str,
        source_entity_id: Option<i64>,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
    ) -> GraveyardCard {
        self.send_to_graveyard_full(pi, card, cause, source_entity_id, false, origin, false, source_origin)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_destroyed_follower(
        &mut self,
        pi: i64,
        def: Card,
        cause: DeathCause,
        derived: bool,
        token: bool,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
    ) {
        let r = DestroyedFollowerRecord::new(
            def,
            pi,
            self.state.next_death_sequence,
            cause,
            derived,
            token,
            origin,
            source_origin,
            self.turn(),
        );
        hist_mut(&mut self.state.destroyed_followers).push(r);
        self.state.next_death_sequence += 1;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_destroyed_amulet(
        &mut self,
        pi: i64,
        def: Card,
        cause: DeathCause,
        derived: bool,
        token: bool,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
        play_mode_id: Option<Str>,
        summon_countdown: Option<i64>,
    ) {
        let r = DestroyedAmuletRecord::new(
            def,
            pi,
            self.state.next_death_sequence,
            cause,
            derived,
            token,
            origin,
            source_origin,
            self.turn(),
            play_mode_id,
            summon_countdown,
        );
        hist_mut(&mut self.state.destroyed_amulets).push(r);
        self.state.next_death_sequence += 1;
    }

    pub fn record_follower_entry(&mut self, pi: i64, def: Card, cause: &'static str) {
        let r = FollowerEntryRecord {
            definition: def,
            owner: pi,
            entry_sequence: self.state.next_follower_entry_sequence,
            entered_turn: self.turn(),
            entry_cause: cause,
            cause_v4: crate::state::entry_cause_v4_code(cause),
        };
        let cur_len = self.state.follower_entries.len();
        if cur_len == 0 && self.state.entry_cached_len != 0 {
            self.state.entry_artifacts = [0; 2];
            self.state.entry_subjects = [0; 2];
            self.state.entry_drache = [0; 2];
            self.state.entry_cached_len = 0;
        }
        if self.state.entry_cached_len == cur_len {
            let tag = def.flags.entry_tag;
            if tag != 0 && (pi == 0 || pi == 1) {
                let side = pi as usize;
                match tag {
                    1..=11 if def.tribe_id == 14 => self.state.entry_artifacts[side] |= 1 << (tag - 1),
                    12 => self.state.entry_subjects[side] = (self.state.entry_subjects[side] + 1).min(5),
                    13 => self.state.entry_drache[side] = self.state.entry_drache[side].saturating_add(1),
                    _ => {}
                }
            }
            self.state.entry_cached_len = cur_len + 1;
        }
        hist_mut(&mut self.state.follower_entries).push(r);
        self.state.next_follower_entry_sequence += 1;
    }
}
