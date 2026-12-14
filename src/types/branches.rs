//! Every nested operation list occurs here once. Both rule inspection
//! and immutable installation walk the same tree, including random picks.
use super::{Op, Ops};

macro_rules! operation_lists {
    (now: [$($field:ident),+ $(,)?], deferred: [$($deferred:ident),+ $(,)?]) => {
        impl Op {
            /// All direct child programs, including grants that run later.
            pub fn branches(&self) -> impl Iterator<Item = &Ops> {
                self.immediate_branches().chain([$(&self.$deferred),*].into_iter().filter(|ops| !ops.is_empty()))
            }

            /// Branches this operation may execute during the same play.
            pub fn immediate_branches(&self) -> impl Iterator<Item = &Ops> {
                [$(&self.$field),*].into_iter()
                    .chain(self.choose_one_options.iter().chain(&self.random_choice_options).map(|o| &o.operations))
                    .chain(&self.random_distribution_operations)
                    .filter(|ops| !ops.is_empty())
            }

            pub(crate) fn branches_mut(&mut self) -> impl Iterator<Item = &mut Ops> {
                [$(&mut self.$field),*, $(&mut self.$deferred),*].into_iter()
                    .chain(self.choose_one_options.iter_mut().chain(&mut self.random_choice_options).map(|o| &mut o.operations))
                    .chain(&mut self.random_distribution_operations)
                    .filter(|ops| !ops.is_empty())
            }
        }
    }
}

operation_lists!(
    now: [
        then_operations, else_operations, optional_operations, repeat_operations,
        earth_rite_operations, necromancy_operations,
    ],
    deferred: [faith_operations, granted_operations]
);
