//! Drawing, tutoring, redrawing and recording public search evidence.
use super::*;

impl Engine {
    pub(super) fn execute_draw(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let dp = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        if effect.amount > 0 && !effect.conditions.is_empty() && !self.p(dp).deck.is_empty() {
            // These extra draws, unlike a preceding tutor, belong
            // to the now publicly known distinct-name deck.
            self.note_unique_payoff(controller, effect);
        }
        let mut snaps = vec![];
        for _ in 0..effect.amount.max(0) {
            if let Some(s) = self.draw(dp)? {
                snaps.push(s);
            }
            if self.terminated() {
                break;
            }
        }
        if let Some(tk) = &effect.target_key {
            let ids: Vec<i64> = snaps.iter().map(|s| s.entity_id).collect();
            self.bind_targets(fid, tk, &ids, effect, Some(snaps))?;
        }
        Ok(())
    }

    pub(super) fn execute_draw_filtered(&mut self, effect: &OpRef, fid: u64) -> RuleResult {
        let frame = self.fr(fid)?;
        let controller = frame.controller;
        let dp = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        let previous = self.public_tutors.len();
        let mut snaps: Vec<BoundTargetSnapshot> = vec![];
        let mut names: Vec<Str> = vec![];
        for _ in 0..effect.amount.max(0) {
            let excluded: Vec<Str> = if effect.distinct_card_names { names.clone() } else { vec![] };
            if let Some(s) =
                self.draw_filtered_with_extreme(dp, effect.deck_filter.as_ref(), &excluded, effect.candidate_extreme)
            {
                if !names.contains(&s.card_name) {
                    names.push(s.card_name.clone());
                }
                snaps.push(s);
            } else {
                // Only a search over the whole filter proves
                // absence. Missing a second distinct name says
                // nothing about duplicates of the first draw.
                if excluded.is_empty() {
                    if let Some(df) = &effect.deck_filter {
                        self.note_exhausted_search(dp, df, vec![]);
                    }
                }
                break;
            }
        }
        // Only successful draws into hand produce a constraint.
        // Misses and burns cannot force a second name into hand.
        if effect.distinct_card_names && self.public_tutors.len() > previous + 1 {
            let group = (0..=previous)
                .find(|&g| {
                    !self.public_tutors[..previous].iter().any(|t| i64::from(t.owner) == dp && t.distinct_group == Some(g))
                })
                .unwrap();
            for t in &mut hist_mut(&mut self.public_tutors)[previous..] {
                t.distinct_group = Some(group);
            }
        }
        if let Some(tk) = &effect.target_key {
            let ids: Vec<i64> = snaps.iter().map(|s| s.entity_id).collect();
            self.bind_targets(fid, tk, &ids, effect, Some(snaps))?;
        }
        Ok(())
    }

    pub(in crate::engine) fn note_exhausted_search(&mut self, pi: i64, filter: &DeckFilter, mut except_names: Vec<i64>) {
        let p = self.p(pi);
        if p.deck.is_empty() {
            return;
        }
        except_names.sort_unstable();
        for change in p.deck_changes.iter().rev() {
            match change {
                DeckChange::Banish { filter: old, .. } if old == filter => return,
                DeckChange::Exhausted { filter: old, except_names: ids }
                    if old == filter && ids.iter().all(|id| except_names.contains(id)) =>
                {
                    return
                }
                DeckChange::Shown { .. }
                | DeckChange::Unique { .. }
                | DeckChange::Exhausted { .. }
                | DeckChange::Banish { .. } => {}
                _ => break,
            }
        }
        hist_mut(&mut self.pm(pi).deck_changes).push(DeckChange::Exhausted { filter: filter.clone(), except_names });
    }

    /// A visible payoff proves uniqueness at that instant. Don't record
    /// private condition checks during legality, targeting or a no-op.
    pub(super) fn note_unique_payoff(&mut self, controller: i64, effect: &OpRef) {
        if !effect.conditions.iter().any(|c| c.ctype == ConditionType::ControllerDeckHasNoDuplicates) {
            return;
        }
        let changes = &self.p(controller).deck_changes;
        for change in changes.iter().rev() {
            match change {
                DeckChange::Unique { .. } => return,
                // A later insertion, replacement or transformation can
                // introduce new pairs. Ordinary draws cannot.
                DeckChange::Insert { .. } | DeckChange::Replace(_) | DeckChange::Transform { .. } => break,
                _ => {}
            }
        }
        hist_mut(&mut self.pm(controller).deck_changes).push(DeckChange::Unique { removed: 0 });
    }

    pub(super) fn execute_redraw_hand(&mut self, fid: u64) -> RuleResult {
        let controller = self.fr(fid)?.controller;
        self.ensure_entity_ids()?;
        self.pm(controller).retire_hand_span();
        if self.p(controller).hand.is_empty() {
            return Ok(());
        }
        self.clear_tutor_evidence(controller);
        let p = self.pm(controller);
        let cards = std::mem::take(&mut p.hand);
        p.hand_links = Default::default();
        p.unplaced_copy_discounts = Default::default();
        for c in &cards {
            let n = self.p(controller).deck.len() as i64;
            if c.public_known || !self.p(controller).deck_changes.is_empty() {
                let candidates = if c.public_known { vec![c.card_id()] } else { vec![] };
                hist_mut(&mut self.pm(controller).deck_changes).push(DeckChange::Insert { before: n as usize, candidates });
            }
            let pos = self.rng.randint(0, n) as usize;
            self.pm(controller).deck.insert(pos, DeckEntry::from_hand_card(c));
            let mut ev = GameEvent::new(EventType::CardReturnedToDeck, controller);
            ev.source_id = Some(c.entity_id);
            ev.metadata = dict! {
                "source" => Val::Hand(Box::new(c.clone())),
                "definition" => Val::Card(c.definition),
                "card_id" => c.card_id(),
                "from_zone" => "hand",
            };
            self.emit(ev);
        }
        for _ in 0..cards.len() {
            self.draw(controller)?;
            if self.terminated() {
                break;
            }
        }
        Ok(())
    }
}
