//! Read-only compatibility for the identical workload linked against
//! either the frozen reference crate or V2.
use swb_core::state::GameState;

#[cfg(feature = "environment")]
pub fn waiting(st: &GameState) -> bool {
    st.pending_choice().is_some()
}
#[cfg(not(feature = "environment"))]
pub fn waiting(st: &GameState) -> bool {
    st.pending_choice.is_some()
}
#[cfg(feature = "environment")]
pub fn winner(st: &GameState) -> Option<i64> {
    st.winner()
}
#[cfg(not(feature = "environment"))]
pub fn winner(st: &GameState) -> Option<i64> {
    st.winner
}
