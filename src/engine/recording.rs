//! Opt-in event stream. Replay formatting has no effect on rule resolution.
use super::*;
use crate::val::Val;

impl Engine {
    fn event_card_id(ev: &GameEvent) -> Option<i64> {
        let md = &ev.metadata;
        if let Some(cid) = md.get("card_id").and_then(|v| v.as_int()) {
            return Some(cid);
        }
        if let Some(Val::Card(c)) = md.get("card") {
            return Some(c.card_id);
        }
        if let Some(Val::Card(c)) = md.get("definition") {
            return Some(c.card_id);
        }
        match md.get("source") {
            Some(Val::Board(b)) => Some(b.card.card_id),
            Some(Val::Hand(h)) => Some(h.definition.card_id),
            Some(Val::Card(c)) => Some(c.card_id),
            _ => None,
        }
    }

    fn new_record(&mut self, seat: i64, kind: &'static str) -> RecordedEvent {
        self.next_event_seq += 1;
        RecordedEvent {
            seq: self.next_event_seq,
            turn: self.state.turn(),
            kind,
            seat,
            card_id: None,
            card_public: true,
            result_card_id: None,
            target_seat: None,
            target_zone: None,
            target_card_id: None,
            amount: None,
            requested_amount: None,
            mode: None,
            cause: None,
        }
    }

    // PP restored or spent by an effect has no trigger. Keep it out of the
    // event queue while preserving its position in an opt-in replay.
    pub(super) fn record_mana_effect(&mut self, seat: i64, kind: &'static str, amount: i64, requested: i64) {
        if self.record_events {
            let mut r = self.new_record(seat, kind);
            r.amount = Some(amount);
            r.requested_amount = Some(requested);
            self.recorded_events.push(r);
        }
    }

    pub(super) fn record_event(&mut self, ev: &GameEvent) {
        let md = &ev.metadata;
        let seat = ev.player_index;
        if ev.etype == EventType::GameEnded && self.recorded_events.iter().any(|r| r.kind == "game_ended") {
            return;
        }
        let mut rec = |kind| self.new_record(seat, kind);
        let out = match ev.etype {
            EventType::TurnStarted => rec("turn_started"),
            EventType::TurnEnded => rec("turn_ended"),
            EventType::CardDrawn => {
                let mut r = rec("card_drawn");
                r.card_id = Self::event_card_id(ev);
                r.card_public = false;
                r
            }
            EventType::CardPlayed => {
                let mut r = rec("card_played");
                r.card_id = Self::event_card_id(ev);
                r.mode = md.get("mode_id").and_then(|v| v.as_str()).map(str::to_string);
                r
            }
            EventType::FollowerSummoned => {
                let mut r = rec("follower_summoned");
                r.card_id = Self::event_card_id(ev);
                r.cause = md.get("via").and_then(|v| v.as_str()).map(str::to_string);
                r
            }
            EventType::AmuletEntered => {
                let mut r = rec("amulet_entered");
                r.card_id = Self::event_card_id(ev);
                r.cause = md.get("via").and_then(|v| v.as_str()).map(str::to_string);
                r
            }
            EventType::SpellResolved => {
                let mut r = rec("spell_resolved");
                r.card_id = Self::event_card_id(ev);
                r
            }
            EventType::FollowerEvolved => {
                let mut r = rec("follower_evolved");
                r.card_id = Self::event_card_id(ev);
                r.cause = md.get("cause").and_then(|v| v.as_str()).map(str::to_string);
                r
            }
            EventType::FollowerSuperEvolved => {
                let mut r = rec("follower_super_evolved");
                r.card_id = Self::event_card_id(ev);
                r.cause = md.get("cause").and_then(|v| v.as_str()).map(str::to_string);
                r
            }
            EventType::AttackDeclared => {
                let mut r = rec("attack_declared");
                r.card_id = Self::event_card_id(ev);
                r.target_seat = Some(1 - seat);
                match md.get("target") {
                    Some(Val::Board(b)) => {
                        r.target_zone = Some("board");
                        r.target_card_id = Some(b.card.card_id);
                    }
                    _ => {
                        r.target_zone = Some("leader");
                    }
                }
                r
            }
            EventType::DamageApplied => {
                let mut r = rec("damage_applied");
                r.amount = Some(ev.amount);
                r.cause = md.get("damage_type").and_then(|v| v.as_str()).map(str::to_string);
                if let Some(tp) = md.get("target_player").and_then(|v| v.as_int()) {
                    r.target_seat = Some(tp);
                    r.target_zone = Some("leader");
                } else if let Some(tid) = ev.target_id {
                    r.target_zone = Some("board");
                    r.target_seat = self.try_entity_owner(tid);
                    r.target_card_id = self.try_find_board_entity(tid).map(|b| b.definition().card_id).or_else(|| {
                        self.departed.iter().rev().find(|b| b.entity_id() == tid).map(|b| b.definition().card_id)
                    });
                }
                r
            }
            EventType::LeaderMaxHealthChanged => {
                // Changes to maximum health clamp current HP without a hit.
                // The event seat is the affected player, as for healing.
                let mut r = rec("leader_max_health_changed");
                r.card_id = md.int("source_card_id");
                r.amount = Some(ev.amount);
                r
            }
            EventType::LeaderHealed => {
                let mut r = rec("leader_healed");
                r.amount = Some(ev.amount);
                r.requested_amount = md.int("requested_amount");
                r
            }
            EventType::DrainHealed => {
                let mut r = rec("drain_healed");
                r.card_id = Self::event_card_id(ev);
                r.amount = Some(ev.amount);
                r.requested_amount = md.int("requested_amount");
                r
            }
            EventType::BarrierConsumed => {
                let mut r = rec("barrier_consumed");
                if let Some(tp) = md.get("target_player").and_then(|v| v.as_int()) {
                    r.target_seat = Some(tp);
                    r.target_zone = Some("leader");
                } else if let Some(tid) = ev.target_id {
                    r.target_seat = self.try_entity_owner(tid);
                    r.target_zone = Some("board");
                    r.target_card_id = md.get("card_id").and_then(|v| v.as_int());
                }
                r
            }
            EventType::FollowerDestroyed => {
                let mut r = rec("follower_destroyed");
                r.card_id = Self::event_card_id(ev);
                r.cause = md.get("cause").and_then(|v| v.as_str()).map(str::to_string);
                r
            }
            EventType::AmuletDestroyed => {
                let mut r = rec("amulet_destroyed");
                r.card_id = Self::event_card_id(ev);
                r.cause = md.get("cause").and_then(|v| v.as_str()).map(str::to_string);
                r
            }
            EventType::CardBanished | EventType::GraveyardCardBanished => {
                let mut r = rec("card_banished");
                r.card_id = Self::event_card_id(ev);
                let from_zone = md.get("from_zone").and_then(|v| v.as_str());
                // Only cards banished from the face-up board are publicly identified;
                // deck/hand/graveyard banishes keep card_id private to the owner.
                r.card_public =
                    matches!(from_zone, None | Some("board")) && matches!(md.get("source"), Some(Val::Board(_)));
                r.cause = md
                    .get("replaced_leave_cause")
                    .or_else(|| md.get("cause"))
                    .or_else(|| md.get("from_zone"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                r
            }
            EventType::CardDiscarded => {
                let mut r = rec("card_discarded");
                r.card_id = Self::event_card_id(ev);
                r
            }
            EventType::CardReturnedToDeck => {
                let mut r = rec("card_returned_to_deck");
                r.card_id = Self::event_card_id(ev);
                // Redraw and single-card returns carry different source
                // snapshots. Only a card leaving the board is face-up.
                r.card_public = matches!(md.get("source"), Some(Val::Board(_)));
                r.cause = Some(if r.card_public { "board" } else { "hand" }.into());
                r
            }
            EventType::CardAddedToDeck => {
                let mut r = rec("card_added_to_deck");
                r.card_id = Self::event_card_id(ev);
                // Reveal fixed inserts announced by the rule, never the
                // result of a face-down pick or its insertion index.
                r.card_public = md.get("revealed").and_then(|v| v.as_bool()) == Some(true);
                r
            }
            EventType::DeckReplaced => {
                let mut r = rec("deck_replaced");
                r.amount = Some(ev.amount);
                r
            }
            EventType::CardReturnedToHand => {
                let mut r = rec("card_returned_to_hand");
                r.card_id = Self::event_card_id(ev);
                r
            }
            EventType::CardAddedToHand => {
                let mut r = rec("card_added_to_hand");
                r.card_id = Self::event_card_id(ev);
                r.card_public = md.get("revealed").and_then(|v| v.as_bool()) != Some(false);
                r
            }
            EventType::CardFused => {
                let mut r = rec("card_fused");
                let fusion_id = md.get("fusion_card_id").and_then(|v| v.as_int());
                let result_id = md.get("result_card_id").and_then(|v| v.as_int());
                r.card_id = fusion_id;
                r.card_public = true;
                if result_id.is_some() && result_id != fusion_id {
                    r.result_card_id = result_id;
                }
                r.amount = Some(ev.amount);
                r
            }
            EventType::GraveyardEntered => {
                let cause = md.get("cause").and_then(|v| v.as_str());
                if !matches!(cause, Some("overdraw" | "hand_full")) {
                    return;
                }
                let mut r = rec("card_burned");
                r.card_id = Self::event_card_id(ev);
                r.card_public = false;
                r.cause = cause.map(str::to_string);
                r
            }
            EventType::AmuletActivated => {
                let mut r = rec("amulet_activated");
                r.card_id = Self::event_card_id(ev);
                r
            }
            EventType::MaxManaChanged | EventType::EvolutionPointsRestored | EventType::SuperEvolutionPointsRestored => {
                let mut r = rec(match ev.etype {
                    EventType::MaxManaChanged => "max_mana_changed",
                    EventType::EvolutionPointsRestored => "evolution_points_restored",
                    _ => "super_evolution_points_restored",
                });
                r.amount = Some(md.int("applied_amount").unwrap_or(ev.amount));
                r.requested_amount = md.int("requested_amount");
                r
            }
            // Ordinary +1 entries already have a death, burn, discard, or spell record.
            // A successful spend also emits ShadowsChanged. Count it only once.
            EventType::ShadowsChanged
                if md.int("source_card_id").is_some() && md.getv("change").as_str() == Some("gain") =>
            {
                let mut r = rec("shadows_gained");
                r.amount = Some(ev.amount);
                r
            }
            EventType::NecromancyActivated => {
                let mut r = rec("necromancy_activated");
                r.amount = Some(ev.amount);
                r
            }
            EventType::ExtraPpActivated => rec("extra_pp_activated"),
            EventType::ExtraPpUsed => rec("extra_pp_used"),
            EventType::ExtraPpRefunded => rec("extra_pp_refunded"),
            EventType::ExtraPpRefreshed => rec("extra_pp_refreshed"),
            EventType::GameEnded => {
                let mut r = rec("game_ended");
                r.target_seat = md.get("winner").and_then(|v| v.as_int());
                r
            }
            _ => return,
        };
        self.recorded_events.push(out);
    }
}
