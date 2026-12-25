//! Public hand exits, reveals and observed card movements.
use super::*;
use crate::val::Val;

impl Engine {
    /// A face-down card left the set of unknown slots. Opposing actions
    /// omit the slot, so a compatible copy can no longer be placed with
    /// certainty. Drop its tracking evidence, never its real game state.
    pub(super) fn obscure_hand_exit(&mut self, owner: i64, index: usize, revealed: bool) {
        if !revealed && !self.p(owner).hand[index].public_known {
            self.retire_tutor_matches(owner as u8, |_| true);
            if !self.p(owner).unplaced_copy_discounts.is_empty() {
                self.pm(owner).unplaced_copy_discounts = Default::default();
            }
            if !self.p(owner).hand_links.is_empty() {
                self.pm(owner).hand_links = Default::default();
            }
        }
        let p = &mut self.state.players[owner as usize];
        if p.hand[index].public_known
            || !p.hand.iter().any(|h| !h.public_known && (h.copy_source.is_some() || h.public_runtime.is_some()))
        {
            return;
        }
        let def = p.hand[index].definition;
        let mut possible = p.hand.iter().enumerate().filter(|(_, h)| {
            !h.public_known
                && (!revealed
                    || h.copy_source.as_deref().is_some_and(|s| s.anonymous_slot)
                    || h.could_be(owner, &self.public_tutors, &p.deck_changes, def))
        });
        let Some((first, _)) = possible.next() else { return };
        let Some((last, _)) = possible.next_back() else { return };
        // For example, either of two equally discounted draws may have
        // been played. The survivor still has exactly the same discount.
        let costs = |h: &HandCard| {
            (
                h.public_runtime.as_deref().and_then(|r| r.tutor_source),
                h.public_cost_modifiers().map(|m| (m.mode, m.amount, m.lifetime)).collect::<Vec<_>>(),
            )
        };
        let common_costs = revealed && p.hand[first].public_cost_modifiers().next().is_some() && {
            let expected = costs(&p.hand[first]);
            p.hand[first..=last].iter().filter(|h| !h.public_known).all(|h| costs(h) == expected)
        };
        // Different identities drawn from the same publicly replaced
        // deck are interchangeable. Different draw histories are not.
        let step = |h: &HandCard| h.public_runtime.as_deref().and_then(|r| r.deck_step);
        let common_step = step(&p.hand[first])
            .filter(|&n| revealed && p.hand[first..=last].iter().filter(|h| !h.public_known).all(|h| step(h) == Some(n)));
        for (i, h) in p.hand.iter_mut().enumerate() {
            // Even a different card may have moved if either side of
            // this slot could have been the one played.
            if !h.public_known && (first <= i && i <= last || h.copy_source.as_ref().is_some_and(|s| s.anonymous_slot)) {
                // A previously announced discount can still explain a
                // subsequent play after the hand position is lost. Never
                // inspect the picked card, its owner-only candidates or
                // cost modifiers inherited from the copied hand.
                if revealed
                    && h.copy_source.as_deref().is_some_and(|s| {
                        matches!(s.selection, CopySelection::Independent)
                            && !s.anonymous_slot
                            && s.candidate_owner.is_some()
                    })
                {
                    let mut costs = h.public_cost_modifiers();
                    if let Some(m) = costs.next() {
                        if costs.next().is_none()
                            && m.mode == CostChangeMode::Subtract
                            && m.amount > 0
                            && m.lifetime == ModifierLifetime::PERMANENT
                        {
                            hist_mut(&mut p.unplaced_copy_discounts).push(m.amount);
                        }
                    } else if let Some(n) = h.copy_source.as_ref().and_then(|s| s.folded_discount) {
                        hist_mut(&mut p.unplaced_copy_discounts).push(n);
                    }
                }
                if !common_costs || i < first || i > last {
                    h.public_runtime = None;
                }
                if (first..=last).contains(&i) && (common_step.is_some() || step(h).is_some()) {
                    h.public_runtime_mut().deck_step = common_step;
                }
                h.copy_source = None;
            }
        }
    }

    /// If the entire unknown hand is one without-replacement draw, revealing
    /// a member excludes one physical copy from the remaining pool. This is
    /// independent of the private slot, even for duplicate definitions.
    fn reveal_group_copy(&mut self, owner: i64, index: usize, paid: Option<i64>) -> bool {
        let p = self.p(owner);
        let Some(source) = p.hand[index].copy_source.as_deref() else { return false };
        if !matches!(source.selection, CopySelection::Group(_)) || source.candidate_owner == Some(owner) {
            return false;
        }
        let same_group = |h: &HandCard| {
            h.copy_source.as_deref().is_some_and(|s| {
                !s.anonymous_slot
                    && s.selection == source.selection
                    && s.candidate_owner == source.candidate_owner
                    && s.candidates.len() == source.candidates.len()
            })
        };
        if !p.hand.iter().filter(|h| !h.public_known).all(same_group) {
            return false;
        }
        // A reconstructed recipient may know the group but have no access
        // to the other player's candidate list. Keep that list redacted.
        if source.candidates.is_empty() {
            return true;
        }
        let shown = p.hand[index].definition;
        let options = source.exit_candidates(shown, paid, &p.hand[index]);
        let Some(&pos) = options.first() else { return false };
        // Equal printed names can have different costs and stats. Keep
        // every compatible assignment for a discard or an ambiguous price.
        let keep = !source.candidate_exits.is_empty()
            || options.iter().skip(1).any(|&i| source.candidate_runtime.get(i) != source.candidate_runtime.get(pos));
        for (i, h) in self.pm(owner).hand.iter_mut().enumerate() {
            if i != index && !h.public_known {
                let s = std::sync::Arc::make_mut(h.copy_source.as_mut().unwrap());
                if keep {
                    s.candidate_exits.push(options.clone());
                } else {
                    s.candidates.remove(pos);
                    if !s.candidate_runtime.is_empty() {
                        s.candidate_runtime.remove(pos);
                        s.candidate_runtime = CopyRuntime::compact(std::mem::take(&mut s.candidate_runtime));
                    }
                }
            }
        }
        true
    }

    /// A public return or a previously confirmed fusion is already known.
    pub(super) fn record_hand_reveal(&mut self, owner: i64, index: usize, paid: Option<i64>) {
        self.account_hand_reveal(owner, index, paid, false);
    }

    pub(super) fn record_visible_hand_exit(&mut self, owner: i64, index: usize, paid: Option<i64>) -> CardOrigin {
        let p = self.p(owner);
        let h = &p.hand[index];
        let mut origin = h.outgoing_origin();
        // A collectible granted in plain sight need not be the copy
        // that was played. Keep the grant for its owner only.
        if origin == CardOrigin::Generated
            && h.source_origin.is_none()
            && p.hand.iter().any(|c| {
                !c.public_known
                    && (c.copy_source.as_ref().is_some_and(|s| s.anonymous_slot)
                        || c.could_be(owner, &self.public_tutors, &p.deck_changes, h.definition))
            })
        {
            origin = CardOrigin::PrivateGrant;
        }
        if self.keep_grant_or_copy(owner, index) {
            return origin;
        }
        let already_known = self.conceal_crossed_cards(owner, index);
        self.account_hand_reveal(owner, index, paid, already_known);
        origin
    }

    fn account_hand_reveal(&mut self, owner: i64, index: usize, paid: Option<i64>, already_known: bool) {
        if self.p(owner).hand[index].public_known || self.reveal_group_copy(owner, index, paid) {
            return;
        }
        let accounted = !already_known && self.observe_linked_exit(owner, index);
        self.obscure_hand_exit(owner, index, true);
        let discounted_copy = self.match_unplaced_discount(owner, index, paid);
        let h = &self.p(owner).hand[index];
        // Ambiguous exits above drop every possible source tag together.
        // A surviving tag identifies a forced copy/transform, never an
        // original. Do not use h.origin to break a private tie.
        if already_known || accounted || discounted_copy || h.copy_source.is_some() {
            return;
        }
        let card = h.definition;
        let step = h.public_runtime.as_ref().and_then(|r| r.deck_step).unwrap_or(0);
        self.record_deck_reveal(owner, card, step);
        // A tutor refers to the original card, even if played using its
        // Accelerate or Crystallize mode. Never read a private hand discount.
        self.discharge_public_tutor(owner as u8, card, Some(card.cost), paid, paid.is_some_and(|v| v != card.cost));
    }

    /// Charge a compatible visible reduction once, just as for a public
    /// deck insertion. This is a possible attribution, not the identity
    /// of the private source. No credits survive an empty unknown hand.
    fn match_unplaced_discount(&mut self, owner: i64, index: usize, paid: Option<i64>) -> bool {
        let p = self.pm(owner);
        if p.unplaced_copy_discounts.is_empty() {
            return false;
        }
        let h = &p.hand[index];
        let cost = h.definition.cost;
        let left = p.hand.iter().filter(|x| !x.public_known).count().saturating_sub(1);
        let discounts = hist_mut(&mut p.unplaced_copy_discounts);
        let hit = paid
            .filter(|&v| v < cost && h.copy_source.is_none())
            .and_then(|v| discounts.iter().position(|&d| (cost - d).max(0) == v));
        if let Some(i) = hit {
            discounts.remove(i);
        }
        discounts.truncate(left);
        hit.is_some()
    }

    fn record_deck_reveal(&mut self, owner: i64, card: Card, through: usize) {
        let p = self.pm(owner);
        let prefix = &p.deck_changes[..through];
        let replaced = prefix.iter().any(|c| matches!(c, DeckChange::Replace(_)));
        let inserted = through > 0
            && DeckChange::insertion(prefix, through, card.card_id, &DeckChange::spent_insertions(&p.deck_changes))
                .is_some();
        let transformed =
            prefix.iter().any(|c| matches!(c, DeckChange::Transform { card_id, .. } if *card_id == card.card_id));
        let possible_original = p.initial_deck_size != Some(crate::deck::CONSTRUCTED_DECK_SIZE)
            || p.revealed_cards.len() < crate::deck::CONSTRUCTED_DECK_SIZE
                && (card.class_id == 0 || card.class_id == p.class_id)
                && p.revealed_cards.iter().filter(|c| c.name_index == card.name_index).count()
                    < crate::deck::MAX_COPIES_PER_NAME;
        if card.is_collectible && !replaced && !inserted && !transformed && possible_original {
            hist_mut(&mut p.revealed_cards).push(card);
        }
        if replaced || inserted || transformed || prefix.iter().any(|c| matches!(c, DeckChange::Unique { .. })) {
            hist_mut(&mut p.deck_changes).push(DeckChange::Shown { through, card_id: card.card_id });
        }
    }

    pub(super) fn log_public(&mut self, ev: &GameEvent) {
        if matches!(ev.etype, EventType::FollowerSummoned | EventType::AmuletEntered)
            && matches!(ev.metadata.get("via").and_then(|v| v.as_str()), Some("deck_summon" | "invocation"))
        {
            if let Some(card) = ev.metadata.get("card_id").and_then(|v| v.as_int()).and_then(|id| rb().card(id)) {
                self.record_deck_reveal(ev.player_index, card, self.p(ev.player_index).deck_step());
            }
        }
        let kind = match ev.etype {
            EventType::CardPlayed => 1,
            EventType::CardDiscarded => 2,
            EventType::CardAddedToHand => 3,
            EventType::CardReturnedToHand => 4,
            EventType::CardBanished => 5,
            _ => return,
        };
        let md = &ev.metadata;
        let card = match kind {
            3 if md.get("token").and_then(|v| v.as_bool()) != Some(true)
                || md.get("revealed").and_then(|v| v.as_bool()) == Some(false) =>
            {
                return
            }
            1 => match md.get("card") {
                Some(Val::Card(c)) => Some(*c),
                _ => md.get("card_id").and_then(|v| v.as_int()).and_then(|c| rb().card(c)),
            },
            2..=3 => md.get("card_id").and_then(|v| v.as_int()).and_then(|c| rb().card(c)),
            _ => match md.get("source") {
                Some(Val::Board(b)) => Some(b.card),
                _ => None,
            },
        };
        let Some(card) = card else { return };
        let e = PubCard {
            owner: ev.player_index.clamp(0, 1) as u8,
            kind,
            turn: self.state.turn().clamp(0, 255) as u8,
            card: (card.index + 1).min(u16::MAX as u32) as u16,
        };
        hist_mut(&mut self.public_log).push(e);
        if kind == 5 {
            let cause_str =
                md.get("replaced_leave_cause").or_else(|| md.get("cause")).and_then(|v| v.as_str()).unwrap_or("banish");
            let from_board = matches!(md.get("source"), Some(Val::Board(_)));
            self.record_public_banish(e.owner, card, cause_str, from_board);
        }
    }

    pub fn record_public_banish(&mut self, owner: u8, card: Card, cause: &str, from_board: bool) {
        self.record_encoded_banish(owner, card, encode_banish_cause(cause), from_board);
    }

    pub(crate) fn record_encoded_banish(&mut self, owner: u8, card: Card, cause: u8, from_board: bool) {
        let ctype = if card.is_follower {
            1u8
        } else if card.is_spell {
            2u8
        } else if card.is_amulet {
            3u8
        } else {
            0u8
        };
        hist_mut(&mut self.public_banished).push(PubBanish {
            owner,
            card: card.public_token(),
            cause,
            flags: (from_board as u8) | (ctype << 1),
        });
    }
}
