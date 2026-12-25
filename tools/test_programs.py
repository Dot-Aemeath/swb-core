"""Test-only definitions built dynamically by the Rust integration tests.

The public bundle, card vocabulary and deck validation are independent of
these non-collectible fixtures. The test code refers to symbols, never to a
particular program counter or crest array index.
"""


def add_test_programs(rules, leaders, traces, program, events, owners, turns,
                      emblem_ids, symbols, tokens):
    def crest(key, cid, trigger, ops, limit=0, once=0, scope="any_turn"):
        index = len(leaders.rows)
        assert key not in emblem_ids and cid in tokens
        emblem_ids[key] = index
        symbols.append(f"priv const TEST_{key.upper()}: u8 = {index}")
        start = traces.add(event=events[trigger], owner=owners["owner_event"],
                           turn=turns[scope], body=program(ops), limit=limit, once=once)
        leaders.rows.append(dict(source=cid, stacking=1, reactions=start))

    mode = rules[10173120]["fanfare"]
    crest("audit_attack_mode", 10173120, "attack_declared", mode)
    for target in ("event_source", "attack_target"):
        change = dict(kind="transform", target=target, card_id=90061130)
        crest("audit_attack_"+target, 10173120, "attack_declared", [*mode, change])
    crest("audit_amulet_ping", 10001130, "amulet_destroyed",
          [dict(kind="damage_leader", target="enemy_leader", amount=1)], 2)
    for key, trigger in (("start", "turn_started"), ("amulet", "amulet_destroyed"),
                         ("entry", "follower_summoned")):
        crest(f"audit_{key}_prompt", 10214110, trigger,
              [dict(kind="damage_unit", target="enemy_unit", amount=1)], once=1, scope="owner_turn")
    crest("audit_card_draw", 10001130, "card_played",
          [dict(kind="draw", target="own_leader", amount=1)], limit=2)
    skipped = program([
        dict(kind="damage_leader", target="enemy_leader", amount=3),
        dict(kind="damage_leader", target="enemy_leader", amount=1,
             conditions=[dict(type="controller_combo_at_least", value=99)]),
    ])
    clue = program([dict(kind="summon", target="own_leader", card_id=90001210),
                    dict(kind="damage_unit", target="enemy_unit", amount=3)])
    symbols.extend((f"priv const TEST_AUDIT_SKIPPED: u16 = {skipped}",
                    f"priv const TEST_AUDIT_CLUE: u16 = {clue}"))
