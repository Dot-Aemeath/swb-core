"""Winterfest mechanics in the common SWB rule IR, consumed by the Blood compiler.

A higher Enhance mode contains its lower tiers as well. The paid super-evolution
path already runs both the evolve and super_evolve triggers, in that order.
"""

from collections import defaultdict
from copy import deepcopy


FROSTY, KNIGHT, WILD = 90001120, 90001130, 90001140
SNOW = {"card_type": "随从", "tribe_name": "雪人"}
PUPPET = {"card_type": "随从", "tribe_name": "人偶"}
ARTIFACT = {"card_type": "随从", "tribe_name": "创造物"}
OWN = "own_leader"
ENEMY = "enemy_leader"
TARGET = "previous_target"
EVENT = "event_source"
SELF = "self"
END = "until_end_of_turn"
DAMAGE_FLAG = "controller_leader_damaged_this_turn"


def op(kind, target=OWN, amount=0, **data):
    return dict(kind=kind, target=target, amount=amount, **deepcopy(data))


def node(kind, value=None, **data):
    return dict(type=kind, **({"value": value} if value is not None else {}), **deepcopy(data))


def constant(value):
    return node("constant", value)


def compare(left, operator, right):
    return node("compare", left=left, operator=operator, right=right)


def only(predicate, yes, no=()):
    return op("conditional", conditions=[predicate], then_operations=list(yes), else_operations=list(no))


def option(key, label, *effects):
    return dict(option_id=key, label=label, operations=list(effects), conditions=[])


def add(cid, target=OWN, **data):
    return op("add_card", target, card_id=cid, **data)


def summon(cid, **data):
    return op("summon", card_id=cid, **data)


def evolve(key):
    return op("evolve_unit", TARGET, target_key=key)


def summon_evolved(cid, count):
    keys = [f"winterfest_summon_{i}" for i in range(count)]
    return [summon(cid, target_key=k) for k in keys] + [evolve(k) for k in keys]


def keyword(target, name, **data):
    return op("add_keyword", target, keyword=name, **data)


def buff(target, atk, hp, **data):
    return op("buff_unit", target, atk, secondary_amount=hp, **data)


def draw(n, target=OWN):
    return op("draw", target, n)


def tutor(**criteria):
    return op("draw_filtered", OWN, 1, deck_filter=criteria)


def heal(n, target=OWN):
    return op("heal_leader", target, n)


def hit(n, target=OWN):
    return op("damage_leader", target, n)


def damage(n, target="enemy_unit", **data):
    return op("damage_unit", target, n, **data)


def boost(n):
    return op("spellboost_hand", "all_own_hand", n)


def crest_id(cid):
    return f"winterfest_{cid + 2}"


def gain(cid, **data):
    return op("gain_emblem", emblem_id=crest_id(cid), **data)


def reaction(event, effects, *, own=False, once=False, filter_by=None, maximum=None):
    return dict(trigger=event, operations=list(effects), event_filter=deepcopy(filter_by), conditions=[],
                event_scope="owner_event", turn_scope="owner_turn" if own else "any_turn",
                once_per_turn=once, max_activations=maximum)


def crest(source, countdown, *triggers, last=()):
    return dict(emblem_id=crest_id(source), source_card_id=source, stacking="allow",
                countdown=countdown, triggers=list(triggers), last_words=list(last),
                on_gain=[], on_expire=[], passives=[])


def crests():
    return [
        crest(11103310, 4, reaction("attack_declared", [heal(1)], own=True, once=True)),
        crest(11104110, None, reaction("follower_evolved", [
            buff("all_own_units", 1, 1), op("restore_evolution_points", OWN, 1)],
            own=True, once=True, filter_by={"card_type": "随从", "class_id": 0})),
        crest(11111310, 2, reaction("turn_end", [buff("all_enemy_units", 0, -5)], own=True)),
        crest(11114110, 2, last=[
            *summon_evolved(FROSTY, 1),
            keyword(TARGET, "疾驰", target_key="winterfest_summon_0")]),
        crest(11124120, 2,
              reaction("follower_summoned", [op("increase_countdown", "emblem_self", 1)], filter_by=SNOW),
              reaction("turn_end", [damage(0, "random_enemy_unit",
                                             amount_expr=node("source_emblem_countdown"))], own=True)),
        crest(11134110, 3,
              reaction("attack_declared", [buff(EVENT, 1, 0)], filter_by=SNOW),
              reaction("turn_start", [summon(90032110, target_key="winter_onion"),
                                      op("add_tribe", TARGET, 22, target_key="winter_onion")], own=True)),
        crest(11154110, 3, reaction("leader_damaged", [
            summon(90051120, target_key="winter_bat"), keyword(TARGET, "突进", target_key="winter_bat")],
            own=True)),
        crest(11163310, 3, reaction("turn_end", [draw(1), heal(1)], own=True)),
        crest(11174110, None, reaction("follower_summoned", [
            keyword(EVENT, "疾驰"), keyword(EVENT, "守护")], filter_by=PUPPET)),
    ]


class Rules:
    def __init__(self):
        self.rules = []
        self.modes = defaultdict(list)
        self.listeners = defaultdict(list)
        self.activations = {}
        self.passives = defaultdict(list)

    def emit(self, cid, trigger, *effects):
        self.rules.append(dict(card_id=cid, trigger=trigger, operations=list(effects)))

    def play(self, cid, *effects):
        self.emit(cid, "play", *effects)

    def enter(self, cid, *effects):
        self.emit(cid, "fanfare", *effects)

    def evo(self, cid, *effects):
        self.emit(cid, "evolve", *effects)

    def super_evo(self, cid, *effects):
        self.emit(cid, "super_evolve", *effects)

    def death(self, cid, *effects):
        self.emit(cid, "last_words", *effects)

    def end(self, cid, *effects):
        self.emit(cid, "turn_end", *effects)

    def activate(self, cid, cost, *effects):
        self.activations[cid] = dict(card_id=cid, cost=cost)
        self.emit(cid, "activate", *effects)

    def mode(self, cid, cost, *effects, replace=False, crystal=False):
        kind = "crystallize" if crystal else "enhance"
        self.modes[cid].append(dict(mode_id=f"{kind}_{cost}", mode_type=kind, cost=cost,
                                    resulting_card_type="护符" if crystal else None,
                                    operations=list(effects), countdown=None, conditions=[],
                                    replace_base_operations=replace))

    def watch(self, cid, event, *effects, relation="any", **settings):
        r = reaction(event, effects, **settings)
        self.listeners[cid].append(dict(card_id=cid, zone="board", event=r.pop("trigger"),
                                        source_relation=relation, **r))

    def passive(self, cid, kind, **data):
        self.passives[cid].append(dict(card_id=cid, kind=kind, **data))


def neutral(r):
    r.death(11101110, tutor(card_type="随从", cost_min=2, cost_max=2))
    r.play(11101310, op("buff_hand_card", "own_hand", secondary_amount=2, requires_target=True,
                        hand_filter={"card_type": "随从"}))
    r.enter(11102110, summon(11161120), summon(11161120))
    r.evo(11102110, keyword("own_unit", "屏障", exclude_source=True))
    r.play(11102310, damage(1, "enemy_unit_or_leader", requires_target=True))
    r.enter(11103110, damage(3))
    r.mode(11103110, 5, summon(11101110))
    # The official FAQ for 11103110 excludes the Enhance effect on replay.
    r.evo(11103110, op("replay_source_fanfare", SELF))
    r.play(11103310, op("choose_one", choose_count=1, choose_one_options=[
        option("winter_two_snowmen", "召唤两个冰雪雪人", summon(FROSTY), summon(FROSTY)),
        option("winter_attack_crest", "获得怠惰的偷吃纹章", gain(11103310))]))
    r.enter(11104110, op("transform", "enemy_unit", card_id=FROSTY))
    count = node("add", values=[node("controller_hand_count", card_filter={"class_id": 0}),
                                node("controller_deck_count", card_filter={"class_id": 0})])
    r.evo(11104110, gain(11104110, conditions=[compare(count, ">=", constant(12))]))
    # Each listener exhausts after its third matching play, without cycling.
    r.watch(11104120, "card_played",
            only(node("listener_activation_count_equals", 1), [keyword(EVENT, "突进")]),
            only(node("listener_activation_count_equals", 2), [keyword(EVENT, "守护"), keyword(EVENT, "屏障")]),
            only(node("listener_activation_count_equals", 3), [buff(EVENT, 3, 3)]),
            relation="other", filter_by={"card_type": "随从"}, maximum=3)


def forest(r):
    r.enter(11111110, add(90011110), add(90011110))
    others = node("subtract", values=[node("controller_board_count"), constant(1)])
    r.evo(11111110, op("buff_unit", SELF, amount_expr=others, secondary_expr=others))
    r.death(11111120, hit(6, ENEMY))
    r.play(11111310, gain(11111310))
    r.enter(11112110, keyword("own_unit", "屏障", exclude_source=True))
    r.mode(11112120, 2, summon(FROSTY))
    r.play(11112310, damage(4, requires_target=True), tutor(card_type="法术"))
    r.enter(11113110, summon(FROSTY))
    r.watch(11113110, "follower_summoned", buff(EVENT, 1, 0), keyword(EVENT, "突进"), filter_by=SNOW)
    r.evo(11113110, add(WILD), add(KNIGHT))
    r.play(11113310, op("return_to_hand", "own_board", requires_target=True),
           op("draw", OWN, 1, conditions=[node("controller_combo_at_least", 3)]))
    r.enter(11114110, *summon_evolved(FROSTY, 1))
    r.evo(11114110, gain(11114110))
    r.super_evo(11114110, op("reduce_countdown", "all_own_emblems", 2, emblem_id=crest_id(11114110)))
    r.enter(11114120, draw(2), op("restore_mana", OWN, 2))
    r.watch(11114120, "card_played", damage(2, "random_enemy_unit"), relation="other")


def sword(r):
    r.enter(11121110, add(90021330), add(90021340), add(90021350, ENEMY))
    r.enter(11121120, draw(1), draw(1, ENEMY), heal(2, "all_leaders"))
    r.play(11121310, draw(1))
    r.mode(11121310, 2, add(90021310))
    r.enter(11122110, summon(FROSTY))
    r.mode(11122110, 3, summon(FROSTY), summon(FROSTY), replace=True)
    r.enter(11122120, *summon_evolved(KNIGHT, 1))
    r.mode(11122120, 7, *summon_evolved(KNIGHT, 2), replace=True)
    r.watch(11122120, "follower_summoned", draw(1), filter_by=SNOW)
    r.mode(11123110, 4, op("restore_mana", OWN, 1), add(KNIGHT))
    r.mode(11123110, 6, op("restore_mana", OWN, 3), add(KNIGHT), add(WILD))
    r.play(11123310, summon(FROSTY))
    r.mode(11123310, 3, *summon_evolved(FROSTY, 1), replace=True)
    r.mode(11123310, 5, *summon_evolved(FROSTY, 2), buff("all_own_units", 1, 1, board_filter=SNOW),
           replace=True)
    r.passive(11124110, "ignores_ward")
    r.mode(11124110, 9, summon(WILD), summon(KNIGHT),
           op("grant_attack_ability", SELF, granted_operations=[
               damage(0, "all_enemy_units", amount_expr=node("source_attack"))]))
    r.mode(11124120, 4, gain(11124120))
    r.evo(11124120, summon(FROSTY))
    r.play(11122310, op("destroy", "enemy_unit", requires_target=True), summon(10221120))


def rune(r):
    r.enter(11131110, op("repeat", amount_expr=node("source_spellboost_count"),
                          repeat_operations=[summon(FROSTY)]))
    r.death(11131110, boost(1))
    r.enter(11131120, summon(FROSTY), summon(FROSTY))
    r.end(11131120, op("spellboost_hand", "all_own_hand",
                      amount_expr=node("controller_board_count", board_filter=SNOW)))
    r.evo(11131120, summon(KNIGHT))
    for cid in (11131310, 11132310, 11134120):
        r.passive(cid, "spellboost_cost_reduction", amount=1)
    r.play(11131310, op("destroy", "enemy_unit", requires_target=True))
    r.enter(11132110, summon(WILD), summon(WILD), summon(KNIGHT), summon(KNIGHT))
    r.super_evo(11132110, buff("all_own_units", 1, 1, board_filter=SNOW))
    r.enter(11132120, draw(1), boost(1))
    r.evo(11132120, op("replay_source_fanfare", SELF))
    r.play(11132310, op("grant_ignores_ward", "own_unit", requires_target=True))
    r.death(11133110, op("add_earth_sigils", OWN, 1))
    r.super_evo(11133110, op("earth_rite", OWN, 2, earth_rite_operations=[draw(2), heal(2)]))
    r.play(11133310, only(node("source_spellboost_count_at_least", 5), [summon(WILD)], [summon(KNIGHT)]))
    r.enter(11134110, *(effect for i in range(3) for effect in (
        summon(90032110, target_key=f"winter_onion_{i}"),
        op("add_tribe", TARGET, 22, target_key=f"winter_onion_{i}"))))
    r.evo(11134110, gain(11134110))
    r.enter(11134120, op("return_to_deck", "all_own_hand"), draw(6), boost(6))


def dragon(r):
    r.enter(11141110, damage(9, target_count=2), draw(2))
    r.enter(11141120, summon(90041130), summon(90041130))
    r.evo(11141120, buff("all_own_units", 0, 2, board_filter={"card_type": "随从", "tribe_name": "海洋"}))
    r.play(11141310, summon(90041120, target_key="winter_dragon"),
           op("add_attack_restriction", TARGET, target_key="winter_dragon",
              restriction="cannot_attack_unless_overflow"))
    r.enter(11142110, op("change_max_mana", OWN, 1))
    r.evo(11142110, op("replay_source_fanfare", SELF))
    r.enter(11142120, op("draw", OWN, 1, conditions=[node("controller_overflow")]))
    r.evo(11142120, damage(2))
    r.play(11142310, summon(90041120), damage(5, "all_enemy_units_and_leader"))
    r.enter(11143110, summon(WILD, conditions=[node("controller_overflow")]))
    r.play(11143310, op("change_cost", "own_hand", 2, mode="subtract", requires_target=True))
    r.enter(11144110, op("change_deck_cost", OWN, 5, mode="set", deck_filter={"cost_min": 6}),
            damage(5, "all_enemy_units", conditions=[compare(node("source_cost"), "<=", constant(5))]))
    # Form 11144122 uses its parent's identity for bounce, grave and replay.
    r.mode(11144120, 2, crystal=True)
    r.activate(11144120, 0, op("destroy", SELF), damage(3))
    r.enter(11144120, summon(11144120, summon_mode_id="crystallize_2"),
            summon(11144120, summon_mode_id="crystallize_2", conditions=[node("controller_overflow")]))
    r.evo(11144120, summon(11144120, summon_mode_id="crystallize_2"))


def abyss(r):
    r.enter(11151110, hit(1))
    r.death(11151110, hit(5, ENEMY))
    r.enter(11151120, op("destroy", "enemy_unit"))
    r.play(11151310, damage(4, requires_target=True), hit(1))
    r.enter(11152110, hit(1))
    r.evo(11152110, op("add_attack_restriction", "enemy_unit", duration="until_end_of_opponent_turn",
                      restriction="cannot_attack"))
    r.enter(11152120, only(node(DAMAGE_FLAG), [draw(2)], [draw(1)]))
    r.evo(11152120, summon(11161120))
    r.play(11152310, op("reanimate", OWN, 7), hit(3))
    r.emit(11153110, "attack", hit(1), op("grant_attacks_per_turn", SELF, 2, duration=END,
                                        conditions=[node("attack_target_exists")]))
    r.play(11153310, only(node(DAMAGE_FLAG), [summon(WILD)], [summon(KNIGHT)]))
    r.enter(11154110, gain(11154110), hit(1, "all_leaders"))
    r.evo(11154110, hit(1, "all_leaders"))
    r.super_evo(11154110, hit(1, "all_leaders"))
    r.enter(11154120, hit(1), add(90054120))
    r.evo(11154120, hit(1), add(90054110))


def haven(r):
    r.enter(11161110, summon(KNIGHT), summon(KNIGHT))
    r.mode(11161120, 6, buff(SELF, 2, 2), keyword(SELF, "疾驰"))
    r.play(11161310, heal(1))
    r.mode(11161310, 3, draw(2))
    r.enter(11162110, heal(1))
    r.watch(11162110, "leader_healed", damage(3, "random_enemy_unit"), own=True)
    r.enter(11162120, op("banish", "all_enemy_units", conditions=[node("target_health_at_most", 3)]))
    r.play(11162310, op("destroy", "random_any_unit", candidate_extreme="highest_attack"))
    r.mode(11163110, 6, op("super_evolve_unit", SELF))
    r.end(11163110, only(node("source_evolved"), [heal(2)], [heal(1)]))
    r.play(11163310, op("return_to_deck", "own_hand", requires_target=True), gain(11163310))
    r.evo(11164110, summon(90064220))
    r.super_evo(11164110, heal(3))
    r.watch(90064220, "leader_healed", buff("all_own_units", 1, 1), own=True)
    r.enter(11164120, tutor(card_type="随从", cost_min=5))
    r.evo(11164120, damage(2))


def portal(r):
    r.enter(11171110, op("buff_unit", SELF,
                          secondary_expr=node("controller_entered_follower_distinct_count",
                                              card_filter=ARTIFACT)))
    r.enter(11171120, add(90071150))
    r.evo(11171120, summon(KNIGHT))
    r.play(11171310, summon(90071160), summon(90071140), summon(90071150))
    r.enter(11172110, summon(90071120), add(90071120))
    r.evo(11172110, keyword("all_own_units", "守护", board_filter=PUPPET))
    r.enter(11172120, add(90072120, target_key="winter_fort"),
            keyword(TARGET, "屏障", target_key="winter_fort"))
    r.super_evo(11172120, op("summon_hand_copy", "own_hand", hand_filter={**ARTIFACT, "cost_max": 5}))
    r.play(11172310, add(90071110), add(90071110), add(90071110))
    r.mode(11173110, 4, op("evolve_unit", SELF))
    r.mode(11173110, 10, op("evolve_unit", SELF),
           op("draw_filtered", OWN, 1, deck_filter={"card_type": "随从"},
              candidate_extreme="highest_cost", target_key="winter_highest"),
           op("change_cost", TARGET, 0, mode="set", duration=END, target_key="winter_highest"))
    ours, theirs = node("controller_health"), node("opponent_health")
    r.play(11173310, only(compare(ours, ">", theirs), [hit(2, ENEMY)],
                          [only(compare(ours, "<", theirs), [heal(3)])]))
    r.enter(11174110, gain(11174110), summon(90074120), summon(90074130))
    r.super_evo(11174110, add(90071120, target_key="winter_improved"),
                add(90071110, target_key="winter_puppet"),
                keyword(TARGET, "必杀", target_key="winter_improved"),
                keyword(TARGET, "必杀", target_key="winter_puppet"))
    r.enter(11174120, op("discard", "all_own_hand"))
    r.end(11174120, op("destroy", "all_enemy_units"))
    r.death(11174120, summon(11174120))


def make_rules():
    result = Rules()
    for group in (neutral, forest, sword, rune, dragon, abyss, haven, portal):
        group(result)
    return result
