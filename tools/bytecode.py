"""Lower the pinned bundle to read-only Blood rule tables.

Every branch gets a program counter. Index zero denotes the empty program.
All card references use the same one-based tokens as V2/V3. The catalog and
the executable allowlist are deliberately separate until differential tests
cover each family. No runtime parser or foreign rule callbacks are required.
"""
from collections import Counter, defaultdict
from dataclasses import dataclass, field
import hashlib
import json
from pathlib import Path
import re
from cards import BITS, DIGEST, FILE, ROOT, RAW, OUTPUT

raw = RAW
if hashlib.sha256(raw).hexdigest() != DIGEST:
    raise ValueError("Re-audit changed bundle before lowering")
bundle = json.loads(raw)
cards = {c["card_id"]: c for c in bundle["cards"]}
tokens = {cid: i for i, cid in enumerate(cards, 1)}
names, tribes, classes = {}, {}, {}
for cid, card in cards.items():
    names.setdefault(card["name"], tokens[cid])
    tribes[card["tribe_name"]] = card["tribe_id"]
    classes[card["class_name"]] = card["class_id"]
rules = defaultdict(dict)
for rule in bundle["rules"]:
    d = rules[rule["card_id"]]
    assert rule["trigger"] not in d
    d[rule["trigger"]] = rule["operations"]
passives = dict(bundle["passives"])
modes = dict(bundle["play_modes"])
listeners = dict(bundle["listener_defs"])
emblems = dict(bundle["emblem_defs"])
emblem_ids = {key: i for i, key in enumerate(sorted(emblems, key=lambda k: (k.startswith("winterfest_"), k)), 1)}
faiths = dict(sorted(bundle["faith_defs"],key=lambda item:(item[1]['faith_id'],item[0])))
faith_ids = {v["faith_id"]: i for i, v in enumerate(faiths.values(), 1)}
activations = dict(bundle["activation_defs"])
countdowns = dict(bundle["countdowns"])
fusions = dict(bundle["fusion_defs"])
invocations = dict(bundle["invocation_defs"])
bursts = dict(bundle["union_burst_defs"])
timing = (FILE.parent.parent / "src/types/timing.rs").read_text(encoding="utf8")
events = re.findall(r'\w+ = "([^"]+)"', timing.split("str_enum!(EventType {")[1].split("});")[0])
triggers = re.findall(r'\w+ = "([^"]+)"', timing.split("str_enum!(Trigger {")[1].split("});")[0])
types = {None: 0, "随从": 1, "法术": 2, "护符": 3}
bits = {**BITS, "无敌": 8, "光纹": 8, "光紋": 8, "障壁": 6, "魔力增幅": 9, "融合": 10, "谢幕曲": 11,
        "魔力增幅时": 9}
bindings = {}
options = []
mode_labels = [None]
confirmations = {}
signature = {"flags": {}, "symbols": {}}


def walk(value):
    if isinstance(value, dict):
        yield value
        for v in value.values():
            yield from walk(v)
    elif isinstance(value, list):
        for v in value:
            yield from walk(v)


all_ops = [o for o in walk(bundle) if "kind" in o and "target" in o]
extra_ops = ["add_tribe", "grant_attack_ability", "grant_ignores_ward"]
extra_expr = ["controller_leader_damaged_this_turn", "controller_health", "opponent_health",
              "controller_deck_count", "source_emblem_countdown"]
op_names = sorted({x["kind"] for x in all_ops} - set(extra_ops)) + extra_ops
target_names = sorted({x["target"] for x in all_ops})
expr_names = sorted(({x["type"] for x in walk(bundle) if "type" in x} | {"and", "or"}) - set(extra_expr)) + extra_expr
if "leader_damaged" not in events:
    events.append("leader_damaged")
assert 0 < len(cards) < 4096
symbols = []


def enum(prefix, seq, ty="u8"):
    values = {key: i for i, key in enumerate(seq, 1)}
    assert len(values) == len(seq)
    symbols.extend(f"priv const {prefix}_{name.upper()}: {ty} = {i}" for name, i in values.items())
    signature["symbols"][prefix] = values
    return values


opcodes = enum("OP", op_names)
targets = enum("T", target_names)
exprs = enum("X", expr_names)
event_ids = enum("EV", events)
trigger_ids = enum("TR", triggers)
scope = enum("WHEN", ["owner_turn", "opponent_turn", "any_turn"])
relation = enum("REL", ["self", "other", "any"])
escope = enum("WHO", ["owner_event", "opponent_event", "any_event"])
zones = enum("ZONE", ["board", "hand", "leader_area"])
extreme = enum("PICK", ["highest_attack","highest_health","lowest_health","lowest_cost","leftmost","highest_cost"])
duration = enum("DUR", ["until_end_of_turn","until_end_of_opponent_turn"])
modes_by_type = enum("MODE", ["enhance","accelerate","crystallize"])
price_modes = enum("COST", ["add","subtract","set","halve_round_up"])
comparison = enum("CMP", ["lt", "le", "eq", "ne", "ge", "gt"])
op_compare = dict(zip(("<", "<=", "==", "!=", ">=", ">"), comparison.values()))
stacking = enum("STACK", ["allow", "replace", "ignore"])
card_kinds = enum("CARD", ["follower", "spell", "amulet"])
fkeys = ("requires_target", "requires_full_target_count", "exclude_source", "exclude_attack_target",
         "bind_successful_targets", "simultaneous_with_next", "distinct_card_names",
         "highest_base_cost_only", "include_leader", "set_attack", "set_health",
         "graveyard_follower_only", "allow_duplicate_targets")
pkeys = ("cannot_attack", "cannot_be_played", "cannot_be_destroyed_by_effects",
         "ignores_ward", "forces_enemy_ability_target", "banish_on_leave", "spellboost_cost_reduction",
         "incoming_damage_replacement")
for prefix, fields in (("F", fkeys), ("PASS", pkeys)):
    signature["flags"][prefix] = dict(zip(fields, (1<<i for i in range(len(fields)))))
    for i, key in enumerate(fields):
        symbols.append(f"priv const {prefix}_{key.upper()}: u16 = {1<<i}")


def bitset(keywords):
    return sum({1<<bits[k] for k in keywords if k in bits})


def bind(key):
    return bindings.setdefault(key, len(bindings)+1) if key else 0


def csv_bits(items):
    return sum({1<<v for v in items})


def packed(card):
    cid = card["card_id"]
    passive = passives.get(cid, ())
    excluded = bitset(o["keyword"] for o in passive if o["kind"]=="non_intrinsic_keyword")
    mask = (bitset(card["keywords"]) & 511) & ~excluded
    hp, atk = card["life"] or 0, card["attack"] or 0
    assert all(0 <= x < 128 for x in (hp, atk, card["cost"]))
    return ((cid<<32) | (1<<31) | (int(card["card_type"]=="法术")<<30) | (mask<<21) |
            (atk<<14) | (hp<<7) | card["cost"])


def tri(f, key):
    return 0 if f.get(key) is None else (2 if f[key] else 1)


@dataclass
class Table:
    name: str
    symbol: str
    layout: str
    rows: list = field(default_factory=lambda: [{}])
    cache: dict = field(default_factory=dict)

    def add(self, **kw):
        key = tuple(sorted(kw.items()))
        if key not in self.cache:
            self.cache[key] = len(self.rows)
            self.rows.append(kw)
        return self.cache[key]

    def generate(self):
        fields = dict(entry.split(":") for entry in self.layout.split())
        yield "@derive(Copy)"
        yield f"priv struct {self.name} {{"
        for k, ty in fields.items():
            yield f"    {k}: {ty} = 0"
        yield "}"
        yield f"priv const {self.symbol}: [{self.name};{len(self.rows)}] = ["
        for row in self.rows:
            args = []
            for key, v in row.items():
                ty = fields[key]
                limit = 1 << (int(ty[1:]) - (ty[0] == "i"))
                if not isinstance(v, int) or not (-limit if ty.startswith("i") else 0) <= v < limit:
                    raise ValueError((self.name, key, ty, v))
                if v:
                    args.append(f"{key}:{int(v)}")
            yield "    "+self.name+" { "+", ".join(args)+" },"
        yield "]"
        yield ""


filters = Table("Filter", "FILTERS", """
    category:u8 leader:u8 tribe:u8 except_tribe:u8 card:u16 name:u16 lower:u8 upper:u8
    keyword:u16 evolved:u8 promoted:u8 injured:u8 attacked:u8 costs:u16 life_min:u8 life_max:u8
    omitted:u16 base_cost:u8 enhanced:u8 reduced:u8 changed:u8 banished:u8 current:u16 allowed:u16
""")
expressions = Table("Expr", "EXPRESSIONS", """
    kind:u8 op:u8 key:u8 category:u8 value:i16 left:u16 right:u16 filter:u16 keyword:u16
""")
instructions = Table("Instruction", "PROGRAM", """
    kind:u8 target:u8 flags:u16 amount:i8 extra:i8 amount_expr:u16 extra_expr:u16 count_expr:u16
    condition:u16 filter:u16 card:u16 keyword:u16 body:u16 alt:u16 first:u16 size:u8 choose:u8
    key:u8 other_key:u8 condition_key:u8 count:u8 pick:u8 duration:u8 mode:u8 timing:u8 emblem:u8
    faith:u8 variant:u8 cost_expr:u16 more:u8
""")
branches = Table("Branch", "BRANCHES", "body:u16 condition:u16 label:u16")
traces = Table("Reactions", "REACTIONS", """
    event:u8 owner:u8 turn:u8 zone:u8 relation:u8 once:u8 period:u8 limit:u8
    filter:u16 condition:u16 body:u16 more:u8
""")
texts = Table("CardText", "TEXTS", " ".join(f"p_{k}:u16" for k in triggers))
cards_meta = Table("CardInfo", "BOOK", """
    packed:u64 original:u16 name:u16 traits:u16 category:u8 leader:u8 tribe:u8 countdown:u8 activation:u8
    capacity:u8 collectible:u8 effects:u16 reactions:u16 modes:u16 fusion:u8 faith:u8 burst:u16 invocation:u8
""")
forms = Table("PlayForm", "FORMS", """
    kind:u8 cost:u8 countdown:u8 replace:u8 body:u16 more:u8
""")
leaders = Table("EmblemInfo", "EMBLEMS", """
    source:u32 countdown:u8 stacking:u8 passive:u8 reactions:u16 gain:u16 expire:u16 death:u16
""")
faith_table = Table("FaithInfo", "FAITHS", "source:u16 initial:u8 kind:u8 amount:u8 filter:u16")
burst_table = Table("BurstInfo", "BURSTS", "kind:u8 replace:u8 replace_lower:u8 body:u16 more:u8")
fusion_table = Table("FusionInfo", "FUSIONS", "filter:u16 first:u8 size:u8")
transform_table = Table("FusionTransform", "TRANSFORMS", """
    card:u16 min_count:u8 max_count:u8 min_cost:u8 max_cost:u8 distinct:u8 filter:u16 every:u8 preserve:u8
""")
invoke_table = Table("Invocation", "INVOCATIONS", "phase:u8 condition:u16")
tables = (filters, expressions, instructions, branches, traces, texts, cards_meta, forms, leaders,
          faith_table, burst_table, fusion_table, transform_table, invoke_table)
programs = {}
counts = Counter()


def plus(x):
    return 0 if x is None else x+1


def criteria(f):
    if not f:
        return 0
    allowed = f.get("card_ids") or []
    omitted = f.get("exclude_card_ids") or []
    assert not allowed or allowed == [90073120,90073130]
    assert len(omitted) <= 1
    kw = f.get("keyword")
    if kw:
        assert kw in bits
    cls = f.get("class_id")
    if f.get("class_name"):
        assert cls is None or classes[f["class_name"]] == cls
        cls = classes[f["class_name"]]
    tribe = f.get("tribe_id") or tribes.get(f.get("tribe_name"),0)
    assert not f.get("tribe_name") or tribe == tribes[f["tribe_name"]]
    return filters.add(category=types[f.get("card_type")], leader=plus(cls), tribe=tribe,
        except_tribe=tribes.get(f.get("exclude_tribe_name"),0), card=tokens.get(f.get("card_id"),0),
        name=names.get(f.get("card_name"),0), lower=f.get("cost_min") or 0,
        upper=plus(f.get("cost_max")), keyword=bitset([kw]), evolved=tri(f,"evolved"),
        promoted=tri(f,"super_evolved"), injured=tri(f,"damaged"), attacked=tri(f,"attacked_this_turn"),
        costs=csv_bits(f.get("costs",[])), life_min=f.get("life_min") or 0, life_max=plus(f.get("life_max")),
        omitted=tokens[omitted[0]] if omitted else 0, base_cost=int(bool(f.get("base_cost"))),
        enhanced=tri(f,"enhanced"), reduced=tri(f,"health_decreased"), changed=tri(f,"cost_changed"),
        banished=int(f.get("leave_cause")=="banish"), current=csv_bits(f.get("current_costs",[])),
        allowed=int(bool(allowed)))


def expr(e):
    if not e:
        return 0
    kind = e["type"]
    values = e.get("values") or e.get("conditions") or []
    if kind=="any":
        return group(values,"or")
    if kind == "compare" and e.get("operator") not in op_compare:
        raise ValueError("unknown comparison operator")
    if kind == "negate" and len(values) != 1:
        raise ValueError("negate requires exactly one operand")
    if len(values)>2:
        raise ValueError("unexpected expression arity")
    left = expr(e.get("left") or (values[0] if values else None))
    right = expr(e.get("right") or (values[1] if len(values)==2 else None))
    return expressions.add(kind=exprs[kind], value=e.get("value") or 0, left=left, right=right,
        op=op_compare.get(e.get("operator"),0), filter=criteria(e.get("board_filter") or e.get("card_filter")),
        key=bind(e.get("binding_key")), keyword=bitset([e.get("keyword")]), category=types[e.get("card_type")])


def group(seq, kind="and"):
    at = 0
    for clause in reversed(seq):
        value = expr(clause)
        at = expressions.add(kind=exprs[kind], left=value, right=at) if at else value
    return at


sequences = [0]


def values(xs):
    at = len(sequences)
    sequences.extend(xs)
    return at


def operation(o):
    counts[o["kind"]] += 1
    assert o.get("emblem_remove_mode","first") == "first" and o.get("shuffle",True)
    assert o.get("restriction") in (None, "cannot_attack", "cannot_attack_unless_overflow")
    assert not any(o.get(k) is not None for k in ("graveyard_cost_max","graveyard_cost_min","graveyard_card_type"))
    timing_keys = ("turn_end_ability_timing","turn_end_destroy_timing","turn_end_banish_timing")
    timing = next((scope[o[k]] for k in timing_keys if o.get(k)),0)
    subjects = [o[k] for k in ("hand_filter","deck_filter","history_filter","board_filter") if o.get(k)]
    assert len(subjects)<=1
    children = [o[k] for k in ("earth_rite_operations","faith_operations","granted_operations",
                "necromancy_operations","optional_operations","repeat_operations","then_operations") if o.get(k)]
    assert len(children)<=1
    body = program(children[0]) if children else 0
    alt = program(o.get("else_operations",[]))
    seq = o.get("choose_one_options") or o.get("random_choice_options") or []
    choices = []
    for option in seq:
        label = len(options)+1
        options.append((option["option_id"],option["label"]))
        choices.append(dict(body=program(option["operations"]),condition=group(option["conditions"]),label=label))
    for distribution in o.get("random_distribution_operations", []):
        choices.append(dict(body=program(distribution)))
    first = len(branches.rows) if choices else 0
    size = len(choices)
    branches.rows.extend(choices)
    variant = int(o.get("restriction")=="cannot_attack_unless_overflow")
    if o.get("summon_mode_id"):
        assert o["kind"] == "summon" and o["summon_mode_id"] == "crystallize_2"
        assert any(m["mode_id"] == o["summon_mode_id"] for m in modes[o["card_id"]])
        variant=1
    if o.get("card_ids"):
        assert not first
        first=values(tokens[c] for c in o["card_ids"])
        size=len(o["card_ids"])
    if o.get("keywords"):
        assert not first
        first=values(1<<bits[k] for k in o["keywords"])
        size=len(o["keywords"])
    if o.get("random_choice_history_key"):
        variant=["slaus_negative_wheel","slaus_positive_wheel"].index(o["random_choice_history_key"])+1
    if o.get("faith_ability_id"):
        variant=["sasanid_evolve_leader_damage","yidmetra_enhance_allied_buff"].index(o["faith_ability_id"])+1
        assert o["faith_stacking"]=="allow"
        assert o["faith_trigger"]==["follower_evolved","card_enhanced"][variant-1]
    if o.get("leader_damage_mode")=="set_zero_if_positive" or o.get("empty_deck_outcome")=="victory":
        variant=1
    return dict(kind=opcodes[o["kind"]], target=targets[o["target"]],
        flags=sum((1<<i) for i,k in enumerate(fkeys) if o.get(k)),
        amount=o.get("amount",0), extra=o.get("secondary_amount",0),
        amount_expr=expr(o.get("amount_expr")), extra_expr=expr(o.get("secondary_expr")),
        count_expr=expr(o.get("target_count_expr")), condition=group(o.get("conditions",[])),
        filter=criteria(subjects[0] if subjects else None), card=tokens[o["card_id"]] if o.get("card_id") else 0,
        keyword=bitset([o.get("keyword")]), body=body, alt=alt, first=first, size=size,
        choose=o.get("choose_count",1), key=bind(o.get("target_key")), other_key=bind(o.get("exclude_target_key")),
        condition_key=bind(o.get("condition_target_key")), count=o.get("target_count",1),
        pick=extreme.get(o.get("candidate_extreme"),0), duration=duration.get(o.get("duration"),0),
        mode=price_modes.get(o.get("mode"),0), timing=timing,
        emblem=emblem_ids[o["emblem_id"]] if o.get("emblem_id") else 0,
        faith=faith_ids[o["faith_id"]] if o.get("faith_id") else 0, variant=variant,
        cost_expr=expr(o.get("deck_filter_cost_expr")))


def program(ops):
    if not ops:
        return 0
    key = json.dumps(ops, ensure_ascii=False, sort_keys=True, separators=(",",":"))
    if key in programs:
        return programs[key]
    code = [operation(o) for o in ops]
    at = len(instructions.rows)
    for i, row in enumerate(code):
        if ops[i].get("optional_prompt"):
            confirmations[at+i] = ops[i]["optional_prompt"]
        row["more"] = int(i+1 < len(code))
        instructions.rows.append(row)
    programs[key]=at
    return at


def reactions(items):
    if not items:
        return 0
    start = len(traces.rows)
    for i, entry in enumerate(items):
        key=entry.get("event") or entry.get("trigger")
        name={"turn_start":"turn_started","turn_end":"turn_ended"}.get(key,key)
        turn_window=key in ("turn_start","turn_end")
        traces.rows.append(dict(event=event_ids[name], owner=escope[entry["event_scope"] or ("any_event" if turn_window else "owner_event")],
            turn=scope[entry["turn_scope"] or ("owner_turn" if turn_window else "any_turn")], zone=zones.get(entry.get("zone"),0),
            relation=relation.get(entry.get("source_relation"),0), once=entry["once_per_turn"],
            period=entry.get("activation_period") or 0, limit=entry.get("max_activations") or 0,
            filter=criteria(entry["event_filter"]), condition=group(entry["conditions"]),
            body=program(entry["operations"]), more=i+1<len(items)))
    return start


def card_rows():
    for cid,c in cards.items():
        base = dict(rules[cid])
        entries = {"p_"+k:program(seq) for k,seq in base.items() if seq}
        play = base.get("play") or base.get("fanfare",[])
        special = modes.get(cid,())
        first = len(forms.rows) if special else 0
        for i,m in enumerate(special):
            assert not m["conditions"]
            replace = m["replace_base_operations"]
            ops=m["operations"]
            if m["mode_type"]=="enhance" and not replace:
                ops = play+ops
            mode_labels.append([m["mode_id"], m["mode_type"], m["cost"]])
            forms.rows.append(dict(kind=modes_by_type[m["mode_type"]],cost=m["cost"],
                countdown=plus(m["countdown"]),replace=replace,body=program(ops),more=i+1<len(special)))
        bs = bursts.get(cid,())
        burst = len(burst_table.rows) if bs else 0
        for i,row in enumerate(bs):
            burst_table.rows.append(dict(kind=1+int(row["kind"]=="super_skybound_art"),
                replace=row["replace_base_operations"], replace_lower=row["replace_lower_bursts"],
                body=program(row["operations"]), more=i+1<len(bs)))
        fusion=0
        if cid in fusions:
            f=fusions[cid]
            assert f["min_materials"]==1 and not f["max_materials"]
            forms_list=f["transform_results"]
            fusion=fusion_table.add(filter=criteria(f["material_filter"]),
                 first=len(transform_table.rows) if forms_list else 0,size=len(forms_list))
            for row in forms_list:
                transform_table.rows.append(dict(card=tokens[row["card_id"]],
                   min_count=row["min_total_materials"] or 0,max_count=plus(row["max_total_materials"]),
                   min_cost=row["min_total_material_cost"] or 0,max_cost=plus(row["max_total_material_cost"]),
                   distinct=row["min_distinct_material_cards"] or 0,filter=criteria(row["material_filter"]),
                   every=row["material_match"]=="all",preserve=row["preserve_fused_materials"]))
        inv=0
        if cid in invocations:
            invocation=invocations[cid]
            inv=invoke_table.add(phase=trigger_ids[invocation["trigger"]],condition=group(invocation["conditions"]))
        traits, capacity=0,1
        for o in passives.get(cid,[]):
            if o["kind"]=="attacks_per_turn":
                capacity=o["amount"]
            elif o["kind"]!="non_intrinsic_keyword":
                traits |= 1 << pkeys.index(o["kind"])
                if o["kind"]=="incoming_damage_replacement":
                    assert o["threshold"]==4 and o["amount"]==3
        cards_meta.rows.append(dict(packed=packed(c),original=(bitset(c["keywords"]) & 511) | (bitset(c["abilities"]) & ~511), name=names[c["name"]],
             traits=traits,category=types[c["card_type"]],leader=c["class_id"],tribe=c["tribe_id"],
             countdown=plus(countdowns.get(cid)),activation=plus(activations.get(cid,{}).get("cost")),
             capacity=capacity,collectible=c["is_collectible"],effects=texts.add(**entries) if entries else 0,
             reactions=reactions(listeners.get(cid,[])),modes=first,fusion=fusion,
             faith=faith_ids[faiths[cid]["faith_id"]] if cid in faiths else 0,burst=burst,invocation=inv))
        assert len(cards_meta.rows)-1==tokens[cid]
    for key in sorted(emblems, key=lambda k: (k.startswith("winterfest_"), k)):
        e=emblems[key]
        repeated=(not e["last_words"] and len(e["triggers"])==1 and e["triggers"][0]["trigger"]=="turn_start"
                  and e["triggers"][0]["operations"]==e["on_expire"])
        leaders.rows.append(dict(source=e["source_card_id"], countdown=plus(e["countdown"]),
            stacking=stacking[e["stacking"]],passive=bool(e["passives"]),reactions=reactions(e["triggers"]),
            gain=program(e["on_gain"]),expire=0 if repeated else program(e["on_expire"]),death=program(e["last_words"])))
    for cid, f in faiths.items():
        r, = f["triggers"]
        faith_table.rows.append(dict(source=tokens[cid],initial=f["initial_value"],
            kind=event_ids[r["trigger"]] if r["trigger"]!="card_enhanced" else event_ids["card_played"],
            amount=r["amount"],filter=criteria(r["event_filter"])))


def index_code():
    # Sparse card IDs share a decimal structure. Displace whole groups once
    # while building the bundle, leaving two tiny tables and a full ID check
    # in the hot path. Token zero always maps to the inert definition.
    groups = [[] for _ in range(256)]
    for cid, tok in tokens.items():
        key = cid * 0x98A5C6FA9C233E00
        groups[(key >> 45) & 255].append(((key >> 53) & 2047, tok))
    positions = [0] * 2048
    shifts = [0] * 256
    for group, entries in sorted(enumerate(groups), key=lambda g: -len(g[1])):
        if len({x for x, _ in entries}) != len(entries):
            raise ValueError(f"duplicate ID offsets in card group {group}")
        for delta in range(2048):
            if all(not positions[(x+delta)&2047] for x, _ in entries):
                shifts[group] = delta
                for x, tok in entries:
                    positions[(x+delta)&2047] = tok
                break
        else:
            raise ValueError("card index has no valid displacement")
    for name, seq in (("BOOK_SHIFT", shifts), ("BOOK_SLOT", positions)):
        yield f"priv const {name}: [u16;{len(seq)}] = [" + ",".join(map(str,seq)) + "]"
    yield ""
    yield "@overflow(wrap)"
    yield "priv fn book_index(id:u64) ->u64 {"
    yield "    if id==0 { return 0 }"
    yield "    let h=id*0x98a5c6fa9c233e00"
    yield "    let shift=BOOK_SHIFT[(h>>45)&255].to_u64()"
    yield "    let index=BOOK_SLOT[((h>>53)+shift)&2047].to_u64()"
    yield "    if BOOK[index].packed>>32==id { index } else { 0 }"
    yield "}"
    yield ""


def generate():
    card_rows()
    # Rule-only fixture ids have programs but never receive a card token or
    # admission into either deck format.
    fixtures = {}
    for cid, triggers_map in rules.items():
        if cid in cards:
            continue
        entries = {"p_"+key:program(seq) for key,seq in triggers_map.items() if seq}
        if entries:
            fixtures[cid] = texts.add(**entries)
    import os
    if os.environ.get("SWB_TEST_PROGRAMS") == "1":
        from test_programs import add_test_programs
        add_test_programs(rules,leaders,traces,program,event_ids,escope,scope,emblem_ids,symbols,tokens)
    lines = ["// Generated by tools/bytecode.py. See bytecode.json for symbol names.",
             "namespace swb", "", *symbols, ""]
    for table in tables:
        lines.extend(table.generate())
    lines += [f"priv const VALUES: [u16;{len(sequences)}] = ["+",".join(map(str,sequences))+"]", ""]
    lines.extend(index_code())
    lines += ["priv fn entrypoint(id:u64,kind:u8) -> u64 {",
              "    let row=if id>=999000 && id<=999999 {", "        match id {"]
    lines.extend(f"            {cid} => {t}," for cid,t in fixtures.items())
    lines += ["            _ => 0", "        }", "    } else { BOOK[book_index(id)].effects.to_u64() }",
              "    let text=TEXTS[row]", "    match kind {"]
    lines.extend(f"        TR_{name.upper()} => text.p_{name}.to_u64()," for name in triggers)
    lines += ["        _ => 0", "    }", "}", ""]
    lines += ['@export("swb_bundle_id")', "pub fn bundle_id(i:u64) -> u64 {", "    match i {"]
    lines += [f"        {i} => 0x{DIGEST[16*i:16*i+16]}," for i in range(4)]
    lines += ["        _ => 0", "    }", "}", ""]
    OUTPUT.mkdir(exist_ok=True, parents=True)
    (OUTPUT/"bytecode.blood").write_text("\n".join(lines),encoding="utf8",newline="\n")
    signature.update(play_forms=mode_labels,confirmations=confirmations)
    signature.update(source=DIGEST,bindings=bindings,options=options,emblems=emblem_ids,faith=faith_ids,
                     instructions=counts, tables={t.symbol:len(t.rows)-1 for t in tables})
    (OUTPUT/"bytecode.json").write_text(json.dumps(signature,ensure_ascii=False,indent=2)+"\n",encoding="utf8",newline="\n")
    print(signature["tables"])


if __name__ == "__main__":
    generate()
