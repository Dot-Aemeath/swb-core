//! A death window owns its active seat, batch facts and one cursor.
//! The history and the window share immutable records. Last Words can
//! pause both inside a record and while dispatching departure reactions.
use super::*;

#[derive(Clone, Copy, Debug)]
enum Cursor {
    Next(usize),
    Completing(usize),
}

#[derive(Clone)]
pub struct DeathWindow {
    pub(crate) batch: DeathBatch,
    active: i64,
    first: usize,
    counts: [[i64; 2]; 2],
    cursor: Cursor,
}

impl DeathWindow {
    pub(super) fn new(batch: DeathBatch, active: i64) -> Self {
        // Removal already visits each seat in board order, starting at
        // seat zero. Rotate those two runs to start with the active seat.
        debug_assert!(batch
            .records
            .windows(2)
            .all(|pair| (pair[0].owner, pair[0].board_position) < (pair[1].owner, pair[1].board_position)));
        let mut counts = [[0; 2]; 2];
        for r in batch.records.iter() {
            counts[r.owner as usize][usize::from(r.card_type.as_str() == "护符")] += 1;
        }
        let first = if active == 1 { (counts[0][0] + counts[0][1]) as usize } else { 0 };
        Self { batch, active, first, counts, cursor: Cursor::Next(0) }
    }

    fn physical(&self, order: usize) -> usize {
        let i = self.first + order;
        if i >= self.batch.records.len() {
            i - self.batch.records.len()
        } else {
            i
        }
    }

    fn record(&self, i: usize) -> &DeathRecord {
        &self.batch.records[self.physical(i)]
    }

    pub(super) fn ordered(&self) -> impl Iterator<Item = &DeathRecord> {
        let (early, late) = self.batch.records.split_at(self.first);
        late.iter().chain(early)
    }

    pub(crate) fn current(&self) -> Option<&DeathRecord> {
        match self.cursor {
            Cursor::Next(_) => None,
            Cursor::Completing(i) => Some(self.record(i)),
        }
    }

    fn next_index(&self) -> usize {
        match self.cursor {
            Cursor::Next(i) => i,
            Cursor::Completing(i) => i + 1,
        }
    }

    pub fn remaining(&self) -> impl DoubleEndedIterator<Item = &DeathRecord> {
        (self.next_index()..self.batch.records.len()).map(|i| self.record(i)).filter(|r| r.allows_last_words)
    }

    /// Scenario editors can insert a granted operation into a pending
    /// record. The immutable death history keeps the original snapshot.
    pub fn grant_next(&mut self, ops: Ops) -> bool {
        let Some(i) = (self.next_index()..self.batch.records.len()).find(|&i| self.record(i).allows_last_words) else {
            return false;
        };
        let index = self.physical(i);
        hist_mut(&mut self.batch.records)[index].granted_last_words.push(ops);
        true
    }

    fn counts(&self) -> (i64, i64, Val) {
        let mut owners = Vec::with_capacity(2);
        for (owner, [fc, ac]) in self.counts.into_iter().enumerate() {
            owners.push(Val::Dict(dict! {
                "owner"=>owner as i64,
                "record_count"=>fc+ac,
                "follower_count"=>fc,
                "amulet_count"=>ac,
            }));
        }
        (self.counts[0][0] + self.counts[1][0], self.counts[0][1] + self.counts[1][1], Val::List(owners))
    }

    pub(super) fn summary(&self) -> Dict {
        let b = &self.batch;
        let (tf, ta, oc) = self.counts();
        let summaries: Vec<Val> = self
            .ordered()
            .enumerate()
            .map(|(index, r)| {
                Val::Dict(dict! {
                    "batch_order_index" => index as i64,
                    "owner" => r.owner,
                    "entity_id" => r.entity_id,
                    "card_id" => r.card_id,
                    "card_type" => Val::Str(r.card_type.clone()),
                    "board_position" => r.board_position,
                    "cause" => r.cause.as_str(),
                    "allows_last_words" => r.allows_last_words,
                    "keywords" => Val::List(r.effective_keywords.iter().map(|k| Val::Str(k.clone())).collect()),
                })
            })
            .collect();
        dict! {
            "batch_id" => b.batch_id,
            "count" => b.records.len() as i64,
            "batch_record_count" => b.records.len() as i64,
            "active_player" => self.active,
            "follower_count" => tf,
            "amulet_count" => ta,
            "owner_counts" => oc,
            "ordered_records" => Val::List(summaries),
        }
    }

    pub(super) fn metadata(&self, index: usize) -> Dict {
        let b = &self.batch;
        let r = self.record(index);
        let (tf, ta, oc) = self.counts();
        dict! {
            "card_id" => r.card_id,
            "cause" => r.cause.as_str(),
            "batch_id" => b.batch_id,
            "batch_order_index" => index as i64,
            "batch_record_count" => b.records.len() as i64,
            "batch_follower_count" => tf,
            "batch_amulet_count" => ta,
            "batch_owner_counts" => oc,
            "active_player" => self.active,
            "owner" => r.owner,
            "card_type" => Val::Str(r.card_type.clone()),
            "board_position" => r.board_position,
            "keywords" => Val::List(r.effective_keywords.iter().map(|k| Val::Str(k.clone())).collect()),
            "attack" => r.attack,
            "health" => r.health,
            "evolved" => r.evolved,
            "super_evolved" => r.super_evolved,
        }
    }
}

impl Engine {
    pub fn suspended_record(&self) -> Option<&DeathRecord> {
        self.resolution.suspended_batch.as_ref().and_then(DeathWindow::current)
    }

    pub fn remaining_last_words(&self) -> impl Iterator<Item = &DeathRecord> {
        self.resolution.suspended_batch.iter().flat_map(DeathWindow::remaining)
    }

    pub(super) fn run_last_words(&mut self, mut window: DeathWindow) -> RuleResult {
        loop {
            match window.cursor {
                Cursor::Next(i) if i == window.batch.records.len() => {
                    let mut ev = GameEvent::new(EventType::DeathBatchEnd, window.active);
                    ev.metadata = window.summary();
                    self.emit(ev);
                    self.resolve_event_queue()?;
                    return Ok(());
                }
                Cursor::Next(i) => {
                    if !window.record(i).allows_last_words {
                        window.cursor = Cursor::Next(i + 1);
                        continue;
                    }
                    window.cursor = Cursor::Completing(i);
                    let depth = self.state.effect_stack.len();
                    self.execute_last_words(window.record(i), window.metadata(i))?;
                    self.continue_effects_depth(Some(depth))?;
                }
                Cursor::Completing(i) => {
                    window.cursor = Cursor::Next(i + 1);
                    let record = window.record(i);
                    let mut ev = GameEvent::new(EventType::LastWordsComplete, record.owner);
                    ev.source_id = Some(record.entity_id);
                    ev.metadata = window.metadata(i);
                    self.emit(ev);
                    self.resolve_departure_reactions(record.entity_id)?;
                }
            }
            if self.state.pending_choice().is_some() {
                self.resolution.suspended_batch = Some(window);
                return Ok(());
            }
        }
    }

    fn resolve_departure_reactions(&mut self, entity_id: i64) -> RuleResult {
        // A later departure in the same timing window can share this boundary.
        // Remove before dispatch: a choice resumes the event, never this transfer.
        let mut transferred = false;
        while let Some(i) = self.resolution.deferred_departures.iter().position(|(id, _)| *id == entity_id) {
            let (_, ev) = self.resolution.deferred_departures.remove(i);
            self.state.event_queue.push_back(ev);
            transferred = true;
        }
        if transferred {
            self.resolve_event_queue()?;
        }
        Ok(())
    }

    pub(in crate::engine) fn source_snapshot_from_death_record(r: &DeathRecord) -> SourceStateSnapshot {
        SourceStateSnapshot {
            entity_id: r.entity_id,
            controller: r.owner,
            card_id: r.card_id,
            card_type: r.card_type.clone(),
            attack: r.attack,
            health: r.health,
            evolved: r.evolved,
            super_evolved: r.super_evolved,
            effective_keywords: r.effective_keywords.clone(),
        }
    }

    fn execute_last_words(&mut self, r: &DeathRecord, metadata: Dict) -> RuleResult {
        self.step()?;
        let mut ev = GameEvent::new(EventType::LastWordsStart, r.owner);
        ev.source_id = Some(r.entity_id);
        ev.metadata = metadata;
        self.emit(ev);
        let mut ops =
            if r.allows_printed_last_words { r.definition.operations(Trigger::LastWords).clone() } else { empty_ops() };
        if !r.granted_last_words.is_empty() {
            let mut merged = ops.to_vec();
            for grant in &r.granted_last_words {
                merged.extend(grant.iter().cloned());
            }
            ops = Ops::from(merged);
        }
        if ops.is_empty() && r.allows_printed_last_words && &*r.card_type == "护符" {
            ops = r.definition.operations(Trigger::CountdownExpired).clone();
        }
        if !ops.is_empty() {
            self.queue_effects(
                r.definition,
                Some(r.entity_id),
                ops,
                r.owner,
                "谢幕曲",
                StartOpts { source_snapshot: Some(Self::source_snapshot_from_death_record(r)), ..Default::default() },
            )?;
        }
        Ok(())
    }
}
