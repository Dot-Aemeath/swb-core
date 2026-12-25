//! Suspended trigger batches. The id names the batch across nested choices,
//! while a typed FIFO owns precisely the reactions still to run. Dictionary
//! conversion is strictly for diagnostic compatibility.
use super::*;
use crate::{dict, val::Val};
use std::collections::VecDeque;

#[derive(Clone)]
pub struct Batches<T> {
    items: Vec<(i64, T)>,
    next: i64,
}

impl<T> Default for Batches<T> {
    fn default() -> Self {
        Self { items: vec![], next: 1 }
    }
}

impl<T> Batches<T> {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn next_id(&self) -> i64 {
        self.next
    }

    pub(super) fn insert(&mut self, batch: T) -> i64 {
        let id = self.next;
        self.next += 1;
        self.items.push((id, batch));
        id
    }

    pub(super) fn get(&self, id: i64) -> Option<&T> {
        self.items.iter().rev().find(|(k, _)| *k == id).map(|(_, b)| b)
    }

    pub(super) fn get_mut(&mut self, id: i64) -> Option<&mut T> {
        self.items.iter_mut().rev().find(|(k, _)| *k == id).map(|(_, b)| b)
    }

    #[cfg(feature = "search")]
    pub(super) fn for_each(&mut self, f: impl FnMut(&mut T)) {
        self.items.iter_mut().map(|(_, b)| b).for_each(f);
    }

    pub(super) fn remove(&mut self, id: i64) {
        if let Some(i) = self.items.iter().rposition(|(k, _)| *k == id) {
            self.items.remove(i);
        }
    }
}

pub trait DiagnosticBatch {
    fn snapshot(&self) -> Dict;
}

impl<T: DiagnosticBatch> Batches<T> {
    pub(crate) fn snapshots(&self) -> Vec<(i64, Dict)> {
        self.items.iter().map(|(id, b)| (*id, b.snapshot())).collect()
    }
}

#[derive(Clone)]
pub(super) struct Declared {
    pub source: Box<SourceStateSnapshot>,
    pub activation: i64,
}

#[derive(Clone)]
pub(super) struct Listener {
    pub source: ListenerSource,
    pub index: usize,
    pub order: [i64; 5],
    pub declared: Option<Declared>,
}

impl Listener {
    pub(super) fn snapshot(&self) -> Dict {
        let mut record = dict! {
            "owner"=>self.source.owner,
            "zone"=>self.source.zone.as_str(),
            "source_entity_id"=>self.source.entity,
            "source_card_id"=>self.source.card.card_id,
            "source_oid"=>self.source.oid as i64,
            "definition_index"=>self.index as i64,
            "order"=>Val::ints(&self.order),
        };
        if let Some(d) = &self.declared {
            record.set("source_snapshot", Val::Source(d.source.clone()));
            record.set("activation_count", d.activation);
        }
        record
    }
}

#[derive(Clone)]
pub struct ListenerBatch {
    pub(super) records: VecDeque<Listener>,
    pub(super) event: EventType,
    pub(super) player: i64,
    pub(super) source: Option<i64>,
    pub(super) target: Option<i64>,
    pub(super) amount: i64,
    pub(super) metadata: Dict,
}

impl ListenerBatch {
    pub(super) fn new(ev: &GameEvent, records: Vec<Listener>) -> Self {
        Self {
            records: records.into(),
            event: ev.etype,
            player: ev.player_index,
            source: ev.source_id,
            target: ev.target_id,
            amount: ev.amount,
            metadata: ev.metadata.clone(),
        }
    }
}

impl Batches<ListenerBatch> {
    pub(super) fn visit_refs(&self, mut f: impl FnMut(&Val)) {
        for (_, b) in &self.items {
            for (_, v) in &b.metadata.0 {
                f(v);
            }
        }
    }
}

impl DiagnosticBatch for ListenerBatch {
    fn snapshot(&self) -> Dict {
        dict! {
            "records"=>Val::List(self.records.iter().map(|r|Val::Dict(r.snapshot())).collect()),
            "event_type"=>self.event.as_str(),
            "event_player"=>self.player,
            "event_source_id"=>self.source,
            "event_target_id"=>self.target,
            "event_amount"=>self.amount,
            "event_metadata"=>Val::Dict(self.metadata.clone()),
        }
    }
}

#[derive(Clone)]
pub(super) struct EmblemReaction {
    pub owner: i64,
    pub entity: i64,
    pub trigger: usize,
    pub order: (bool, i64, usize),
}

#[derive(Clone)]
pub struct EmblemBatch {
    pub(super) records: VecDeque<EmblemReaction>,
    pub(super) event: &'static str,
    pub(super) frozen: bool,
    pub(super) source: Option<i64>,
    pub(super) target: Option<i64>,
    pub(super) player: Option<i64>,
    pub(super) batch_id: Option<i64>,
    pub(super) order_index: Option<i64>,
    pub(super) record_count: Option<i64>,
}

impl DiagnosticBatch for EmblemBatch {
    fn snapshot(&self) -> Dict {
        dict! {
            "records"=>Val::List(self.records.iter().map(|r|
                Val::List(vec![r.owner.into(),r.entity.into(),(r.trigger as i64).into(),self.event.into(),self.frozen.into()])
            ).collect()),
            "source_id"=>self.source,
            "attack_target_entity_id"=>self.target,
            "event_player"=>self.player,
            "trigger_batch_id"=>self.batch_id,
            "trigger_batch_order_index"=>self.order_index,
            "trigger_batch_record_count"=>self.record_count,
        }
    }
}

/// A removed emblem can still have effects in the opening window.
/// There is no live board object to retain after removal.
#[derive(Clone)]
pub(super) struct EmblemWords {
    pub card: Card,
    pub entity: i64,
    pub operations: Ops,
}

#[derive(Clone)]
pub struct Expiration {
    pub(super) remaining: Option<(i64, i64)>,
}

impl DiagnosticBatch for Expiration {
    fn snapshot(&self) -> Dict {
        let records = self.remaining.into_iter().map(|(p, id)| Val::ints(&[p, id])).collect();
        dict! {"records"=>Val::List(records)}
    }
}
