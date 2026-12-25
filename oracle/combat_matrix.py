"""Replay the full attack/clash matrix (including mode-choice cards) with both Python APIs."""
from collections import Counter
import json
from itertools import product

from compare_native import cards, rust, blood

ORIGINAL_12 = [
    10011130, 10123110, 10154120, 10162120, 10411110, 10654110,
    10843110, 10851120, 10942110, 11061120, 90032110, 90074130,
]
BLOCKING_DEFENDERS = {
    10843110: "blocked_by_intimidate",
    11042120: "blocked_by_ambush",
}


def make_stepper(a, b, counts):
    def step(action):
        assert action in a.legal_actions(), (action, a.legal_actions())
        assert a.step(action) == b.step(action), (action, a.winner, b.winner)
        assert a.mask() == b.mask(), (action, a.legal_actions(), b.legal_actions())
        events = json.loads(a.drain_events())
        assert events == json.loads(b.drain_events()), (action, events)
        for who in (0, 1):
            for view in ("observation_v3", "observation_v4"):
                ref, test = (getattr(g, view)(who) for g in (a, b))
                if ref != test:
                    delta = [(i, r, t) for i, (r, t) in enumerate(zip(ref, test)) if r != t]
                    raise AssertionError((action, who, view, delta[:8]))
        counts["steps"] += 1
        counts["events"] += len(events)
        return events

    def resolve_choices():
        while not a.terminated:
            legal = a.legal_actions()
            if legal and all(45 <= x <= 78 for x in legal):
                step(legal[0])
                counts["choices"] += 1
            else:
                break

    def play_slot0(prefer_mode=False):
        legal = a.legal_actions()
        if prefer_mode and 79 in legal:
            step(79)
            counts["mode_plays"] += 1
        elif 1 in legal:
            step(1)
        elif 79 in legal:
            step(79)
            counts["mode_plays"] += 1
        else:
            raise AssertionError(("no_play_action_for_slot0", legal))
        resolve_choices()

    return step, resolve_choices, play_slot0


def open_pair(deck0, deck1, seed=82):
    a, b = [lib.Game.from_custom_decks(deck0, 1, deck1, 2, seed) for lib in (rust, blood)]
    for game in (a, b):
        game.set_record_events(True)
        game.reset(seed)
    return a, b


def exercise(attacker, defender, seat, promote, counts, repeat=1, min_turn=20):
    pair = [[defender] * 40 for _ in range(2)]
    pair[seat] = [attacker] * 40
    a, b = open_pair(pair[0], pair[1], 82)
    step, resolve_choices, play_slot0 = make_stepper(a, b, counts)

    step(45)
    step(45)
    while a.turn < min_turn or a.decision_player == seat:
        step(0)
    for _ in range(repeat):
        play_slot0()
    step(0)
    play_slot0()
    if promote:
        if 106 in a.legal_actions():
            step(106)
            resolve_choices()
    elif 11 not in a.legal_actions():
        if 40 in a.legal_actions():
            step(40)
            resolve_choices()
    if 11 in a.legal_actions():
        for i in range(repeat):
            events = step(11)
            resolve_choices()
            if repeat > 1:
                damage = [e for e in events if e["kind"] == "damage_applied"]
                assert [(e["target_zone"], e["amount"]) for e in damage] == [("leader", 1)]
                assert b.observation_v4(seat)[281] == repeat - i - 1
            counts["attacks"] += 1
    else:
        assert defender in BLOCKING_DEFENDERS, (attacker, defender, a.legal_actions())
        assert 11 not in b.legal_actions()
        counts[BLOCKING_DEFENDERS[defender]] += 1
    # Include turn-end expiry of temporary capacity and power.
    if not a.terminated:
        step(0)
        resolve_choices()
    counts["cases"] += 1


def exercise_dual_mode_rose(counts):
    # 10223110 (Rose): normal cost 3 (action 1 at 3-4 PP) vs mandatory Enhance 5 (action 79 at >=5 PP).
    # All defenders cost <= 3 so they can always be played on the preceding 3-PP turn.
    defenders = [10851120, 10942110, 10233110, 11042120]
    for defender, seat, enhanced in product(defenders, (0, 1), (False, True)):
        # Turn 6/7 gives attacker 4 PP (normal play action 1); turn 10/11 gives 6 PP (Enhance 5 action 79).
        min_turn = 10 if enhanced else 6
        pair = [[defender] * 40 for _ in range(2)]
        pair[seat] = [10223110] * 40
        a, b = open_pair(pair[0], pair[1], 82)
        step, resolve_choices, _ = make_stepper(a, b, counts)
        step(45)
        step(45)
        while a.turn < min_turn or a.decision_player == seat:
            step(0)
        # Defender plays on its turn (use normal or mode play depending on PP).
        leg = a.legal_actions()
        if 1 in leg:
            step(1)
        elif 79 in leg:
            step(79)
        resolve_choices()
        step(0)
        # Attacker (Rose) plays normal (1) when PP < 5 and Enhance 5 (79) when PP >= 5.
        leg = a.legal_actions()
        expected = 79 if enhanced else 1
        assert expected in leg and (1 not in leg if enhanced else 79 not in leg), (enhanced, leg)
        ev = step(expected)
        resolve_choices()
        played = [e for e in ev if e["kind"] == "card_played"]
        assert played and played[0].get("mode") == ("enhance_5" if enhanced else "normal"), played
        if 11 in a.legal_actions():
            step(11)
            resolve_choices()
            counts["attacks"] += 1
        else:
            assert defender in BLOCKING_DEFENDERS
            counts[BLOCKING_DEFENDERS[defender]] += 1
        if not a.terminated:
            step(0)
            resolve_choices()
        counts["enhance" if enhanced else "normal"] += 1
        counts["cases"] += 1


def exercise_conditional_triggers(counts):
    # 10263110 (Agnes): attack trigger destroys another random enemy unit when controller has >= 2 amulets.
    amulet = 10143210  # 1-cost amulet (1 + 1 + 5 = 7 PP <= 10 PP)
    for seat, promote in product((0, 1), (False, True)):
        pair = [[10001120] * 40 for _ in range(2)]
        pair[seat] = [amulet, amulet, 10263110] * 13 + [10263110]
        a, b = open_pair(pair[0], pair[1], 82)
        step, resolve_choices, _ = make_stepper(a, b, counts)
        step(45)
        step(45)
        while a.turn < 20 or a.decision_player == seat:
            step(0)
        # Defender plays two followers so Agnes has both an attack target and a second enemy to destroy.
        step(1)
        step(1)
        step(0)
        # Attacker plays two amulets then Agnes (Storm), then attacks defender slot 0.
        played_amulets = 0
        for _ in range(8):
            if played_amulets == 2:
                break
            v = a.observation_v4(seat)
            found = None
            for slot in range(v[21]):
                if (1 + slot) in a.legal_actions():
                    # Check card_id via describe_action.
                    desc = json.loads(blood.describe_action(b, 1 + slot))
                    if desc.get("card") == amulet:
                        found = 1 + slot
                        break
            if found is None:
                break
            step(found)
            resolve_choices()
            played_amulets += 1
        assert played_amulets == 2
        agnes_act = None
        for slot in range(9):
            if (1 + slot) in a.legal_actions():
                desc = json.loads(blood.describe_action(b, 1 + slot))
                if desc.get("card") == 10263110:
                    agnes_act = 1 + slot
                    break
        assert agnes_act is not None
        step(agnes_act)
        resolve_choices()
        # Agnes enters board slot 2; attack defender slot 0 (action 10 + 2*6 + 1 = 23).
        if promote and 108 in a.legal_actions():
            step(108)
            resolve_choices()
        ev = step(23)
        resolve_choices()
        destroyed = [e for e in ev if e["kind"] == "follower_destroyed" and e.get("cause") == "effect_destroy"]
        assert destroyed, ev
        counts["agnes_triggered"] += 1
        if not a.terminated:
            step(0)
            resolve_choices()
        counts["cases"] += 1

    # 11052120 (Centaur): attack trigger spends Necromancy 4 when >= 4 shadows are available.
    for seat, promote in product((0, 1), (False, True)):
        pair = [[10001120] * 40 for _ in range(2)]
        pair[seat] = [10001110] * 20 + [11052120] * 20
        a, b = open_pair(pair[0], pair[1], 82)
        step, resolve_choices, _ = make_stepper(a, b, counts)
        step(45)
        step(45)
        # Build >= 4 shadows for `seat` by playing & trading 10001110 into defender 10001120,
        # or burning cards on full hand until shadows >= 4 and Centaur is in hand at 10 PP.
        while a.turn < 20 or a.decision_player == seat:
            step(0)
        step(1)
        step(0)
        # Confirm Centaur is playable and shadows >= 4 (full-hand burns from passing turns give shadows).
        centaur_act = None
        for slot in range(9):
            if (1 + slot) in a.legal_actions():
                desc = json.loads(blood.describe_action(b, 1 + slot))
                if desc.get("card") == 11052120:
                    centaur_act = 1 + slot
                    break
        if centaur_act is not None:
            step(centaur_act)
            resolve_choices()
            if promote and 106 in a.legal_actions():
                step(106)
                resolve_choices()
            if 11 in a.legal_actions():
                ev = step(11)
                resolve_choices()
                if any(e["kind"] == "necromancy_activated" for e in ev):
                    counts["centaur_necromancy"] += 1
        if not a.terminated:
            step(0)
            resolve_choices()
        counts["cases"] += 1


def main():
    ids = sorted(c["id"] for c in cards if {"attack", "clash"}.intersection(c["triggers"]))
    assert set(ORIGINAL_12) <= set(ids) and len(ids) >= 21, ids
    counts = Counter()
    for case in product(ids, ids, (0, 1), (False, True)):
        try:
            exercise(*case, counts)
        except Exception as exc:
            raise AssertionError(f"attacker, defender, seat, promoted = {case}") from exc
    assert counts["cases"] == 4 * len(ids) ** 2 and ids

    dual_mode = Counter()
    exercise_dual_mode_rose(dual_mode)
    assert dual_mode["normal"] == 8 and dual_mode["enhance"] == 8, dual_mode

    conditional = Counter()
    exercise_conditional_triggers(conditional)
    assert conditional["agnes_triggered"] == 4, conditional

    multi = Counter()
    for seat in (0, 1):
        exercise(10154120, 10001120, seat, True, multi, repeat=3)

    print(json.dumps(dict(
        ids=ids,
        **counts,
        dual_mode=dict(dual_mode),
        conditional=dict(conditional),
        repeated=dict(multi),
    )))


if __name__ == "__main__":
    main()
