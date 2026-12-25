"""Generate native snapshot types from the public Rust wire declarations.

The generated file is linked directly into the Blood library. No Rust
binary or Python interpreter participates in reading or projecting a match.
"""
import argparse
import json
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
RUST = ROOT.parent / "swb-core/src"
SCHEMA = RUST / "search/live"
SOURCES = [
    RUST / "projection.rs", RUST / "state/hand.rs", RUST / "types/queries.rs",
    SCHEMA / "history.rs", SCHEMA / "known.rs", SCHEMA / "copies.rs", SCHEMA / "schema.rs",
    RUST / "search/scenario.rs"
]
WIRE_TYPES = {
    "usize": "u64", "String": "str", "LeaderDamageMode": "str", "CostChangeMode": "str",
    "ListenerZone": "str", "CardOrigin": "str", "DeathCause": "str", "EntryCause": "str",
    "LiveChoices": "Vec<std.json.Value>", "DeckChange": "std.json.Value", "HandLink": "std.json.Value",
    "LiveGraveCause": "str", "EmptyDeckOutcome": "str", "Trigger": "str", "Rt": "str",
    "AttackRestriction": "str", "TurnEndDestroyTiming": "str", "DeckFilter": "LiveDeckFilter",
    "(i64, i64)": "Vec<i64>", "(usize, i64)": "Vec<i64>", "(bool, i64)": "std.json.Value",
    "[usize; 2]": "Vec<u64>", "UnitSpec": "ProbeUnit", "SideSpec": "ProbeSide", "ScenarioSpec": "ProbeSpec",
    "Str": "str",
}
MODIFIERS = {"LiveCost": "Cost", "LiveStats": "Stats", "LiveLeaderDamage": "Leader",
             "Rt": "Keyword", "AttackRestriction": "Restriction", "i64": "Capacity"}
COPY_PRIMITIVES = {"i64", "u64", "i32", "u32", "i16", "u16", "i8", "u8", "bool", "f32", "f64"}
RECORD = re.compile(r"^(?:pub )?struct (\w+) \{\n(.*?)^\}", re.M | re.S)
FIELD = re.compile(r"^    (?:pub )?(\w+): ([^\n]+),$")
SKIP = re.compile(r'skip_serializing_if = "([^"]+)"')


def translate(ty):
    if ty in WIRE_TYPES:
        return WIRE_TYPES[ty]
    if "<" in ty:
        name, inner = ty[:-1].split("<", 1)
        if name == "LiveModifier":
            return "Wire" + MODIFIERS[inner]
        if name not in ("Vec", "Option"):
            raise ValueError(ty)
        return f"{name}<{translate(inner)}>"
    return ty


def defaults(ty, attributes, name):
    if 'default = "twenty"' in attributes:
        return "20"
    if 'default = "yes"' in attributes:
        return "true"
    if 'default = "eight"' in attributes:
        return "8"
    if ty.startswith("Option<"):
        return ".None"
    if "default" not in attributes and name not in ("HandUncertainty", "DeckFilter"):
        return None
    if ty.startswith("Vec<"):
        return "[]"
    if ty == "bool":
        return "false"
    if ty == "str":
        return '""'
    if ty in ("i64", "u64", "u32", "u16", "u8"):
        return "0"
    raise ValueError((ty, attributes))


def collect():
    records = {}
    for file in SOURCES:
        for name, body in RECORD.findall(file.read_text(encoding="utf8")):
            if not (name.startswith("Live") or name in ("HandUncertainty", "DeckFilter", "UnitSpec", "SideSpec", "ScenarioSpec")):
                continue
            fields = {}
            attrs = ""
            for line in body.splitlines():
                if line.strip().startswith("#[serde("):
                    attrs += line
                    continue
                m = FIELD.fullmatch(line)
                if not m:
                    continue
                field, ty = m.groups()
                skip = SKIP.search(attrs)
                ty = translate(ty)
                fields[field] = ty, defaults(ty, attrs, name), skip[1] if skip else None
                attrs = ""
            if not fields:
                raise ValueError(name)
            records[translate(name)] = fields
    for ty, label in MODIFIERS.items():
        records["Wire" + label] = {"value": (translate(ty), None, None), "duration": ("str", None, None),
                                    "expires_for_player": ("Option<i64>", ".None", None)}
    # Serde uses an internally tagged enum. Decode to a union of both
    # layouts and let the native reader require the fields for the kind.
    common = dict(records["LiveUnit"], **records["LiveAmulet"])
    for name in ("atk", "hp"):
        common[name] = ("i64", "-9223372036854775807", None)
    common["earth_sigil_count"] = ("Option<i64>", ".None", None)
    records["LiveBoard"] = {"kind": ("str", None, None), **common}
    return records


def is_copy_type(ty, copy_structs):
    if ty in COPY_PRIMITIVES or ty in copy_structs:
        return True
    if ty.startswith("Option<") and ty.endswith(">"):
        return is_copy_type(ty[7:-1], copy_structs)
    return False


def compute_copy_structs(records):
    copy_structs = set()
    changed = True
    while changed:
        changed = False
        for name, fields in records.items():
            if name in ("LiveUnit", "LiveAmulet") or name in copy_structs:
                continue
            if all(is_copy_type(ty, copy_structs) for ty, _, _ in fields.values()):
                copy_structs.add(name)
                changed = True
    return copy_structs


def field_lines(dst, obj, ty, indent, records):
    if ty in records:
        dst.append(indent + f"emit_{ty}({obj},mut out)")
    elif ty.startswith("Option<") and "Live" in ty:
        dst.append(indent + f"if {obj} is .Some(item) {{")
        field_lines(dst, "item", ty[7:-1], indent+"    ", records)
        dst.append(indent + '} else { out.push("null") }')
    elif ty.startswith("Vec<") and any(s in ty for s in ("Live", "Wire", "HandUncertainty")):
        dst.append(indent + 'out.push("[")')
        dst.append(indent + f"for i in 0..{obj}.len() {{")
        dst.append(indent + '    if i!=0 { out.push(",") }')
        field_lines(dst, obj+"[i]", ty[4:-1], indent+"    ", records)
        dst.extend([indent + "}", indent + 'out.push("]")'])
    else:
        dst.append(indent + f"out.push(std.json.encode({obj}))")


def wire_fields(dst, record, records, pad):
    for name, (ty, _, skip) in record.items():
        field = "r." + name
        condition = {
            None: None, "is_false": field, "is_zero": field+"!=0", "is_zero_u32": field+"!=0", "is_initial": field+"!=0",
            "Option::is_none": field+" is .Some(_)", "Vec::is_empty": "!"+field+".is_empty()",
        }[skip]
        if condition:
            dst.append(pad + f"if {condition} {{")
        inside = pad + ("    " if condition else "")
        dst.append(inside + f'wire_key(mut out,mut first,"{name}")')
        field_lines(dst, field, ty, inside, records)
        if condition:
            dst.append(pad + "}")


def identifiers():
    """Preserve the original order of the first 982 printed definitions."""
    sys.path.insert(0, str(ROOT / "tools"))
    from expansion import apply
    base = json.loads((RUST.parent / "data/bundle.json").read_bytes())
    extended = base if any(k.startswith("winterfest_") for k, _ in base["emblem_defs"]) else apply(base)
    names = [k for k, _ in extended["emblem_defs"]]
    faiths = [r["faith_id"] for _, r in base["faith_defs"]]
    timing = (RUST / "types/timing.rs").read_text(encoding="utf8")
    triggers = re.findall(r'\w+ = "([^"]+)"', timing.split("str_enum!(Trigger {")[1].split("});")[0])
    keys = {"crest": sorted(names, key=lambda k: (k.startswith("winterfest_"), k)),
            "faith": sorted(faiths), "trigger": triggers}
    for kind, values in keys.items():
        yield f"priv fn live_{kind}_name(i:u64) ->str {{"
        yield "    match i {"
        for i, label in enumerate(values, 1):
            yield f'        {i} => "{label}",'
        yield '        _ => ""'
        yield '    }'
        yield '}'
        yield ''
    tribes = sorted({(c["tribe_id"], c["tribe_name"]) for c in extended["cards"] if c["tribe_id"]})
    yield "priv fn live_tribe_name(i:u64) ->str {"
    yield "    match i {"
    for tid, tname in tribes:
        yield f'        {tid} => "{tname}",'
    yield '        _ => ""'
    yield '    }'
    yield '}'
    yield ''
    yield "priv fn live_tribe_id(name:str) ->u8 {"
    for idx, (tid, tname) in enumerate(tribes):
        kw = "if" if idx == 0 else "else if"
        yield f'    {kw} name=="{tname}" {{ {tid} }}'
    yield "    else { 0 }"
    yield "}"
    yield ""
    cards = {c["card_id"]: c for c in base["cards"]}
    yield "priv fn live_filler(cls:u64) ->u64 {"
    yield "    match cls {"
    for cls in range(8):
        ids = [k for k in base["vanilla_card_ids"] if cards[k]["class_id"] in (0, cls) and cards[k]["card_type"] == "随从"]
        yield f'        {cls} => {min(ids, key=lambda k: (cards[k]["class_id"] != cls, k))},'
    yield '        _ => 0'
    yield '    }'
    yield '}'


def generate():
    records = collect()
    copy_structs = compute_copy_structs(records)
    dst = ["// Generated by tools/live_schema.py from the public snapshot schema.",
           "namespace swb", "", "priv fn wire_key(mut out:str,mut first:bool,key:str) {",
           '    if !first { out.push(",") }', "    first=false",
           '    out.push("\\"")', "    out.push(key)", '    out.push("\\":")', "}", ""]
    for name, record in records.items():
        if name in ("LiveUnit", "LiveAmulet"):
            continue
        derive = "@derive(Copy, std.Json)" if name in copy_structs else "@derive(std.Json)"
        if name == "HandUncertainty":
            derive = "@repr(C) " + derive
        dst.extend([derive, f"priv struct {name} {{"])
        for field, (ty, default, _) in record.items():
            dst.append(f"    {field}:{ty}" + ("="+default if default else ""))
        dst.extend(["}", ""])
        if name.startswith("Probe"):
            continue
        dst.extend([f"priv fn emit_{name}(r:{name},mut out:str) {{", '    out.push("{")', "    let first=true"])
        if name == "LiveBoard":
            wire_fields(dst, {"kind": record["kind"]}, records, "    ")
            dst.append('    if r.kind=="amulet" {')
            wire_fields(dst, records["LiveAmulet"], records, "        ")
            dst.append("    } else {")
            wire_fields(dst, records["LiveUnit"], records, "        ")
            dst.append("    }")
        else:
            wire_fields(dst, record, records, "    ")
        dst.extend(['    out.push("}")', "}", ""])
    dst.extend(identifiers())
    return "\n".join(dst)+"\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--dest", type=Path, default=ROOT)
    output = parser.parse_args().dest
    (output / "live_schema.blood").write_text(generate(), encoding="utf8", newline="\n")
