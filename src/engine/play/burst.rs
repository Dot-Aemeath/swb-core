//! Freeze Union Burst thresholds before the card leaves the hand.
use super::*;

#[derive(Default)]
pub(super) struct Burst {
    pub(super) operations: Ops,
    pub(super) metadata: Vec<(&'static str, i64)>,
    gauge: i64,
    pub(super) replaces_base: bool,
}

impl Burst {
    pub(super) fn active(card: Card, gauge: i64) -> Self {
        let all = rb().union_bursts_for(card.card_id);
        let min = all
            .iter()
            .filter(|d| d.replace_lower_bursts && gauge >= d.threshold())
            .map(|d| d.threshold())
            .max()
            .unwrap_or(i64::MIN);
        let active = all.iter().filter(|d| (min..=gauge).contains(&d.threshold()));
        Self {
            operations: Ops::from(active.clone().flat_map(|d| d.operations.iter().cloned()).collect::<Vec<_>>()),
            metadata: active.clone().map(|d| (d.kind.as_str(), d.threshold())).collect(),
            gauge,
            replaces_base: active.clone().any(|d| d.replace_base_operations),
        }
    }

    pub(super) fn emit(&self, e: &mut Engine, card: Card, eid: i64, source: Val) {
        for &(kind, threshold) in &self.metadata {
            let mut ev = GameEvent::new(EventType::UnionBurstActivated, e.current_player());
            ev.source_id = Some(eid);
            ev.amount = self.gauge;
            ev.metadata = dict! {
                "source"=>source.clone(),
                "card_id"=>card.card_id,
                "kind"=>kind,
                "threshold"=>threshold,
                "gauge"=>self.gauge,
            };
            e.emit(ev);
        }
    }
}
