//! Construct an effect frame once, recording indices and immutable input.
use super::*;

#[derive(Default, Clone)]
pub struct StartOpts {
    pub move_source_to_graveyard: bool,
    pub hand_source_entity_id: Option<i64>,
    pub listener: Option<ListenerActivation>,
    pub deferred_events: Vec<GameEvent>,
    pub fusion_materials: Option<Vec<FusionMaterial>>,
    pub source_snapshot: Option<SourceStateSnapshot>,
    pub source_spellboost_count: i64,
    pub source_cost: Option<i64>,
    pub attack_target_entity_id: Option<i64>,
}

impl Engine {
    /// A completed frame owns every event it deferred. Nested drivers stop
    /// at their caller's depth, so retired frame ids cannot be used again.
    pub(super) fn finish_frame(&mut self, completed: bool) -> RuleResult {
        let frame = self.state.effect_stack.pop().ok_or_else(|| EngineError::invariant("missing active effect frame"))?;
        let ran_deferred_merge = !frame.deferred_merges.is_empty() && !self.terminated();
        if ran_deferred_merge {
            for &(eid, pi) in &frame.deferred_merges {
                if self.terminated() {
                    break;
                }
                self.merge_stacking_amulet(eid, pi)?;
            }
        }
        // Deferred play events go after everything the frame's text
        // (and post-frame Clue/Earth Sigil merges) queued and before
        // what its completion emits (SpellResolved, batch steps).
        let deferred_at = self.state.event_queue.len();
        // Terminal snapshots credit a completed spell's shadow even
        // on a lethal final hit. No resolution events run after death.
        if frame.move_source_to_graveyard && self.terminated() && completed {
            self.pm(frame.controller).add_shadows(1);
        } else if frame.move_source_to_graveyard && !self.terminated() {
            self.send_to_graveyard(
                frame.controller,
                frame.source_card,
                "spell_resolved",
                frame.hand_source_entity_id,
                frame.hand_source_origin.unwrap_or(CardOrigin::Unknown),
                frame.hand_source_origin_parent,
            );
            let mut ev = GameEvent::new(EventType::SpellResolved, frame.controller);
            ev.metadata = crate::dict! {"card_id" => frame.source_card_id};
            self.emit(ev);
        }
        if let Some(b) = frame.emblem_batch_id {
            self.record_emblem_frame_activation(&frame);
            self.queue_next_emblem_trigger(b)?;
        }
        if let Some(b) = frame.listener_batch_id {
            self.queue_next_card_listener(b)?;
        }
        if let Some(b) = frame.emblem_expiration_batch_id {
            self.complete_emblem_expiration(b, frame.expiring_emblem_owner, frame.expiring_emblem_entity_id)?;
        }
        // Merging stacks kills nothing. It must not bring waiting Last Words
        // forward, ahead of the event which is still open.
        let played = !frame.deferred_events.is_empty();
        if played || ran_deferred_merge {
            if played {
                let at = deferred_at.min(self.state.event_queue.len());
                for (k, ev) in frame.deferred_events.into_iter().enumerate() {
                    self.state.event_queue.insert(at + k, ev);
                }
            }
            self.resolve_event_queue()?;
            if played && self.state.pending_choice().is_none() {
                self.stabilize()?;
            }
        }
        Ok(())
    }

    pub fn start_effects(
        &mut self,
        card: Card,
        source_entity_id: Option<i64>,
        operations: Ops,
        controller: i64,
        label: &str,
        opts: StartOpts,
    ) -> RuleResult {
        self.queue_effects(card, source_entity_id, operations, controller, label, opts)?;
        self.continue_effects()?;
        Ok(())
    }

    /// Returns the index of the pushed frame in `state.effect_stack`.
    pub fn queue_effects(
        &mut self,
        card: Card,
        source_entity_id: Option<i64>,
        operations: Ops,
        controller: i64,
        label: &str,
        opts: StartOpts,
    ) -> RuleResult<usize> {
        if !matches!(controller, 0 | 1) {
            return Err(EngineError::invariant("invalid effect controller"));
        }
        let fusion_materials = match opts.fusion_materials {
            Some(f) => f,
            None => {
                let mut fm = vec![];
                if let Some(sid) = source_entity_id {
                    if let Some(src) = self.try_find_board_entity(sid) {
                        if !src.fused_material_ids().is_empty() {
                            let ids = src.fused_material_ids();
                            let owner = self.entity_owner(sid)?;
                            fm = self.fusion_material_records(owner, ids)?;
                        }
                    }
                }
                fm
            }
        };
        let mut f = EffectFrame::new(controller, card, source_entity_id, operations);
        f.source_snapshot = opts.source_snapshot;
        f.source_spellboost_count = opts.source_spellboost_count;
        f.source_cost = opts.source_cost.unwrap_or(card.cost);
        f.fusion_materials = fusion_materials;
        f.label = Str::owned(label);
        f.move_source_to_graveyard = opts.move_source_to_graveyard;
        f.hand_source_entity_id = opts.hand_source_entity_id;
        f.listener = opts.listener;
        f.deferred_events = opts.deferred_events;
        f.attack_target_entity_id = opts.attack_target_entity_id;
        f.fid = self.next_fid;
        self.next_fid += 1;
        self.state.effect_stack.push(f);
        Ok(self.state.effect_stack.len() - 1)
    }

    pub fn queue_effects_from_frame(
        &mut self,
        parent: &EffectFrame,
        operations: Ops,
        label: &str,
        distributed_value: Option<i64>,
    ) -> RuleResult<usize> {
        let ci = self.queue_effects(
            parent.source_card,
            parent.source_entity_id,
            operations,
            parent.controller,
            label,
            StartOpts {
                fusion_materials: Some(parent.fusion_materials.clone()),
                source_snapshot: parent.source_snapshot.clone(),
                source_spellboost_count: parent.source_spellboost_count,
                source_cost: Some(parent.source_cost),
                ..Default::default()
            },
        )?;
        let c = &mut self.state.effect_stack[ci];
        c.is_subframe = true;
        // Share the ability's identity, never the batch completion token
        // or the responsibility to move the resolved spell to graveyard.
        c.hand_source_entity_id = parent.hand_source_entity_id;
        c.emblem_activation_owner = parent.emblem_activation_owner;
        c.emblem_activation_entity_id = parent.emblem_activation_entity_id;
        c.expiring_emblem_owner = parent.expiring_emblem_owner;
        c.expiring_emblem_entity_id = parent.expiring_emblem_entity_id;
        c.listener = parent.listener;
        c.listener_activation_count = parent.listener_activation_count;
        c.event_source_entity_id = parent.event_source_entity_id;
        c.event_source_base_cost = parent.event_source_base_cost;
        c.attack_target_entity_id = parent.attack_target_entity_id;
        c.rally_override = parent.rally_override;
        c.distributed_value = distributed_value.unwrap_or(parent.distributed_value);
        c.target_bindings = parent.target_bindings.inherited();
        Ok(ci)
    }
}
