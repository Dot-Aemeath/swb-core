//! The expiration boundary travels with the modifier across all zones.
//! Seat numbers are absolute in the engine and relative in player views.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "WireLifetime")]
pub struct ModifierLifetime {
    duration: ModifierDuration,
    expires_for_player: Option<u8>,
}

#[derive(Deserialize)]
struct WireLifetime {
    duration: ModifierDuration,
    expires_for_player: Option<i64>,
}

impl TryFrom<WireLifetime> for ModifierLifetime {
    type Error = &'static str;
    fn try_from(w: WireLifetime) -> Result<Self, Self::Error> {
        Self::new(w.duration, w.expires_for_player)
    }
}

impl ModifierLifetime {
    pub const PERMANENT: Self = Self { duration: ModifierDuration::Permanent, expires_for_player: None };

    /// Used by snapshots and fixtures. A source-bound aura ends on the
    /// source's departure and can be described without a turn owner.
    pub fn new(duration: ModifierDuration, player: Option<i64>) -> Result<Self, &'static str> {
        use ModifierDuration::*;
        match (duration, player) {
            (Permanent | WhileSourceInPlay, None) => {}
            (Permanent, Some(_)) => return Err("permanent modifier cannot expire on a player's turn"),
            (_, Some(0 | 1)) => {}
            (_, Some(_)) => return Err("modifier expiration player must be 0 or 1"),
            (_, None) => return Err("turn-limited modifier requires an expiration player"),
        }
        Ok(Self { duration, expires_for_player: player.map(|p| p as u8) })
    }

    /// Capture the controller and active seat once, at creation. A copy
    /// or a later change to the active player cannot retarget this clock.
    #[inline]
    pub fn for_effect(duration: ModifierDuration, controller: i64, active: i64) -> Self {
        use ModifierDuration::*;
        let player = match duration {
            Permanent => return Self::PERMANENT,
            UntilEndOfTurn => active,
            UntilEndOfOpponentTurn => 1 - controller,
            UntilEndOfControllerTurn | UntilStartOfNextTurn | UntilStartOfControllerNextTurn | WhileSourceInPlay => {
                controller
            }
        };
        Self::new(duration, Some(player)).expect("valid effect controller")
    }

    #[inline]
    pub fn duration(self) -> ModifierDuration {
        self.duration
    }

    #[inline]
    pub fn player(self) -> Option<i64> {
        self.expires_for_player.map(i64::from)
    }

    #[inline]
    pub fn relative_to(self, viewer: i64) -> Self {
        assert!(matches!(viewer, 0 | 1));
        Self { expires_for_player: self.expires_for_player.map(|p| p ^ viewer as u8), ..self }
    }

    #[inline]
    pub fn expires_at(self, duration: ModifierDuration, player: i64) -> bool {
        self.duration == duration && self.player() == Some(player)
    }

    #[inline]
    pub(crate) fn expires_in(self, durations: &[ModifierDuration], player: i64) -> bool {
        self.player() == Some(player) && durations.contains(&self.duration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_lifetime_rejects_impossible_seats_and_survives_both_perspectives() {
        use ModifierDuration::*;
        for &duration in ModifierDuration::ALL {
            for seat in [None, Some(-1), Some(0), Some(1), Some(2)] {
                let expected = match duration {
                    Permanent => seat.is_none(),
                    WhileSourceInPlay => matches!(seat, None | Some(0 | 1)),
                    _ => matches!(seat, Some(0 | 1)),
                };
                let value = serde_json::json!({ "duration": duration, "expires_for_player": seat });
                let decoded = serde_json::from_value::<ModifierLifetime>(value.clone());
                assert_eq!(decoded.is_ok(), expected, "{value}");
                if let Ok(lifetime) = decoded {
                    assert_eq!(lifetime.relative_to(0), lifetime);
                    assert_eq!(lifetime.relative_to(1).relative_to(1), lifetime);
                    assert_eq!(serde_json::to_value(lifetime).unwrap(), value);
                    assert_eq!(lifetime.player(), seat);
                }
            }
        }
    }
}
