//! Graveyard entries, reanimation and necromancy.
use super::*;

impl Engine {
    fn graveyard_index(&self, pi: i64, id: Option<i64>) -> Option<usize> {
        let id = id?;
        self.p(pi).graveyard.iter().position(|g| g.entity_id == id)
    }

    pub(super) fn execute_summon_from_graveyard(
        &mut self,
        _effect: &OpRef,
        fid: u64,
        target_id: Option<i64>,
    ) -> RuleResult {
        let f = self.fr(fid)?;
        let (controller, scid) = (f.controller, f.source_card_id);
        let gi = match self.graveyard_index(controller, target_id) {
            None => return Ok(()),
            Some(i) => i,
        };
        let gc = self.p(controller).graveyard[gi].clone();
        let uid = match self.summon_follower_to_board(
            controller,
            gc.definition,
            "summon_from_graveyard",
            FollowerEntry {
                entity_id: Some(gc.entity_id),
                source_origin: gc.source_origin,
                ..FollowerEntry::from(gc.origin)
            },
        ) {
            None => return Ok(()),
            Some(u) => u,
        };
        if let Some(i) = self.p(controller).graveyard.iter().position(|g| *g == gc) {
            hist_mut(&mut self.pm(controller).graveyard).remove(i);
        }
        let mut ev = GameEvent::new(EventType::GraveyardCardSummoned, controller);
        ev.source_id = Some(uid);
        ev.metadata = dict! {
            "card_id" => gc.definition.card_id,
            "entity_id" => uid,
            "source_card_id" => scid,
            "from_zone" => "graveyard",
            "to_zone" => "board",
            "cause" => "summon_from_graveyard",
            "origin" => gc.origin.as_str(),
            "derived" => gc.derived,
            "token" => gc.token,
        };
        self.emit(ev);
        let (o, d) = {
            let u = self.find_unit(uid)?;
            (u.origin, u.definition)
        };
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(uid))?));
        let mut ev = GameEvent::new(EventType::FollowerSummoned, controller);
        ev.source_id = Some(uid);
        ev.metadata = dict! {
            "source" => snap,
            "card_id" => d.card_id,
            "via" => "summon_from_graveyard",
            "origin" => o.as_str(),
            "derived" => o.is_derived(),
            "token" => d.is_token() || o == CardOrigin::Token,
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_return_from_graveyard_to_hand(
        &mut self,
        _effect: &OpRef,
        fid: u64,
        target_id: Option<i64>,
    ) -> RuleResult {
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let gi = match self.graveyard_index(controller, target_id) {
            None => return Ok(()),
            Some(i) => i,
        };
        if self.p(controller).hand.len() >= self.cfg.max_hand {
            return Ok(());
        }
        let gc = hist_mut(&mut self.pm(controller).graveyard).remove(gi);
        let mut c = Self::make_hand_card(gc.definition, gc.entity_id, gc.origin, gc.source_origin, &[]);
        // The graveyard is a public zone.
        c.public_known = true;
        let p = self.pm(controller);
        p.hand.push(c);
        let mut ev = GameEvent::new(EventType::GraveyardCardReturned, controller);
        ev.source_id = seid;
        ev.target_id = Some(gc.entity_id);
        ev.metadata = dict! {
            "card_id" => gc.definition.card_id,
            "entity_id" => gc.entity_id,
            "source_card_id" => scid,
            "from_zone" => "graveyard",
            "to_zone" => "hand",
            "cause" => "return_from_graveyard",
            "origin" => gc.origin.as_str(),
            "derived" => gc.derived,
            "token" => gc.token,
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_banish_from_graveyard(
        &mut self,
        _effect: &OpRef,
        fid: u64,
        target_id: Option<i64>,
    ) -> RuleResult {
        let f = self.fr(fid)?;
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let gi = match self.graveyard_index(controller, target_id) {
            None => return Ok(()),
            Some(i) => i,
        };
        let gc = hist_mut(&mut self.pm(controller).graveyard).remove(gi);
        hist_mut(&mut self.pm(controller).banished).push(gc.definition);
        let mut ev = GameEvent::new(EventType::GraveyardCardBanished, controller);
        ev.source_id = seid;
        ev.target_id = Some(gc.entity_id);
        ev.metadata = dict! {
            "card_id" => gc.definition.card_id,
            "entity_id" => gc.entity_id,
            "source_card_id" => scid,
            "from_zone" => "graveyard",
            "to_zone" => "banished",
            "cause" => "banish_from_graveyard",
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_necromancy(&mut self, effect: &OpRef, fid: u64, _target_id: Option<i64>) -> RuleResult {
        let cost = effect.amount;
        let f = self.fr(fid)?.clone();
        let p = self.pm(f.controller);
        let before = p.shadows;
        if !p.consume_shadows(cost) {
            return Ok(());
        }
        let after = p.shadows;
        let mut ev = GameEvent::new(EventType::NecromancyActivated, f.controller);
        ev.amount = cost;
        ev.metadata = dict! {"shadows_before" => before, "shadows_after" => after, "source_card_id" => f.source_card_id};
        self.emit(ev);
        let mut ev = GameEvent::new(EventType::ShadowsChanged, f.controller);
        ev.amount = cost;
        ev.metadata = dict! {"change" => "spend", "shadows_before" => before, "shadows_after" => after};
        self.emit(ev);
        self.queue_effects_from_frame(&f, effect.necromancy_operations.clone(), "死灵术", None)?;
        Ok(())
    }

    pub(super) fn execute_reanimate(&mut self, effect: &OpRef, fid: u64, _target_id: Option<i64>) -> RuleResult {
        let f = self.fr(fid)?;
        let (controller, scid) = (f.controller, f.source_card_id);
        let max_cost = effect.amount;
        let cands: Vec<DestroyedFollowerRecord> = self
            .state
            .destroyed_followers
            .iter()
            .filter(|r| r.owner == controller && r.definition.cost <= max_cost && r.definition.is_follower)
            .cloned()
            .collect();
        if cands.is_empty() {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None)?;
            }
            return Ok(());
        }
        let mc = cands.iter().map(|r| r.definition.cost).max().unwrap();
        let best: Vec<&DestroyedFollowerRecord> = cands.iter().filter(|r| r.definition.cost == mc).collect();
        let chosen = best[self.rng.choice_index(best.len())].clone();
        let so = chosen.source_origin.unwrap_or(chosen.origin);
        let uid = match self.summon_follower_to_board(
            controller,
            chosen.definition,
            "reanimate",
            FollowerEntry { source_origin: Some(so), ..FollowerEntry::from(CardOrigin::Reanimated) },
        ) {
            None => {
                if let Some(tk) = &effect.target_key {
                    self.bind_targets(fid, tk, &[], effect, None)?;
                }
                return Ok(());
            }
            Some(u) => u,
        };
        if let Some(tk) = &effect.target_key {
            self.bind_targets(fid, tk, &[uid], effect, None)?;
        }
        let mut ev = GameEvent::new(EventType::ReanimateResolved, controller);
        ev.amount = max_cost;
        ev.metadata = dict! {
            "reanimated_card_id" => chosen.definition.card_id,
            "new_entity_id" => uid,
            "source_card_id" => scid,
            "origin" => "reanimated",
            "derived" => true,
            "token" => chosen.definition.is_token() || chosen.token,
            "was_derived" => chosen.derived,
            "was_token" => chosen.token,
            "source_origin" => so.as_str(),
        };
        self.emit(ev);
        let u = self.find_unit(uid)?;
        let (o, d) = (u.origin, u.definition);
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(uid))?));
        let mut ev = GameEvent::new(EventType::FollowerSummoned, controller);
        ev.source_id = Some(uid);
        ev.metadata = dict! {
            "source" => snap,
            "card_id" => d.card_id,
            "via" => "reanimate",
            "origin" => o.as_str(),
            "derived" => o.is_derived(),
            "token" => d.is_token() || o == CardOrigin::Token,
        };
        self.emit(ev);
        Ok(())
    }
}
