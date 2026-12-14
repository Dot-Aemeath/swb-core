//! Compatibility view of the old replay fingerprint. No control flow
//! consumes this dictionary. The engine stores owned, typed cursors.
use super::ending::Record;
use super::opening::Capture;
use super::*;
use std::collections::VecDeque;

impl Frozen {
    fn snapshot(&self) -> Val {
        Val::Dict(dict! {
            "definition"=>Val::Card(self.card),"entity_id"=>self.entity,
            "owner"=>self.owner,"operations"=>Val::Ops(self.ops.clone()),
            "source_snapshot"=>Val::Source(Box::new(self.source.clone())),
        })
    }
}

fn batch(records: &VecDeque<Frozen>) -> Val {
    Val::List(records.iter().map(Frozen::snapshot).collect())
}

fn add_capture(d: &mut Dict, c: &Capture, amulets: Option<&VecDeque<i64>>) {
    d.set("board_records", batch(&c.board));
    d.set("remaining_card_ids", Val::ints(&c.eligible));
    let expired = c
        .emblem_words
        .iter()
        .map(|w| Val::List(vec![Val::Card(w.card), Val::Int(w.entity), Val::Ops(w.operations.clone())]))
        .collect();
    d.set("emblem_words", Val::List(expired));
    d.set("invocation_checks", Val::ints(&c.invocation_checks));
    d.set("invocation_deck_size", c.deck_size as i64);
    d.set("invocation_deck_step", c.deck_step as i64);
    d.set("remaining_amulets", Val::List(amulets.into_iter().flatten().copied().map(Val::Int).collect()));
}

impl Turn {
    pub(in crate::engine) fn label(&self) -> &'static str {
        match &self.window {
            Window::End(stage) => match stage {
                End::Begin => "begin",
                End::Refund => "refund",
                End::Freeze => "freeze",
                End::Records(..) => "records",
                End::LastWords(_) => "last_words",
                End::Invoke(_) => "invoke",
                End::TurnEnded(_) => "transition",
                End::Expire => "post_turn_ended",
                End::Switch => "post_expiry",
            },
            Window::Start(stage) => match stage {
                Start::Begin => "begin",
                Start::Refresh => "refresh",
                Start::Countdowns(_) => "start_countdowns",
                Start::Tick { .. } => "tick_countdowns",
                Start::EmblemWords(_) => "emblem_words",
                Start::Prepare(_) => "prepare_invocations",
                Start::Scan { .. } => "invocation_scan",
                Start::LastWords { .. } => "deferred_last_words",
                Start::Board { .. } => "board",
                Start::Invoked(_) => "invoked_effects",
                Start::Draw => "draw",
            },
        }
    }

    pub(in crate::engine) fn snapshot(&self) -> Dict {
        let mut d = dict! {"player_index"=>self.owner,"phase"=>self.label()};
        match &self.window {
            Window::End(End::Records(rs, hand)) => {
                d.set("end_health", hand.health);
                d.set("end_next_entity", hand.next_entity);
                let values = rs
                    .iter()
                    .map(|r| match r {
                        Record::Listener(listener) => Val::Dict(listener.snapshot()),
                        Record::Effect(source) => source.snapshot(),
                    })
                    .collect();
                d.set("remaining_records", Val::List(values));
            }
            Window::End(End::LastWords(hand) | End::Invoke(hand) | End::TurnEnded(hand)) => {
                d.set("end_health", hand.health);
                d.set("end_next_entity", hand.next_entity);
            }
            Window::End(_) => {}
            Window::Start(stage) => match stage {
                Start::Countdowns(c) | Start::EmblemWords(c) | Start::Prepare(c) => add_capture(&mut d, c, None),
                Start::Tick { captured, amulets } => add_capture(&mut d, captured, Some(amulets)),
                Start::Scan { remaining, board, invoked } => {
                    d.set("board_records", batch(board));
                    d.set("remaining_card_ids", Val::ints(remaining));
                    d.set("invoked_records", batch(invoked));
                }
                Start::LastWords { board, invoked } | Start::Board { remaining: board, invoked } => {
                    d.set("board_records", batch(board));
                    d.set("invoked_records", batch(invoked));
                }
                Start::Invoked(rs) => d.set("invoked_records", batch(rs)),
                Start::Begin | Start::Refresh | Start::Draw => {}
            },
        }
        d
    }
}
