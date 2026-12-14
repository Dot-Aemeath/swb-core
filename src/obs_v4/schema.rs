//! Machine-readable feature schema and prefix-compatible vocabulary.
use super::*;
/// Canonical field-level JSON schema describing the exact `obs_v4` (1792 B) and
/// `oracle_v4` (256 B) byte layouts, bit definitions, enums, action slot mapping,
/// and vocabulary warm-start contract.
pub fn obs_v4_schema_json() -> String {
    let f = |name: &str, offset: usize, width: usize, ty: &str| json!({"name": name, "offset": offset, "width": width, "type": ty});
    let hand_fields = json!([
        f("card_token", 0, 2, "u16_le"),
        f("cost", 2, 1, "u8"),
        f("attack", 3, 1, "u8"),
        f("life", 4, 1, "u8"),
        {"name": "flags", "offset": 5, "width": 1, "type": "bitfield", "bits": [
            {"name": "is_follower", "bit": 0, "width": 1},
            {"name": "is_spell", "bit": 1, "width": 1},
            {"name": "is_amulet", "bit": 2, "width": 1},
            {"name": "cannot_be_played", "bit": 3, "width": 1},
            {"name": "modified", "bit": 4, "width": 1},
            {"name": "fusion_used_this_turn", "bit": 5, "width": 1},
            {"name": "public_known", "bit": 6, "width": 1},
            {"name": "derived_or_token", "bit": 7, "width": 1}
        ]},
        f("spellboost_count", 6, 1, "u8"),
        f("union_burst_gauge", 7, 1, "u8"),
        {"name": "ext_flags", "offset": 8, "width": 1, "type": "bitfield", "bits": [
            {"name": "fused_material_count", "bit": 0, "width": 4},
            {"name": "enhance_active", "bit": 4, "width": 1},
            {"name": "effect_destroy_immunity", "bit": 5, "width": 1},
            {"name": "last_words_removed", "bit": 6, "width": 1},
            {"name": "selected_in_choice", "bit": 7, "width": 1}
        ]},
        {"name": "unknown_mask", "offset": 9, "width": 1, "type": "bitfield", "bits": [
            {"name": "cost_unknown", "bit": 0, "width": 1},
            {"name": "stats_unknown", "bit": 1, "width": 1},
            {"name": "spellboost_unknown", "bit": 2, "width": 1},
            {"name": "fusion_unknown", "bit": 3, "width": 1}
        ]}
    ]);

    let schema = json!({
        "format": "swb-core-obs-v4-schema/2",
        "version": OBS_V4_VERSION,
        "obs_size": OBS_V4_SIZE,
        "oracle_size": ORACLE_V4_SIZE,
        "action_size": ACTION_SIZE,
        "vocab": {
            "pad": V4_VOCAB_PAD,
            "unk": V4_VOCAB_UNK,
            "card_offset": V4_VOCAB_CARD_OFFSET,
            "max_rows": V4_VOCAB_MAX_ROWS,
            "max_token": V4_VOCAB_MAX_TOKEN,
            "append_only_prefix_compatible": true,
            "v3_to_v4_warm_start": {
                "pad_row": "v4[0] = v3[0]",
                "unk_row": "v4[1] = mean(v3[1..=N])",
                "card_rows": "v4[2..=N+1] = v3[1..=N] (shift +1)",
                "future_rows": "v4[N+2..4097] reserved append-only"
            }
        },
        "history_window": {
            "stored_per_side": V4_HISTORY_PER_SIDE,
            "actor_default_read_per_side": V4_HISTORY_ACTOR_DEFAULT_READ_PER_SIDE
        },
        "action_space": {
            "size": ACTION_SIZE,
            "end_turn": END_TURN,
            "play_range": [PLAY_OFFSET, ATTACK_OFFSET],
            "attack_range": [ATTACK_OFFSET, EVOLVE_OFFSET],
            "evolve_or_activate_range": [EVOLVE_OFFSET, CHOICE_OFFSET],
            "choice_range": [CHOICE_OFFSET, GRAVEYARD_CHOICE_OFFSET],
            "graveyard_prev_page": GRAVEYARD_PREV_PAGE,
            "graveyard_next_page": GRAVEYARD_NEXT_PAGE,
            "graveyard_slot_range": [GRAVEYARD_SLOT_OFFSET, MODE_PLAY_OFFSET],
            "special_mode_range": [MODE_PLAY_OFFSET, SUPER_EVOLVE_OFFSET],
            "super_evolve_range": [SUPER_EVOLVE_OFFSET, USE_EXTRA_PP],
            "use_extra_pp": USE_EXTRA_PP,
            "choice_phase_semantics": "During AwaitingChoice or non-decision perspective or truncated/finished states, main-phase action metadata stays zero; choice options are described in the choice block and choice action slots carry cost=0, flags=0 unless marked in action_unknown."
        },
        "obs_blocks": [
            {
                "name": "globals", "offset": V4_GLOBALS_OFF, "slots": 1, "stride": V4_GLOBALS_SIZE, "size": V4_GLOBALS_SIZE,
                "fields": [
                    f("version", 0, 1, "u8"), f("format_id", 1, 1, "enum_u8"), f("turn", 2, 1, "u8"), f("phase", 3, 1, "enum_u8"),
                    f("is_active_player", 4, 1, "bool_u8"), f("is_first_player", 5, 1, "bool_u8"),
                    f("own_class_id", 6, 1, "u8"), f("opp_class_id", 7, 1, "u8"),
                    f("own_health", 8, 1, "u8"), f("opp_health", 9, 1, "u8"),
                    f("own_max_health", 10, 1, "u8"), f("opp_max_health", 11, 1, "u8"),
                    f("own_mana", 12, 1, "u8"), f("own_max_mana", 13, 1, "u8"), f("opp_max_mana", 14, 1, "u8"),
                    f("own_ep", 15, 1, "u8"), f("own_sep", 16, 1, "u8"), f("opp_ep", 17, 1, "u8"), f("opp_sep", 18, 1, "u8"),
                    f("own_deck_count", 19, 1, "u8"), f("opp_deck_count", 20, 1, "u8"),
                    f("own_hand_count", 21, 1, "u8"), f("opp_hand_count", 22, 1, "u8"),
                    f("own_shadows", 23, 1, "u8"), f("opp_shadows", 24, 1, "u8"),
                    f("own_cooperation", 25, 1, "u8"), f("opp_cooperation", 26, 1, "u8"),
                    f("own_cards_played_this_turn", 27, 1, "u8"), f("own_turns_started", 28, 1, "u8"), f("opp_turns_started", 29, 1, "u8"),
                    {"name": "turn_and_pp_flags", "offset": 30, "width": 1, "type": "bitfield", "bits": [
                        {"name": "own_evolved_turn", "bit": 0, "width": 1}, {"name": "own_sevo_turn", "bit": 1, "width": 1},
                        {"name": "opp_evolved_turn", "bit": 2, "width": 1}, {"name": "opp_sevo_turn", "bit": 3, "width": 1},
                        {"name": "own_extra_pp_avail", "bit": 4, "width": 1}, {"name": "own_extra_pp_pending", "bit": 5, "width": 1},
                        {"name": "opp_extra_pp_avail", "bit": 6, "width": 1}, {"name": "own_extra_pp_refreshed", "bit": 7, "width": 1}
                    ]},
                    {"name": "global_ext_flags", "offset": 31, "width": 1, "type": "bitfield", "bits": [
                        {"name": "opp_extra_pp_refreshed", "bit": 0, "width": 1},
                        {"name": "own_empty_deck_victory", "bit": 1, "width": 1}, {"name": "opp_empty_deck_victory", "bit": 2, "width": 1},
                        {"name": "own_leader_dmg_mod", "bit": 3, "width": 1}, {"name": "opp_leader_dmg_mod", "bit": 4, "width": 1},
                        {"name": "own_follower_leader_atk_turn", "bit": 5, "width": 1}, {"name": "opp_follower_leader_atk_last_turn", "bit": 6, "width": 1},
                        {"name": "own_follower_leader_atk_last_turn", "bit": 7, "width": 1}
                    ]},
                    f("own_earth_sigils", 32, 1, "u8"), f("opp_earth_sigils", 33, 1, "u8"),
                    f("own_clues", 34, 1, "u8"), f("opp_clues", 35, 1, "u8"),
                    f("own_evolved_match", 36, 1, "u8"), f("opp_evolved_match", 37, 1, "u8"),
                    f("own_followers_destroyed_turn", 38, 1, "u8"), f("own_amulets_activated_turn", 39, 1, "u8"),
                    f("own_follower_attacks_turn", 40, 1, "u8"),
                    f("own_graveyard_count", 41, 1, "u8"), f("opp_graveyard_count", 42, 1, "u8"),
                    f("own_banished_count", 43, 1, "u8"), f("opp_banished_count", 44, 1, "u8"),
                    f("own_played_count", 45, 1, "u8"), f("opp_played_count", 46, 1, "u8"),
                    f("own_leader_barrier", 47, 1, "u8"), f("opp_leader_barrier", 48, 1, "u8"),
                    f("own_leader_dmg_reduction", 49, 1, "u8"), f("own_leader_dmg_cap", 50, 1, "u8"),
                    f("opp_leader_dmg_reduction", 51, 1, "u8"), f("opp_leader_dmg_cap", 52, 1, "u8"),
                    {"name": "evo_unlock_flags", "offset": 53, "width": 1, "type": "bitfield", "bits": [
                        {"name": "own_evo_unlocked", "bit": 0, "width": 1}, {"name": "own_sevo_unlocked", "bit": 1, "width": 1},
                        {"name": "opp_evo_unlocked", "bit": 2, "width": 1}, {"name": "opp_sevo_unlocked", "bit": 3, "width": 1}
                    ]},
                    f("own_evo_wait_turns", 54, 1, "u8"), f("own_sevo_wait_turns", 55, 1, "u8"),
                    f("opp_evo_wait_turns", 56, 1, "u8"), f("opp_sevo_wait_turns", 57, 1, "u8"),
                    f("own_emblem_count", 58, 1, "u8"), f("opp_emblem_count", 59, 1, "u8"),
                    f("own_faith_count", 60, 1, "u8"), f("opp_faith_count", 61, 1, "u8"),
                    f("own_faith_sum", 62, 1, "u8"), f("opp_faith_sum", 63, 1, "u8"),
                    f("choice_kind", 64, 1, "enum_u8"), f("choice_target_count", 65, 1, "u8"),
                    f("choice_selected_count", 66, 1, "u8"), f("choice_option_count", 67, 1, "u8"),
                    f("choice_source_card", 68, 2, "u16_le"), f("choice_flags", 70, 1, "bitfield"),
                    f("effect_stack_depth", 71, 1, "u8"), f("choice_confirm_slot", 72, 1, "u8"), f("choice_cancel_slot", 73, 1, "u8"),
                    f("global_unknown_mask", 74, 1, "bitfield"),
                    f("own_history_total", 75, 1, "u8"), f("opp_history_total", 76, 1, "u8"),
                    f("own_destroyed_followers_total", 77, 1, "u8"), f("opp_destroyed_followers_total", 78, 1, "u8"),
                    f("own_destroyed_amulets_total", 79, 1, "u8"), f("opp_destroyed_amulets_total", 80, 1, "u8"),
                    f("own_follower_entries_total", 81, 1, "u8"), f("opp_follower_entries_total", 82, 1, "u8"),
                    {"name": "own_hand_runtime", "offset": 83, "width": 9, "type": "bitfield_array",
                     "slots": 9, "stride": 1, "bits": [
                        {"name": "added_storm", "bit": 0, "width": 1},
                        {"name": "added_rush", "bit": 1, "width": 1},
                        {"name": "added_ward", "bit": 2, "width": 1},
                        {"name": "added_bane", "bit": 3, "width": 1},
                        {"name": "last_words_removed", "bit": 4, "width": 1},
                        {"name": "granted_last_words_count_capped_7", "bit": 5, "width": 3}
                    ]}
                ]
            },
            {
                "name": "hand", "offset": V4_HAND_OFF, "slots": V4_HAND_SLOTS, "stride": V4_HAND_STRIDE,
                "size": V4_HAND_SLOTS * V4_HAND_STRIDE, "fields": hand_fields
            },
            {
                "name": "opp_known_hand", "offset": V4_OPP_KNOWN_HAND_OFF, "slots": V4_OPP_KNOWN_HAND_SLOTS,
                "stride": V4_OPP_KNOWN_HAND_STRIDE, "size": V4_OPP_KNOWN_HAND_SLOTS * V4_OPP_KNOWN_HAND_STRIDE,
                "slot_independent_multiset": true, "fields": [f("card_token", 0, 2, "u16_le")]
            },
            {
                "name": "opp_tutor_constraints", "offset": V4_OPP_TUTOR_OFF, "slots": V4_OPP_TUTOR_SLOTS,
                "stride": V4_OPP_TUTOR_STRIDE, "size": V4_OPP_TUTOR_SLOTS * V4_OPP_TUTOR_STRIDE,
                "set_level_public_only": true,
                "fields": [
                    f("source_card", 0, 2, "u16_le"), f("exact_card", 2, 2, "u16_le"),
                    {"name": "card_type_mask", "offset": 4, "width": 1, "type": "bitfield", "bits": [
                        {"name": "follower", "bit": 0, "width": 1}, {"name": "spell", "bit": 1, "width": 1},
                        {"name": "amulet", "bit": 2, "width": 1}, {"name": "any", "bit": 3, "width": 1}
                    ]},
                    f("class_id", 5, 1, "u8_or_255"), f("cost_min", 6, 1, "u8_or_255"), f("cost_max", 7, 1, "u8_or_255"),
                    f("life_min", 8, 1, "u8_or_255"), f("life_max", 9, 1, "u8_or_255"), f("tribe_id", 10, 1, "u8_or_255"),
                    {"name": "flags", "offset": 11, "width": 1, "type": "bitfield", "bits": [
                        {"name": "active", "bit": 0, "width": 1}, {"name": "has_tribe", "bit": 1, "width": 1},
                        {"name": "has_keyword", "bit": 2, "width": 1}, {"name": "has_exact_card", "bit": 3, "width": 1},
                        {"name": "has_card_ids_or_name", "bit": 4, "width": 1}, {"name": "base_cost_only", "bit": 5, "width": 1},
                        {"name": "has_costs_list", "bit": 6, "width": 1}, {"name": "has_life_filter", "bit": 7, "width": 1}
                    ]}
                ]
            },
            {
                "name": "board", "offset": V4_BOARD_OFF, "slots": V4_BOARD_SLOTS, "stride": V4_BOARD_STRIDE,
                "size": V4_BOARD_SLOTS * V4_BOARD_STRIDE,
                "fields": [
                    f("card_token", 0, 2, "u16_le"), f("atk_or_clue", 2, 1, "u8"), f("hp_or_activated", 3, 1, "u8"),
                    f("max_hp", 4, 1, "u8"), f("keywords_rt", 5, 2, "u16_le"),
                    {"name": "state_flags", "offset": 7, "width": 1, "type": "bitfield", "bits": [
                        {"name": "can_attack", "bit": 0, "width": 1}, {"name": "rush_only", "bit": 1, "width": 1},
                        {"name": "evolved", "bit": 2, "width": 1}, {"name": "super_evolved", "bit": 3, "width": 1},
                        {"name": "has_barrier", "bit": 4, "width": 1}, {"name": "ambush_active", "bit": 5, "width": 1},
                        {"name": "summoned_this_turn", "bit": 6, "width": 1}, {"name": "can_attack_leader", "bit": 7, "width": 1}
                    ]},
                    {"name": "protection_flags", "offset": 8, "width": 1, "type": "bitfield", "bits": [
                        {"name": "printed_abilities_removed", "bit": 0, "width": 1}, {"name": "has_granted_last_words", "bit": 1, "width": 1},
                        {"name": "effect_destroy_immunity", "bit": 2, "width": 1}, {"name": "last_words_removed", "bit": 3, "width": 1},
                        {"name": "cannot_attack", "bit": 4, "width": 1}, {"name": "cannot_be_targeted_enemy", "bit": 5, "width": 1},
                        {"name": "forces_enemy_target", "bit": 6, "width": 1}, {"name": "turn_end_leave", "bit": 7, "width": 1}
                    ]},
                    f("attacks_remaining", 9, 1, "u8"), f("countdown_plus_1", 10, 1, "u8"), f("earth_sigil_count", 11, 1, "u8"),
                    {"name": "fused_and_barrier", "offset": 12, "width": 1, "type": "bitfield", "bits": [
                        {"name": "fused_material_count", "bit": 0, "width": 4}, {"name": "barrier_charges", "bit": 4, "width": 4}
                    ]},
                    {"name": "act_cost_and_flags", "offset": 13, "width": 1, "type": "bitfield", "bits": [
                        {"name": "activation_cost", "bit": 0, "width": 5, "applies_to":"amulet"},
                        {"name": "permanent_attack_limit_minus_one", "bit": 0, "width": 2, "applies_to":"unit"},
                        {"name": "temporary_attack_limit_minus_one", "bit": 2, "width": 2, "applies_to":"unit"},
                        {"name": "damaged", "bit": 5, "width": 1},
                        {"name": "super_evolved_this_turn", "bit": 6, "width": 1}, {"name": "has_granted_turn_end", "bit": 7, "width": 1}
                    ]},
                    f("runtime_card_type", 14, 1, "enum_u8"), f("unknown_mask", 15, 1, "bitfield")
                ]
            },
            {
                "name": "emblems", "offset": V4_EMBLEM_OFF, "slots": V4_EMBLEM_SLOTS, "stride": V4_EMBLEM_STRIDE,
                "size": V4_EMBLEM_SLOTS * V4_EMBLEM_STRIDE,
                "fields": [
                    f("source_card_token", 0, 2, "u16_le"), f("countdown_plus_1", 2, 1, "u8"),
                    f("total_activations", 3, 1, "u8"), f("remaining_activations_or_255", 4, 1, "u8"), f("aux_value", 5, 1, "u8"),
                    {"name": "flags", "offset": 6, "width": 1, "type": "bitfield", "bits": [
                        {"name": "present", "bit": 0, "width": 1}, {"name": "permanent", "bit": 1, "width": 1},
                        {"name": "once_per_turn_used", "bit": 2, "width": 1}, {"name": "has_last_words", "bit": 3, "width": 1},
                        {"name": "has_turn_start", "bit": 4, "width": 1}, {"name": "has_turn_end", "bit": 5, "width": 1}
                    ]},
                    {"name": "unknown_mask", "offset": 7, "width": 1, "type": "bitfield", "bits": [
                        {"name": "countdown_unknown", "bit": 0, "width": 1}, {"name": "activations_unknown", "bit": 1, "width": 1},
                        {"name": "remaining_unknown", "bit": 2, "width": 1}, {"name": "aux_unknown", "bit": 3, "width": 1}
                    ]}
                ]
            },
            {
                "name": "faiths", "offset": V4_FAITH_OFF, "slots": V4_FAITH_SLOTS, "stride": V4_FAITH_STRIDE,
                "size": V4_FAITH_SLOTS * V4_FAITH_STRIDE,
                "fields": [
                    f("source_card_token", 0, 2, "u16_le"), f("value", 2, 1, "u8"),
                    f("mode_selection_bonus", 3, 1, "u8"), f("granted_abilities_count", 4, 1, "u8"),
                    {"name": "flags_and_unknown", "offset": 5, "width": 1, "type": "bitfield", "bits": [
                        {"name": "present", "bit": 0, "width": 1}, {"name": "has_granted_abilities", "bit": 1, "width": 1},
                        {"name": "has_mode_bonus", "bit": 2, "width": 1},
                        {"name": "value_unknown", "bit": 4, "width": 1}, {"name": "mode_bonus_unknown", "bit": 5, "width": 1},
                        {"name": "granted_unknown", "bit": 6, "width": 1}, {"name": "presence_unknown", "bit": 7, "width": 1}
                    ]}
                ]
            },
            {
                "name": "choice", "offset": V4_CHOICE_OFF, "slots": V4_CHOICE_SLOTS, "stride": V4_CHOICE_STRIDE,
                "size": V4_CHOICE_SLOTS * V4_CHOICE_STRIDE,
                "fields": [
                    f("option_kind", 0, 1, "enum_u8"), f("slot", 1, 1, "u8"),
                    f("card_token", 2, 2, "u16_le"), f("cost_or_255", 4, 1, "u8"),
                    {"name": "flags", "offset": 5, "width": 1, "type": "bitfield", "bits": [
                        {"name": "selected", "bit": 0, "width": 1}, {"name": "confirm", "bit": 1, "width": 1},
                        {"name": "cancel", "bit": 2, "width": 1}, {"name": "mode_option", "bit": 3, "width": 1},
                        {"name": "cost_known", "bit": 4, "width": 1}
                    ]}
                ]
            },
            {
                "name": "actions", "offset": V4_ACTIONS_OFF, "slots": V4_ACTIONS_SLOTS, "stride": V4_ACTIONS_STRIDE,
                "size": V4_ACTIONS_SLOTS * V4_ACTIONS_STRIDE,
                "fields": [
                    f("effective_cost", 0, 1, "u8_or_255"),
                    {"name": "flags", "offset": 1, "width": 1, "type": "bitfield", "bits": [
                        {"name": "enhance", "bit": 0, "width": 1}, {"name": "accelerate", "bit": 1, "width": 1},
                        {"name": "crystallize", "bit": 2, "width": 1}, {"name": "fusion", "bit": 3, "width": 1},
                        {"name": "activate", "bit": 4, "width": 1}, {"name": "uses_extra_pp", "bit": 5, "width": 1},
                        {"name": "unverified", "bit": 6, "width": 1}, {"name": "cost_unknown", "bit": 7, "width": 1}
                    ]}
                ]
            },
            {
                "name": "history", "offset": V4_HISTORY_OFF, "slots": V4_HISTORY_SLOTS, "stride": V4_HISTORY_STRIDE,
                "size": V4_HISTORY_SLOTS * V4_HISTORY_STRIDE,
                "fields": [f("card_token", 0, 2, "u16_le"), f("history_kind", 2, 1, "enum_u8"), f("turn", 3, 1, "u8")]
            },
            {
                "name": "history_masks", "offset": V4_HISTORY_MASKS_OFF, "slots": 1, "stride": V4_HISTORY_MASKS_SIZE,
                "size": V4_HISTORY_MASKS_SIZE,
                "fields": [f("valid_mask", 0, 8, "u64_le"), f("current_turn_mask", 8, 8, "u64_le")]
            },
            {
                "name": "graveyard", "offset": V4_GY_OFF, "slots": V4_GY_SLOTS, "stride": V4_GY_STRIDE,
                "size": V4_GY_SLOTS * V4_GY_STRIDE,
                "fields": [
                    f("card_token", 0, 2, "u16_le"),
                    {"name": "flags", "offset": 2, "width": 1, "type": "bitfield", "bits": [
                        {"name": "gy_cause", "bit": 0, "width": 4}, {"name": "token", "bit": 4, "width": 1},
                        {"name": "derived", "bit": 5, "width": 1}, {"name": "card_type", "bit": 6, "width": 2}
                    ]}
                ]
            },
            {
                "name": "banished", "offset": V4_BANISHED_OFF, "slots": V4_BANISHED_SLOTS, "stride": V4_BANISHED_STRIDE,
                "size": V4_BANISHED_SLOTS * V4_BANISHED_STRIDE,
                "fields": [
                    f("card_token", 0, 2, "u16_le"),
                    {"name": "flags", "offset": 2, "width": 1, "type": "bitfield", "bits": [
                        {"name": "banish_cause", "bit": 0, "width": 4}, {"name": "from_board", "bit": 4, "width": 1},
                        {"name": "card_type", "bit": 5, "width": 2}
                    ]}
                ]
            },
            {
                "name": "destroyed_followers", "offset": V4_DESTROYED_FOLLOWERS_OFF, "slots": V4_DESTROYED_FOLLOWERS_SLOTS,
                "stride": V4_DESTROYED_FOLLOWERS_STRIDE, "size": V4_DESTROYED_FOLLOWERS_SLOTS * V4_DESTROYED_FOLLOWERS_STRIDE,
                "fields": [
                    f("card_token", 0, 2, "u16_le"),
                    {"name": "flags", "offset": 2, "width": 1, "type": "bitfield", "bits": [
                        {"name": "death_cause", "bit": 0, "width": 4}, {"name": "token", "bit": 4, "width": 1},
                        {"name": "derived", "bit": 5, "width": 1}, {"name": "destroyed_this_turn", "bit": 6, "width": 1}
                    ]}
                ]
            },
            {
                "name": "destroyed_amulets", "offset": V4_DESTROYED_AMULETS_OFF, "slots": V4_DESTROYED_AMULETS_SLOTS,
                "stride": V4_DESTROYED_AMULETS_STRIDE, "size": V4_DESTROYED_AMULETS_SLOTS * V4_DESTROYED_AMULETS_STRIDE,
                "fields": [
                    f("card_token", 0, 2, "u16_le"),
                    {"name": "flags", "offset": 2, "width": 1, "type": "bitfield", "bits": [
                        {"name": "death_cause", "bit": 0, "width": 4}, {"name": "crystallized", "bit": 4, "width": 1},
                        {"name": "token", "bit": 5, "width": 1}, {"name": "derived", "bit": 6, "width": 1},
                        {"name": "destroyed_this_turn", "bit": 7, "width": 1}
                    ]},
                    f("summon_countdown_plus_1", 3, 1, "u8")
                ]
            },
            {
                "name": "follower_entries", "offset": V4_FOLLOWER_ENTRIES_OFF, "slots": V4_FOLLOWER_ENTRIES_SLOTS,
                "stride": V4_FOLLOWER_ENTRIES_STRIDE, "size": V4_FOLLOWER_ENTRIES_SLOTS * V4_FOLLOWER_ENTRIES_STRIDE,
                "fields": [
                    f("card_token", 0, 2, "u16_le"),
                    {"name": "flags", "offset": 2, "width": 1, "type": "bitfield", "bits": [
                        {"name": "entry_cause", "bit": 0, "width": 4}, {"name": "entered_this_turn", "bit": 4, "width": 1},
                        {"name": "from_hand_play", "bit": 5, "width": 1}
                    ]}
                ]
            },
            {
                "name": "deck", "offset": V4_DECK_OFF, "slots": V4_DECK_SLOTS, "stride": V4_DECK_STRIDE,
                "size": V4_DECK_SLOTS * V4_DECK_STRIDE, "sorted_multiset": true,
                "fields": [f("card_token", 0, 2, "u16_le")]
            },
            {
                "name": "trigger_progress", "offset": V4_BOARD_PROGRESS_OFF, "slots": V4_BOARD_SLOTS + V4_EMBLEM_SLOTS,
                "stride": 1, "size": V4_BOARD_SLOTS + V4_EMBLEM_SLOTS,
                "order": ["own_board", "enemy_board", "own_emblems", "enemy_emblems"],
                "fields": [{"name": "progress", "offset": 0, "width": 1, "type": "u8",
                    "once_per_turn": "used_this_turn", "cyclic": "count_mod_period", "limited": "count", "other": 0}]
            },
            {
                "name": "attack_deficit", "offset": V4_ATTACK_DEFICIT_OFF,
                "slots": V4_BOARD_SLOTS, "stride": 1, "size": V4_BOARD_SLOTS,
                "order": ["own_board", "enemy_board"],
                "fields": [f("attack_below_zero", 0, 1, "u8")]
            },
            {
                "name": "extra_pp", "offset": V4_EXTRA_PP_OFF, "slots": 1, "stride": 1, "size": 1,
                "fields": [{"name": "extra_pp_turn_flags", "offset": 0, "width": 1, "type": "bitfield", "bits": [
                    {"name": "own_extra_pp_paid_this_turn", "bit": 0, "width": 1},
                    {"name": "opp_extra_pp_pending", "bit": 1, "width": 1},
                    {"name": "opp_extra_pp_paid_this_turn", "bit": 2, "width": 1}
                ]}]
            },
            {
                "name": "leader_damage", "offset": V4_LEADER_DAMAGE_BONUS_OFF, "slots": 2, "stride": 1, "size": 2,
                "order": ["own_leader", "enemy_leader"],
                "fields": [f("leader_dmg_bonus", 0, 1, "u8")]
            },
            {
                "name": "attack_bans", "offset": V4_ATTACK_BANS_OFF, "slots": V4_BOARD_SLOTS, "stride": 1, "size": V4_BOARD_SLOTS,
                "order": "board", "values": ["none", "this_turn", "through_next_turn", "indefinite"],
                "fields": [{"name": "attack_bans", "offset": 0, "width": 1, "type": "bitfield", "bits": [
                    {"name": "against_followers", "bit": 0, "width": 2},
                    {"name": "against_leaders", "bit": 2, "width": 2}
                ]}]
            },
            {
                "name": "opponent_hand_cost_changes", "offset": V4_OPP_COST_CHANGES_OFF, "slots": 1, "stride": 2, "size": 2,
                "fields": [f("public_add_amount", 0, 1, "u8"), f("public_subtract_amount", 1, 1, "u8")]
            },
            {
                "name": "fusion_progress", "offset": V4_FUSION_PROGRESS_OFF, "slots": V4_HAND_SLOTS + V4_BOARD_SLOTS,
                "stride": 1, "size": V4_HAND_SLOTS + V4_BOARD_SLOTS, "order": ["hand", "board"],
                "semantics": "Visible distinct names for name-based damage, eligible ID mask in filter order for distinct-ID transforms, or 1 on a new-name material choice.",
                "fields": [f("progress", 0, 1, "u8")]
            },
            {
                "name": "used_options", "offset": V4_USED_OPTIONS_OFF, "slots": V4_BOARD_SLOTS + V4_EMBLEM_SLOTS,
                "stride": 1, "size": V4_BOARD_SLOTS + V4_EMBLEM_SLOTS, "order": ["board", "emblems"],
                "semantics": "Bit i marks the i-th option (zero-based, card text order) already used by this non-repeating random effect.",
                "fields": [f("mask", 0, 1, "u8")]
            },
            {
                "name": "played_base_costs", "offset": V4_PLAYED_COSTS_OFF, "slots": 2,
                "stride": 1, "size": 2, "order": ["own", "enemy"],
                "semantics": "Bit i marks base cost i+1 of a form publicly played this match, independent of PP paid.",
                "fields": [f("mask", 0, 1, "u8")]
            },
            {
                "name": "entry_progress", "offset": V4_ENTRY_PROGRESS_OFF, "slots": 2,
                "stride": 4, "size": 8, "order": ["own", "enemy"],
                "semantics": "Distinct Artifact follower names by representative card ID in bit order, Test Subjects capped at 5, Drache and Aluzard capped at 255. Entire match.",
                "artifact_names": crate::obs::entries::ARTIFACTS,
                "fields": [f("artifact_mask", 0, 2, "u16_le"), f("test_subject_count", 2, 1, "u8"), f("drache_count", 3, 1, "u8")]
            },
            {
                "name": "reserved", "offset": V4_RESERVED_OFF, "slots": 1, "stride": V4_RESERVED_SIZE, "size": V4_RESERVED_SIZE
            }
        ],
        "oracle_blocks": [
            {
                "name": "opponent_hand", "offset": OV4_OPP_HAND_OFF, "slots": OV4_OPP_HAND_SLOTS,
                "stride": OV4_OPP_HAND_STRIDE, "size": OV4_OPP_HAND_SLOTS * OV4_OPP_HAND_STRIDE, "fields": hand_fields
            },
            {
                "name": "opponent_deck", "offset": OV4_OPP_DECK_OFF, "slots": OV4_OPP_DECK_SLOTS,
                "stride": OV4_OPP_DECK_STRIDE, "size": OV4_OPP_DECK_SLOTS * OV4_OPP_DECK_STRIDE,
                "sorted_multiset": true, "fields": [f("card_token", 0, 2, "u16_le")]
            },
            {
                "name": "threat", "offset": OV4_THREAT_OFF, "slots": 1, "stride": OV4_THREAT_SIZE, "size": OV4_THREAT_SIZE,
                "fields": [
                    f("playable_next_turn", 0, 1, "u8"), f("storm_atk_next_turn", 1, 1, "u8"),
                    f("ward_count_next_turn", 2, 1, "u8"), f("next_turn_evo_unlocked", 3, 1, "bool_u8"),
                    f("next_turn_sevo_unlocked", 4, 1, "bool_u8"), f("total_hand_atk", 5, 1, "u8"),
                    f("hand_followers", 6, 1, "u8"), f("hand_spells", 7, 1, "u8"), f("hand_amulets", 8, 1, "u8"),
                    f("min_hand_cost_or_255", 9, 1, "u8"), f("max_hand_cost", 10, 1, "u8"),
                    f("top_deck_enabled", 11, 1, "bool_u8"), f("threat_reserved", 12, 4, "reserved")
                ]
            },
            {
                "name": "top_deck", "offset": OV4_TOP_DECK_OFF, "slots": OV4_TOP_DECK_SLOTS,
                "stride": OV4_TOP_DECK_STRIDE, "size": OV4_TOP_DECK_SLOTS * OV4_TOP_DECK_STRIDE,
                "disabled_by_default": true,
                "fields": [
                    f("own_top_0", 0, 2, "u16_le"), f("own_top_1", 2, 2, "u16_le"), f("own_top_2", 4, 2, "u16_le"),
                    f("opp_top_0", 6, 2, "u16_le"), f("opp_top_1", 8, 2, "u16_le"), f("opp_top_2", 10, 2, "u16_le")
                ]
            },
            {
                "name": "reserved", "offset": OV4_RESERVED_OFF, "slots": 1, "stride": OV4_RESERVED_SIZE, "size": OV4_RESERVED_SIZE
            }
        ],
        "enums": {
            "phase": {"0": "mulligan", "1": "main", "2": "awaiting_choice", "3": "finished"},
            "format_id": {"0": "rotation", "1": "unlimited", "2": "take_two"},
            "choice_kind": {
                "0": "none", "1": "board", "2": "hand", "3": "graveyard",
                "4": "mode", "5": "confirm", "6": "generic", "7": "fusion"
            },
            "choice_option_kind": {
                "0": "empty", "1": "board", "2": "hand", "3": "leader", "4": "other_or_mode", "5": "graveyard"
            },
            "gy_cause": {
                "0": "other", "1": "spell_resolved", "2": "combat", "3": "zero_health",
                "4": "effect_destroy", "5": "countdown_expired", "6": "earth_sigil_depleted",
                "7": "discard", "8": "overdraw", "9": "hand_full", "10": "clue_depleted"
            },
            "banish_cause": {
                "0": "banish", "1": "clue_merge", "2": "earth_sigil_merge", "3": "return_to_hand",
                "4": "return_to_deck", "5": "effect_destroy", "6": "combat", "7": "zero_health",
                "8": "countdown_expired", "9": "earth_sigil_depleted", "10": "transform",
                "11": "hand_banish", "15": "other"
            },
            "history_kind": {
                "0": "empty", "1": "played", "2": "discarded", "3": "token_added_to_hand",
                "4": "returned_to_hand", "5": "banished_from_board"
            },
            "runtime_card_type": {
                "0": "empty", "1": "follower", "2": "amulet", "3": "crystallized_amulet",
                "4": "transformed_follower", "5": "transformed_amulet"
            },
            "death_cause": {
                "0": "other", "1": "combat", "2": "zero_health", "3": "effect_destroy",
                "4": "countdown_expired", "5": "earth_sigil_depleted", "6": "banish",
                "7": "return_to_hand", "8": "return_to_deck", "9": "transform"
            },
            "entry_cause": {
                "0": "other", "1": "play", "2": "effect_summon", "3": "deck_summon",
                "4": "hand_summon", "5": "graveyard_summon", "6": "copy_summon",
                "7": "reanimate", "8": "invocation", "9": "transform"
            }
        },
        "action_flags": {
            "enhance": ACT_FLAG_ENHANCE, "accelerate": ACT_FLAG_ACCELERATE, "crystallize": ACT_FLAG_CRYSTALLIZE,
            "fusion": ACT_FLAG_FUSION, "activate": ACT_FLAG_ACTIVATE, "uses_extra_pp": ACT_FLAG_USES_EXTRA_PP,
            "unverified": ACT_FLAG_UNVERIFIED, "cost_unknown": ACT_FLAG_COST_UNKNOWN
        },
        "unknown_masks": {
            "global": {"history": UNK_GLOBAL_HISTORY, "graveyard": UNK_GLOBAL_GRAVEYARD, "opp_hand": UNK_GLOBAL_OPP_HAND, "deck": UNK_GLOBAL_DECK},
            "hand": {"cost": UNK_HAND_COST, "stats": UNK_HAND_STATS, "spellboost": UNK_HAND_SPELLBOOST, "fusion": UNK_HAND_FUSION},
            "board": {"ward": UNK_BOARD_WARD, "attack_state": UNK_BOARD_ATTACK_STATE, "protection": UNK_BOARD_PROTECTION, "keywords": UNK_BOARD_KEYWORDS},
            "action": {"unverified": UNK_ACTION_UNVERIFIED, "cost_unknown": UNK_ACTION_COST},
            "emblem": {"countdown": UNK_EMBLEM_COUNTDOWN, "activations": UNK_EMBLEM_ACTIVATIONS, "remaining": UNK_EMBLEM_REMAINING, "aux": UNK_EMBLEM_AUX},
            "faith": {"value": UNK_FAITH_VALUE, "mode_bonus": UNK_FAITH_MODE_BONUS, "granted": UNK_FAITH_GRANTED, "presence": UNK_FAITH_PRESENCE}
        }
    });
    serde_json::to_string(&schema).unwrap_or_else(|_| "{}".to_string())
}

/// Lowercase hex FIPS 180-4 SHA-256 of `obs_v4_schema_json()`.
pub fn obs_v4_schema_sha256() -> String {
    sha256_hex(obs_v4_schema_json().as_bytes())
}

/// Export prefix-compatible append-only vocabulary table (`token -> card_id`)
/// from the loaded bundle alongside its SHA-256 fingerprint, asserting the
/// `4097`-row upper bound (`0 = PAD`, `1 = UNK`, `2..=4096`).
pub fn obs_v4_vocab_json() -> Result<String, EngineError> {
    let b = bundle();
    if b.cards.len() + (V4_VOCAB_CARD_OFFSET as usize) > V4_VOCAB_MAX_ROWS {
        return Err(EngineError::Internal(format!(
            "bundle card count {} exceeds obs_v4 vocab capacity {} (max rows {V4_VOCAB_MAX_ROWS})",
            b.cards.len(),
            V4_VOCAB_MAX_ROWS - V4_VOCAB_CARD_OFFSET as usize
        )));
    }
    let mut entries: Vec<(u16, i64)> = Vec::with_capacity(b.cards.len());
    for c in &b.cards {
        entries.push((card_token_v4_checked(c)?, c.card_id));
    }
    let body = serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_string());
    let digest = sha256_hex(body.as_bytes());
    let out = json!({
        "pad": V4_VOCAB_PAD,
        "unk": V4_VOCAB_UNK,
        "card_offset": V4_VOCAB_CARD_OFFSET,
        "max_rows": V4_VOCAB_MAX_ROWS,
        "max_token": V4_VOCAB_MAX_TOKEN,
        "count": entries.len(),
        "vocab_sha256": digest,
        "entries": entries
    });
    Ok(serde_json::to_string(&out).unwrap_or_else(|_| "{}".to_string()))
}
