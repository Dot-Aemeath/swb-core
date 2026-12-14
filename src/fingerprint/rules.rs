//! Ordered format for immutable programs, expressions and filters.
use super::*;
pub fn op_fp(o: &Op) -> Value {
    let ops = |v: &Ops| Value::Array(v.iter().map(|x| op_fp(x)).collect());
    let mut fields = vec![
        s(o.kind.as_str()),
        s(o.target.as_str()),
        json!(o.amount),
        json!(o.secondary_amount),
        oi(o.card_id),
        ints(&o.card_ids),
        json!(o.shuffle),
        match o.empty_deck_outcome {
            None => Value::Null,
            Some(e) => s(e.as_str()),
        },
        os(&o.emblem_id),
        os(&o.keyword),
        Value::Array(o.keywords.iter().map(|k| s(k)).collect()),
        os(&o.restriction),
        Value::Array(o.conditions.iter().map(cond_fp).collect()),
        expr_fp(o.amount_expr.as_ref()),
        expr_fp(o.secondary_expr.as_ref()),
        match o.mode {
            None => Value::Null,
            Some(m) => s(m.as_str()),
        },
        s(o.leader_damage_mode.as_str()),
        s(o.duration.as_str()),
        json!(o.set_attack),
        json!(o.set_health),
        os(&o.target_key),
        json!(o.bind_successful_targets),
        os(&o.condition_target_key),
        ops(&o.earth_rite_operations),
        ops(&o.necromancy_operations),
        os(&o.faith_id),
        os(&o.faith_ability_id),
        os(&o.faith_trigger),
        s(&o.faith_stacking),
        ops(&o.faith_operations),
        oi(o.graveyard_cost_max),
        oi(o.graveyard_cost_min),
        json!(o.graveyard_follower_only),
        os(&o.graveyard_card_type),
        deck_filter_fp(o.deck_filter.as_ref()),
        expr_fp(o.deck_filter_cost_expr.as_ref()),
        board_filter_fp(o.board_filter.as_ref()),
        ops(&o.then_operations),
        ops(&o.else_operations),
        Value::Array(
            o.choose_one_options
                .iter()
                .map(|c| {
                    json!([
                        s(&c.option_id),
                        s(&c.label),
                        Value::Array(c.conditions.iter().map(cond_fp).collect()),
                        ops(&c.operations)
                    ])
                })
                .collect(),
        ),
        json!(o.choose_count),
        os(&o.optional_prompt),
        ops(&o.optional_operations),
        ops(&o.repeat_operations),
        ops(&o.granted_operations),
        Value::Array(
            o.random_choice_options.iter().map(|c| json!([s(&c.option_id), s(&c.label), ops(&c.operations)])).collect(),
        ),
        Value::Array(o.random_distribution_operations.iter().map(ops).collect()),
        os(&o.random_choice_history_key),
        s(&o.emblem_remove_mode),
        json!(o.requires_target),
        json!(o.requires_full_target_count),
        json!(o.target_count),
        expr_fp(o.target_count_expr.as_ref()),
        json!(o.allow_duplicate_targets),
        json!(o.exclude_source),
        json!(o.exclude_attack_target),
        hand_filter_fp(o.hand_filter.as_ref()),
        hand_filter_fp(o.history_filter.as_ref()),
        json!(o.distinct_card_names),
        json!(o.highest_base_cost_only),
        json!(o.include_leader),
        match o.candidate_extreme {
            None => Value::Null,
            Some(c) => s(c.as_str()),
        },
        timing(o.turn_end_destroy_timing),
        timing(o.turn_end_banish_timing),
        timing(o.turn_end_ability_timing),
    ];
    if o.exclude_target_key.is_some() || o.simultaneous_with_next {
        fields.push(
            json!({"exclude_target_key": os(&o.exclude_target_key), "simultaneous_with_next": o.simultaneous_with_next}),
        );
    }
    Value::Array(fields)
}

fn timing(t: Option<TurnEndDestroyTiming>) -> Value {
    match t {
        None => Value::Null,
        Some(t) => s(t.as_str()),
    }
}

pub fn cond_fp(c: &Condition) -> Value {
    let mut value = json!([
        s(c.ctype.as_str()),
        c.value,
        os(&c.keyword),
        os(&c.card_type),
        board_filter_fp(c.board_filter.as_ref()),
        hand_filter_fp(c.card_filter.as_ref()),
        Value::Array(c.conditions.iter().map(cond_fp).collect())
    ]);
    if c.left.is_some() || c.right.is_some() || c.operator.is_some() {
        value.as_array_mut().unwrap().push(json!([
            expr_fp(c.left.as_deref()),
            c.operator.map(CompareOperator::as_str),
            expr_fp(c.right.as_deref())
        ]));
    }
    value
}

pub fn expr_fp(e: Option<&ValueExpression>) -> Value {
    match e {
        None => Value::Null,
        Some(e) => json!([
            s(e.etype.as_str()),
            e.value,
            os(&e.binding_key),
            hand_filter_fp(e.card_filter.as_ref()),
            board_filter_fp(e.board_filter.as_ref()),
            Value::Array(e.values.iter().map(|v| expr_fp(Some(v))).collect())
        ]),
    }
}

fn deck_filter_fp(f: Option<&DeckFilter>) -> Value {
    let Some(f) = f else { return Value::Null };
    let mut fields = vec![
        os(&f.card_type),
        oi(f.class_id),
        os(&f.class_name),
        oi(f.cost_min),
        oi(f.cost_max),
        ints(&f.costs),
        oi(f.card_id),
        ints(&f.card_ids),
        os(&f.card_name),
        oi(f.tribe_id),
        os(&f.tribe_name),
        oi(f.life_min),
        oi(f.life_max),
    ];
    if f.base_cost {
        fields.push(Value::Bool(true));
    }
    Value::Array(fields)
}

fn board_filter_fp(f: Option<&BoardFilter>) -> Value {
    match f {
        None => Value::Null,
        Some(f) => json!([
            os(&f.card_type),
            oi(f.class_id),
            os(&f.class_name),
            oi(f.cost_min),
            oi(f.cost_max),
            oi(f.card_id),
            os(&f.card_name),
            oi(f.tribe_id),
            os(&f.tribe_name),
            os(&f.exclude_tribe_name),
            ob(f.evolved),
            ob(f.super_evolved),
            ob(f.damaged),
            ob(f.attacked_this_turn),
            os(&f.keyword)
        ]),
    }
}

fn hand_filter_fp(f: Option<&HandFilter>) -> Value {
    match f {
        None => Value::Null,
        Some(f) => json!([
            os(&f.card_type),
            oi(f.class_id),
            os(&f.class_name),
            oi(f.cost_min),
            oi(f.cost_max),
            oi(f.card_id),
            ints(&f.exclude_card_ids),
            os(&f.card_name),
            oi(f.tribe_id),
            os(&f.tribe_name),
            os(&f.keyword)
        ]),
    }
}

pub(super) fn event_filter_fp(f: Option<&EventCardFilter>) -> Value {
    match f {
        None => Value::Null,
        Some(f) => {
            let mut v = vec![
                os(&f.card_type),
                oi(f.class_id),
                os(&f.class_name),
                oi(f.tribe_id),
                os(&f.tribe_name),
                oi(f.cost_min),
                oi(f.cost_max),
                ints(&f.current_costs),
                oi(f.card_id),
                os(&f.card_name),
                os(&f.keyword),
                ob(f.enhanced),
                ob(f.cost_changed),
            ];
            if f.leave_cause.is_some() || f.health_decreased.is_some() {
                v.push(os(&f.leave_cause));
                v.push(ob(f.health_decreased));
            }
            Value::Array(v)
        }
    }
}
