//! Create a hand card from a definition, bound target or copy source.
use super::*;

/// Board-to-hand "同名卡牌" copies whose text puts the card in hand face down.
const PRIVATE_BOARD_COPY_SOURCES: &[i64] = &[90074320]; // 天斧深渊

impl Engine {
    pub(super) fn execute_add_card(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let cid = match effect.card_id {
            None => return Err(EngineError::invariant("ADD_CARD requires a card_id")),
            Some(c) => c,
        };
        let def = match rb().card(cid) {
            None => return Err(EngineError::invariant(format!("Card {cid} not found for ADD_CARD"))),
            Some(d) => d,
        };
        let controller = self.fr(fid)?.controller;
        let owner = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        let origin = origin_for_added_card(def);
        let token = def.is_token() || origin == CardOrigin::Token;
        if self.p(owner).hand.len() >= self.cfg.max_hand {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None)?;
            }
            self.send_to_graveyard_full(owner, def, "hand_full", None, origin.is_derived(), origin, token, None);
            return Ok(());
        }
        let hid = self.append_hand_card(owner, DeckEntry::plain(def), origin, None);
        let hi = self.find_hand_card_req(owner, Some(hid))?;
        self.pm(owner).hand[hi].public_known = true;
        if let Some(tk) = &effect.target_key {
            let snap = Self::bound_hand_snapshot(owner, &self.p(owner).hand[hi]);
            self.bind_targets(fid, tk, &[hid], effect, Some(vec![snap]))?;
        }
        if let Some(mode) = effect.mode {
            let m = self.cost_modifier(effect, controller, mode);
            self.pm(owner).hand[hi].record_public_modifier(m.modifier_id);
            self.pm(owner).hand[hi].cost_modifiers.push(m);
        }
        let cost_after = self.p(owner).hand[hi].current_cost();
        let mut ev = GameEvent::new(EventType::CardAddedToHand, owner);
        ev.metadata = dict! {
            "card_id" => def.card_id,
            "entity_id" => hid,
            "card" => Val::Card(def),
            "origin" => origin.as_str(),
            "derived" => origin.is_derived(),
            "token" => token,
            "cost_after" => cost_after,
        };
        self.emit(ev);
        Ok(())
    }

    pub(super) fn bound_snapshot_for_effect(
        &self,
        effect: &Op,
        fid: u64,
        target_id: Option<i64>,
    ) -> RuleResult<Option<BoundTargetSnapshot>> {
        let (tk, tid) = match (&effect.target_key, target_id) {
            (Some(k), Some(t)) => (k, t),
            _ => return Ok(None),
        };
        Ok(self.fr(fid)?.binding_snapshots(tk).and_then(|v| v.iter().find(|s| s.entity_id == tid)).cloned())
    }

    pub(super) fn execute_copy_to_hand(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) -> RuleResult {
        let mut board_def: Option<Card> = None;
        let mut hand_src: Option<(i64, HandCard)> = None;
        if let Some(t) = target_id {
            if let Some(e) = self.try_find_board_entity(t) {
                board_def = Some(e.definition());
            } else {
                hand_src = (0..2).find_map(|o| self.find_hand_card(o, t).map(|i| (o, self.p(o).hand[i].clone())));
            }
        }
        let snap = self.bound_snapshot_for_effect(effect, fid, target_id)?;
        let (def, from_board) = match (board_def, &hand_src, snap) {
            (Some(d), _, _) => (d, true),
            (None, Some((_, hc)), _) => (hc.definition, false),
            (None, None, Some(s)) => (s.definition, s.zone.as_str() == "board"),
            _ => return Ok(()),
        };
        let controller = self.fr(fid)?.controller;
        let origin = origin_for_added_card(def);
        if self.p(controller).hand.len() >= self.cfg.max_hand {
            self.send_to_graveyard_full(controller, def, "hand_full", None, true, origin, def.is_token(), None);
            return Ok(());
        }
        let (hid, hi, exact_copy, revealed) = if let Some((src_owner, src_hc)) = hand_src {
            // "复制…以非公开形式加入手牌" (救世的英姿, 温泉度假猴): an exact copy of a
            // random card from the opponent's hand. The copier's opponent owns the
            // source hand, so it knows the copy is one of its own cards at that moment.
            let candidates: Option<Vec<Card>> = if src_owner != controller {
                Some(self.p(src_owner).hand.iter().map(|c| c.definition).collect())
            } else if src_hc.public_known {
                None
            } else {
                src_hc.copy_source.as_ref().map(|s| s.candidates.clone())
            };
            let public_known = src_owner == controller && src_hc.public_known;
            // Copying reveals the resulting card and its effects to the copier,
            // not the opponent's previous face-down card (e.g. 被侵略的世界).
            let so = Some(if src_owner == controller {
                src_hc.source_origin.unwrap_or(src_hc.origin)
            } else {
                CardOrigin::Unknown
            });
            let c = self.clone_hand_card_runtime(&src_hc, origin, so, public_known);
            let eid = c.entity_id;
            let p = self.pm(controller);
            p.hand.push(c);
            let idx = p.hand.len() - 1;
            if let Some(cands) = candidates {
                let owner = if src_owner != controller {
                    Some(src_owner)
                } else {
                    src_hc.copy_source.as_ref().and_then(|s| s.candidate_owner)
                };
                self.mark_private_copy_from(controller, idx, cands, owner);
                if src_owner != controller {
                    let states = self
                        .p(src_owner)
                        .hand
                        .iter()
                        .map(|h| {
                            let mut state = CopyRuntime::from_hand(h, self.turn());
                            if !h.fused_material_ids.is_empty() {
                                state.material_refs = self
                                    .fusion_material_records(src_owner, &h.fused_material_ids)?
                                    .iter()
                                    .map(|m| (m.owner != src_owner, m.consumed_sequence))
                                    .collect();
                            }
                            Ok(state)
                        })
                        .collect::<RuleResult<Vec<_>>>()?;
                    let s = std::sync::Arc::make_mut(
                        self.pm(controller).hand[idx]
                            .copy_source
                            .as_mut()
                            .ok_or_else(|| EngineError::invariant("missing hand copy source"))?,
                    );
                    s.exact_enemy_copy = true;
                    s.candidate_runtime = CopyRuntime::compact(states);
                }
            }
            (eid, idx, true, public_known)
        } else {
            let eid = self.append_hand_card(controller, DeckEntry::plain(def), origin, None);
            let idx = self.find_hand_card_req(controller, Some(eid))?;
            if from_board {
                // "同名卡牌" from a follower on the board: a base card whose identity
                // follows from the publicly chosen target. 天斧深渊's text says the card
                // goes to hand face down ("以非公开形式"), so it stays out of the public
                // view; search may still use the inferable identity. Whether the
                // opponent's client shows it is not live-verified.
                let scid = self.fr(fid)?.source_card_id;
                if PRIVATE_BOARD_COPY_SOURCES.contains(&scid) {
                    self.mark_private_copy(controller, idx, vec![def]);
                } else {
                    self.pm(controller).hand[idx].public_known = true;
                }
            }
            let public_known = self.p(controller).hand[idx].public_known;
            (eid, idx, false, public_known)
        };
        if let Some(mode) = effect.mode {
            let m = self.cost_modifier(effect, controller, mode);
            self.pm(controller).hand[hi].record_public_modifier(m.modifier_id);
            self.pm(controller).hand[hi].cost_modifiers.push(m);
        }
        let hc = self.p(controller).hand[hi].clone();
        let mut ev = GameEvent::new(EventType::CardAddedToHand, controller);
        ev.source_id = Some(hid);
        let mut md = dict! {
            "card_id" => def.card_id,
            "card" => Val::Card(def),
            "source" => Val::Hand(Box::new(hc.clone())),
            "origin" => origin.as_str(),
            "derived" => true,
            "token" => def.is_token(),
            "copied_from_entity_id" => target_id,
            "revealed" => revealed,
            "cost_after" => hc.current_cost(),
        };
        if exact_copy {
            md.set("exact_copy", true);
        }
        ev.metadata = md;
        self.emit(ev);
        Ok(())
    }

    pub(super) fn execute_copy_leftmost_hand_to_hand(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let controller = self.fr(fid)?.controller;
        let n = (effect.amount.max(0) as usize).min(self.p(controller).hand.len());
        if self.p(controller).hand_span.is_some_and(|[lo, _]| lo < n) {
            self.pm(controller).retire_hand_span();
        }
        let sources: Vec<HandCard> = self.p(controller).hand[..n].to_vec();
        for src in &sources {
            let origin = origin_for_added_card(src.definition);
            if self.p(controller).hand.len() >= self.cfg.max_hand {
                self.hand_full_to_graveyard(controller, src.definition);
                continue;
            }
            // 星辉女神: a copy of one's own leftmost card is exactly as known as its source.
            let c =
                self.copy_hand_runtime(src, origin, Some(src.source_origin.unwrap_or(src.origin)), src.public_known, true);
            let eid = c.entity_id;
            let p = self.pm(controller);
            p.hand.push(c.clone());
            let mut ev = GameEvent::new(EventType::CardAddedToHand, controller);
            ev.source_id = Some(eid);
            ev.metadata = dict! {
                "card_id" => c.card_id(),
                "card" => Val::Card(c.definition),
                "source" => Val::Hand(Box::new(c.clone())),
                "origin" => c.origin.as_str(),
                "derived" => true,
                "token" => c.definition.is_token(),
                "copied_from_entity_id" => src.entity_id,
                "revealed" => c.public_known,
                "exact_copy" => true,
                "cost_after" => c.current_cost(),
            };
            self.emit(ev);
        }
        Ok(())
    }

    pub(super) fn execute_copy_random_enemy_deck_to_hand(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let controller = self.fr(fid)?.controller;
        let deck_len = self.p(1 - controller).deck.len();
        if deck_len == 0 {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None)?;
            }
            return Ok(());
        }
        let mut copied: Vec<HandCard> = vec![];
        let k = (effect.amount.max(0) as usize).min(deck_len);
        let idx = self.rng.sample_indices(deck_len, k);
        let selected: Vec<DeckEntry> = idx.iter().map(|&i| self.p(1 - controller).deck[i].clone()).collect();
        // Private copies; the deck owner knows its deck contents, not which were picked.
        let (candidates, states) = self.deck_copy_candidates(1 - controller);
        let group = CopySelection::Group(self.state.next_entity_id);
        for raw in selected {
            let def = raw.card;
            let origin = origin_for_added_card(def);
            if self.p(controller).hand.len() >= self.cfg.max_hand {
                self.hand_full_to_graveyard(controller, def);
                continue;
            }
            let hid = self.append_hand_card(controller, DeckEntry::plain(def), origin, Some(CardOrigin::Deck));
            let hi = self.find_hand_card_req(controller, Some(hid))?;
            if let Some(m) = &raw.mods {
                self.apply_deck_mods_to_hand(controller, hi, m);
            }
            self.mark_copy_selection(controller, hi, candidates.clone(), Some(1 - controller), group);
            let source = std::sync::Arc::make_mut(
                self.pm(controller).hand[hi]
                    .copy_source
                    .as_mut()
                    .ok_or_else(|| EngineError::invariant("missing hand copy source"))?,
            );
            source.exact_enemy_copy = true;
            source.candidate_runtime = states.clone();
            let hc = self.p(controller).hand[hi].clone();
            let mut ev = GameEvent::new(EventType::CardAddedToHand, controller);
            ev.source_id = Some(hid);
            ev.metadata = dict! {
                "card_id" => def.card_id,
                "card" => Val::Card(def),
                "source" => Val::Hand(Box::new(hc.clone())),
                "origin" => hc.origin.as_str(),
                "derived" => true,
                "token" => def.is_token() || hc.origin == CardOrigin::Token,
                "copied_from_zone" => "enemy_deck",
                "revealed" => false,
                "exact_copy" => true,
                "cost_after" => hc.current_cost(),
            };
            copied.push(hc);
            self.emit(ev);
        }
        if let Some(tk) = &effect.target_key {
            // Snapshots of the copies as they are now (still in hand while
            // their events wait in the queue).
            let snaps: Vec<BoundTargetSnapshot> = copied
                .iter()
                .map(|c| match self.find_hand_card(controller, c.entity_id) {
                    Some(i) => Self::bound_hand_snapshot(controller, &self.p(controller).hand[i]),
                    None => Self::bound_hand_snapshot(controller, c),
                })
                .collect();
            let ids: Vec<i64> = copied.iter().map(|c| c.entity_id).collect();
            self.bind_targets(fid, tk, &ids, effect, Some(snaps))?;
        }
        Ok(())
    }
}
