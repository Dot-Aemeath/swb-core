//! Deck draws, filtered draws and empty-deck outcomes.
use super::*;
use crate::dict;
use crate::eval::deck_filter_matches_entry;
use crate::val::Val;
impl Engine {
    pub fn draw(&mut self, pi: i64) -> RuleResult<Option<BoundTargetSnapshot>> {
        if !self.p(pi).deck.is_empty() {
            let entry = self.pm(pi).deck.pop_card().unwrap();
            return Ok(Some(self.receive_drawn(pi, entry, None)));
        }
        let outcome = self.p(pi).empty_deck_outcome;
        let winner = if outcome == EmptyDeckOutcome::Victory { pi } else { 1 - pi };
        self.state.finish(winner)?;
        let mut ev = GameEvent::new(EventType::EmptyDeckDrawResolved, pi);
        ev.metadata = dict! {"outcome" => outcome.as_str(), "winner" => winner, "reason" => "draw"};
        self.emit(ev);
        Ok(None)
    }

    fn receive_drawn(&mut self, pi: i64, entry: DeckEntry, filter: Option<Option<&DeckFilter>>) -> BoundTargetSnapshot {
        let drawn_cost = entry.cost();
        let cid = entry.card.card_id;
        if self.p(pi).hand.len() < self.cfg.max_hand {
            let hid = self.append_hand_card(pi, entry, CardOrigin::Deck, None);
            let hi = self.find_hand_card(pi, hid).unwrap();
            let step = self.p(pi).deck_step();
            if step > 0 {
                // The announced draw and the deck it searched refer to
                // one position until a later ambiguous exit loses it.
                let tutor = filter.flatten().and_then(|_| self.state.effect_stack.last().map(|f| f.source_card.card_id));
                let visible = self.pm(pi).hand[hi].public_runtime_mut();
                visible.deck_step = Some(step);
                visible.tutor_source = tutor;
            }
            let (bound, public_known, hc_box) = {
                let hc_ref = &self.p(pi).hand[hi];
                (Self::bound_hand_snapshot(pi, hc_ref), hc_ref.public_known, Box::new(hc_ref.clone()))
            };
            let mut md = dict! {"card_id" => cid, "source" => Val::Hand(hc_box)};
            if let Some(df) = filter {
                if let Some(f) = df {
                    if !public_known {
                        self.record_public_tutor(pi, f);
                    }
                }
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
            return bound;
        }
        let gc = self.send_to_graveyard(pi, entry.card, "overdraw", None, CardOrigin::Deck, None);
        Self::bound_graveyard_snapshot(&gc, Some(drawn_cost))
    }

    pub fn draw_filtered(&mut self, pi: i64, df: Option<&DeckFilter>, excluded: &[Str]) -> Option<BoundTargetSnapshot> {
        self.draw_filtered_with_extreme(pi, df, excluded, None)
    }

    pub(in crate::engine) fn draw_filtered_with_extreme(
        &mut self,
        pi: i64,
        df: Option<&DeckFilter>,
        excluded: &[Str],
        extreme: Option<CandidateExtreme>,
    ) -> Option<BoundTargetSnapshot> {
        let mut cands: Vec<usize> = self
            .p(pi)
            .deck
            .iter()
            .enumerate()
            .filter(|(_, c)| !excluded.contains(&c.card.name) && df.is_none_or(|f| deck_filter_matches_entry(f, c)))
            .map(|(i, _)| i)
            .collect();
        if cands.is_empty() {
            return None;
        }
        if matches!(extreme, Some(CandidateExtreme::HighestCost | CandidateExtreme::LowestCost)) {
            let deck = &self.p(pi).deck;
            let best = if extreme == Some(CandidateExtreme::HighestCost) {
                cands.iter().map(|&i| deck[i].cost()).max().unwrap()
            } else {
                cands.iter().map(|&i| deck[i].cost()).min().unwrap()
            };
            cands.retain(|&i| deck[i].cost() == best);
        }
        let i = cands[self.rng.choice_index(cands.len())];
        let entry = self.pm(pi).deck.remove(i);
        Some(self.receive_drawn(pi, entry, Some(df)))
    }
}
