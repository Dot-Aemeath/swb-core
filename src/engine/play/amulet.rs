//! Both amulet forms enter before their effects. Crystallize keeps its
//! hand identity and stores the mode for later board and history queries.
use super::*;

impl Engine {
    pub(super) fn play_amulet(&mut self, mut play: Play) -> RuleResult {
        let cp = self.current_player();
        let form = play.plan.form;
        let card = form.card;
        let crystal = form.mode.filter(|m| m.is_crystallize());
        let eid = if crystal.is_some() { play.hand.entity_id } else { self.state.allocate_entity_id() };
        let mut a = Amulet::new(card, eid, play.origin).with_oid(self.new_oid());
        a.entered_turn = self.turn();
        a.source_origin = play.source_origin;
        a.fused_material_ids = std::mem::take(&mut play.hand.fused_material_ids);
        let mut opts = StartOpts::default();
        let (ops, label) = match crystal {
            Some(m) => {
                a.countdown = m.countdown;
                a.play_mode_id = Some(m.mode_id.clone());
                (m.operations.clone(), "结晶")
            }
            None => {
                a.countdown = rb().countdown_for(card.card_id);
                opts.source_cost = Some(play.plan.hand_cost);
                (play.resolved_ops(card.operations(Trigger::Play).clone()), play.entry_label(false))
            }
        };
        self.pm(cp).board.push(BoardCard::Amulet(a));
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(eid))?));
        let played = self.capture_play(play.plan, eid, snap.clone());
        let mut ev = GameEvent::new(EventType::AmuletEntered, cp);
        ev.source_id = Some(eid);
        ev.metadata = dict! {"source" => snap.clone()};
        if form.kind() == Some(PlayModeKind::Enhance) {
            ev.metadata.set("mode_id", Val::Str(form.mode_id()));
        }
        let entered = self.capture_event(ev);
        let depth = self.state.effect_stack.len();
        let has_text = !ops.is_empty();
        if has_text {
            self.queue_effects(
                card,
                Some(eid),
                ops,
                cp,
                label,
                StartOpts { deferred_events: vec![played, entered], ..opts },
            )?;
        } else {
            self.state.event_queue.extend([played, entered]);
        }
        self.initialize_earth_sigil(eid, cp)?;
        if !play.burst.metadata.is_empty() {
            let source = self.try_find_board_entity(eid).map(|e| Val::Board(ObjRef::of(e))).unwrap_or(snap);
            play.burst.emit(self, card, eid, source);
        }
        if has_text {
            self.continue_effects()?;
        } else if self.state.effect_stack.len() > depth {
            // Inferred for 11003210. Deliver play, entry and banish events
            // before a frame created by stacking the sigil.
            self.resolve_event_queue()?;
            if self.state.pending_choice().is_none() {
                self.continue_effects_depth(Some(depth))?;
            }
        }
        Ok(())
    }
}
