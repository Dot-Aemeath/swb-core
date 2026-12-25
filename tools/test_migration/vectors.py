"""Compile packed, self-contained decision traces for the BLOOD rule tests.

Each test starts from Rust's PRE-action state. Every subsequent state and event
comes from BLOOD. Capture records are only used for assertions until the next
independent scenario. A suspended decision must have a replayable predecessor.
"""
from __future__ import annotations

from collections import Counter
import base64
import zlib
import struct
from dataclasses import dataclass
from pathlib import Path
import argparse
import itertools
import json
import random
import re
import sys

from capture import HERE, ROOT, REF, SUITES

sys.path.insert(0, str(ROOT / "python"))
from event_tape import KINDS, decode

BUNDLE = json.loads((REF / "data/bundle.json").read_bytes())
META = json.loads((ROOT / "bytecode.json").read_bytes())
CARDS = {c["card_id"]: c for c in BUNDLE["cards"]}
CASES = json.loads((ROOT / "oracle/reference_cases.json").read_bytes())["cases"]
CAUSE = {"spell":1, "spell_play":1, "spell_resolved":1, "combat":2, "zero_health":3,
         "effect_destroy":4,"countdown_expired":5,"earth_sigil_depleted":6,
         "discard":7,"discarded":7,"overdraw":8,"hand_full":9,"effect":10}
KIND = {"board":1, "hand":2, "mode":3,"confirm":4,"graveyard":5,"fusion":6}
EVENTS = dict(re.findall(r"priv const EV_(\w+): u8 = (\d+)", (ROOT/"bytecode.blood").read_text()))
GRANTS = (
    [["draw","own_leader",1,0,None]],
    [["damage_leader","enemy_leader",2,0,None]],
    [["damage_leader","own_leader",1,0,None],["damage_unit","self",2,0,None]],
)
SETUP_FIELDS = "class hp max_hp mana maximum ep sep turns evolved_count played attacks destroyed rally face_count previous_face uses barrier shadows".split()
FLAGS = "bonus pending evolved super_used".split()
SEEDS = {}


def register_seed(seed):
    mt = random.Random(seed)
    for twists in range(3):
        block = mt.getstate()[1][:-1]
        SEEDS[block[:3]] = (seed, twists, block)
        for _ in range(624):
            mt.getrandbits(32)


def init_seeds():
    for seed in itertools.chain(range(1024),(1997, 2020, 2023, 2024, 2025, 2026, 202604, 20260411, 20251216, 90210, 10001)):
        register_seed(seed)


def event_words(row):
    kind=row["kind"]
    i=KINDS.index(kind)
    target = row.get("target_card_id",0)
    value = row.get("amount",0)
    arg = row.get("requested_amount",0)
    cause = row.get("cause")
    cid=row.get("card_id",0)
    if i==4 and not row["card_public"]:
        i=41
    if i==5:
        arg=int(cause=="hand_full")
    if i==6:
        mode=row.get("mode")
        if not mode:
            i=7
        elif mode!="normal":
            key,n=mode.split("_")
            value=["enhance","accelerate","crystallize"].index(key)
            arg=int(n)
    if i==8 and cause!="play":
        i=9
    if i in (9,30):
        arg={None:0,"effect_summon":0,"earth_sigil_gain":1,"deck_summon":3,"summon_from_hand":4,
             "summon_from_graveyard":5,"copy_summon":6,"reanimate":7,"invocation":8,"transform":9,
             "destroyed_amulet_history":10,"hand_copy_summon":20,"exact_copy_summon":22}[cause]
    if i==18:
        arg = {"combat":0, "effect":1, "ability":2}[cause]
        if arg==1 and row.get("target_seat")==row["seat"]:
            arg=3
    if i==19:
        # The public tape contains a target but no cause for a blocked hit.
        arg = 2 if row["target_seat"]==row["seat"] else 0
    if i==20: arg=("combat","effect_destroy","zero_health").index(cause)
    if i in (21,22): arg=("ep","sep","effect").index(cause)
    if i==23: value=row["target_seat"]
    if i==29: target=row.get("result_card_id",cid)
    if i==32: arg=CAUSE[cause]
    if i==33:
        if cause in ("hand","deck","banish_from_graveyard"):
            i=39
            arg=("","hand","deck","banish_from_graveyard").index(cause)
        else:
            arg=(None,"clue_merge","earth_sigil_merge",None,"banish_on_leave","return_to_hand","return_to_deck","effect_destroy","zero_health","combat").index(cause)
    if i in (35,37): arg=int(row["card_public"])
    words=[i | row["seat"]<<8 | row["turn"]<<9 | ((value&65535)<<17) | arg<<33, cid | target<<32]
    if list(decode([2,*words],row["seq"]-1)) != [row]:
        raise NotImplementedError(("unrepresentable event", row, list(decode([2,*words],row["seq"]-1))))
    return words


def flags(obj,keys):
    return sum(int(bool(obj[k]))<<i for i,k in enumerate(keys))


def plus1(value):
    return 0 if value is None else value+1


def bits(items):
    return sum(1<<i for i in items)


def duration(mod,state):
    if mod["duration"] in ("permanent","while_source_in_play"):
        return 0
    return state["turn"]+(mod["expires_for_player"]!=state["active"])


def program(grants):
    if not grants:
        return 0
    if len(grants)>1:
        raise NotImplementedError("multiple concurrent grants")
    return GRANTS.index(grants[0])+1


def temporary(terms,state,given):
    current = state["turn"]
    masks = [0,0]
    for bit,life in terms:
        # Removing a short-lived copy must not remove a permanent grant.
        masks[duration(life,state)-current] |= bit & ~given
    return masks


def random_masks(record):
    values=dict(record.get("random",[]))
    return [bits(values.get("slaus_"+direction+"_wheel",[])) for direction in ("negative","positive")]


def buffs(mods,state):
    out=[0,0,0,0,0]
    owner=None
    for atk,hp,mod in mods:
        if mod["duration"]=="until_start_of_next_turn":
            side=mod["expires_for_player"]
            check_supported(not atk and owner in (None,side), "start-of-turn modifiers")
            out[4]+=hp
            owner=side
            continue
        pos = duration(mod,state)
        if not pos: continue
        pos -= state["turn"]
        out[pos] += atk
        out[2+pos] += hp
    return [*(v+128 for v in out),owner or 0]


def hand_baseline(row,state):
    price=CARDS[row["id"]]["cost"]
    ends=0
    for k,n,life in row.get("price",[]):
        end=duration(life,state)
        if end:
            ends=end
        elif k=="set": price=n
        elif k=="add": price+=n
        elif k=="subtract": price-=n
        elif k=="halve_round_up": price=(price+1)//2
        else: raise ValueError(k)
    return ends,price+255-CARDS[row["id"]]["cost"]


def packed_fields(cost,atk,hp):
    return (cost&127) | (hp or 0)<<7 | (atk or 0)<<14


def check_supported(condition,message):
    if not condition:
        raise NotImplementedError(message)


class Vector:
    def __init__(self):
        self.words=[]
        self.fields=[]

    def put(self,key,*values):
        for value in values:
            if value is None or not 0<=value<1<<64:
                raise ValueError((key,value))
            self.fields.append(key)
            self.words.append(int(value))

    def mask(self,mask):
        check_supported(mask is not None,"invalid decision")
        self.put("legal.low",bits(i for i in mask if i<64))
        self.put("legal.high",bits(i-64 for i in mask if i>=64))

    def rng(self,words):
        seed,twists,block = SEEDS.get(tuple(words[:3]),(None,None,None))
        if block and tuple(words[:-1])==block:
            self.put("setup.random", twists+1, seed, words[-1])
        else:
            self.put("setup.random",0,*words)

    def init(self,state):
        check_supported(state["phase"]=="main","missing choice origin")
        check_supported(not state["depth"],"preexisting program")
        self.put("setup.header",state["turn"],state["first"],state["active"],state["next"]-1)
        self.rng(state["rng"])
        for i,p in enumerate(state["players"]):
            self.init_player(p,state,i)
        self.put("setup.queue",state["queue"])
        for kind,seat,src,target,amount,cid,listeners,emblems in state["notices"]:
            stamp=max((eid for pi,eid in (emblems or [])),default=0)
            self.put("setup.notice",int(EVENTS[kind.upper()]),seat,src or 0,target or 0,amount,cid or 0,stamp)

    def init_player(self,p,state,seat):
        self.put("setup.player", *(p[k] for k in SETUP_FIELDS),flags(p,FLAGS),p["empty"]!="defeat")
        self.put("setup.paid",p["extra_at"]==state["turn"] and not p["pending"])
        self.put("setup.damage", len(p["mods"]))
        for kind,n in p["mods"]:
            self.put("setup.damage", 1 if kind=="set_zero_if_positive" else 2 if n<0 else 0,abs(n))
        self.put("setup.deck",len(p["deck"]))
        for (cid,cost,atk,hp,boost),group in itertools.groupby(p["deck"]):
            self.put("setup.deck",len(list(group)),cid,packed_fields(cost,atk,hp),boost)
        self.put("setup.hand",len(p["hand"]))
        for row in p["hand"]:
            self.put("setup.hand",row["id"],row["e"],packed_fields(row["cost"],row["atk"],row["hp"]),
                     flags(row,"generated shown immune no_last".split()),row["spells"],row["boosts"],row["bonus"],
                     row["fused"] or 0,row["given"],row["removed"],program(row["words_at_death"]),
                     *hand_baseline(row,state))
            self.put("setup.hand.listener",
                     next((n for (eid,cid,index),n in state["seen"] if eid==row["e"]),0),
                     int(any(eid==row["e"] for eid,cid,index in state["used"])))
        self.put("setup.board",len(p["board"]))
        for row in p["board"]:
            amulet=row.get("amulet",False)
            self.put("setup.board",row["id"],row["e"],row["generated"],amulet)
            if amulet:
                self.put("setup.amulet",plus1(row["countdown"]),row["earth"],row["clue"],row["entered"],
                         row["used"] or 0,int(bool(row["crystal"])))
            else:
                self.put("setup.unit",row["atk"],row["hp"],row["max"],row["capacity"],row["remaining"],
                         flags(row,"ready rush fresh evo super ambush immune no_last silenced".split()),
                         row["super_at"] or 0,row["kw"],row["given"],row["removed"],row["barrier"],row["leave_destroy"],
                         row["leave_banish"],max((duration(life,state) or 255 for name,life in row["restrictions"]),default=0),
                         row["deficit"],*temporary(row["temporary_kw"],state,row["given"]),
                         *buffs(row["mods"],state),program(row["words_at_death"]),
                         program([ops for when,ops in row["at_turn_end"]]),
                         {"owner_turn":1,"opponent_turn":2,"any_turn":3}[row["at_turn_end"][0][0]] if row["at_turn_end"] else 0,
                         *random_masks(row))
            progress = next((n for (eid,cid,index),n in state["seen"] if eid==row["e"]),0)
            used = int(any(eid==row["e"] for eid,cid,index in state["used"]))
            self.put("setup.progress",progress,used)
        self.put("setup.leaders",len(p["faiths"]),len(p["emblems"]))
        for f in p["faiths"]:
            self.put("setup.faith",f["cid"],f["e"],f["value"],f["bonus"],len(f["grants"]))
        for e in p["emblems"]:
            idx=META["emblems"][e["id"]]
            used=set(e["used"])
            used.update(index for entity,cid,index in state["used"] if entity==e["e"] and cid==e["cid"])
            self.put("setup.emblem",idx,e["cid"],e["e"],plus1(e["countdown"]),plus1(e["before"]),dict(e["progress"]).get(0,0),
                     dict(e["progress"]).get(1,0),bits(used),*random_masks(e))
        self.put("setup.materials",len(p["fusion"]))
        for cid,entity,parent,parent_card,inherited,known in p["fusion"]:
            self.put("setup.material",cid,entity,parent,parent_card,known)
        self.put("setup.grave",len(p["grave"]))
        for cid,e,cause,derived,token in p["grave"]:
            self.put("setup.grave",cid,e,CAUSE[cause],derived)
        self.put("setup.dead",len(p["dead"]))
        for cid,turn,cause,derived,token in p["dead"]:
            self.put("setup.dead",cid,turn,CAUSE[cause])
        self.put("setup.lost",len(p["lost"]))
        for cid,turn,cause,derived,token,mode,countdown in p["lost"]:
            self.put("setup.lost",cid,turn,CAUSE[cause],int(bool(mode)),plus1(countdown))
        self.put("setup.entered",len(p["entered"]))
        for cid,turn,cause in p["entered"]:
            self.put("setup.entered",cid,turn,cause=="play")
        self.put("setup.history",len(p["plays"]))
        for cid,base in p["plays"]:
            self.put("setup.history",cid,base)
        self.put("setup.banished",len(p["banished"]),*p["banished"])
        for key in ("uses_list","attackers","activated"):
            self.put("setup.history",len(p[key]),*p[key])

    def verify(self,row):
        op=row["operation"]
        self.mask(row["before"]["mask"])
        if "mask" in op:
            check_supported(row["before"]["mask"]==op["mask"],"stale decision mask")
            self.put("query.mask",113)
            return
        action=op["action"]
        check_supported(action is not None,"command outside policy")
        check_supported(0<=action<=112,"invalid action")
        self.put("action",action)
        self.put("accepted",row["ok"])
        a=row["after"]
        self.put("clock",a["turn"],a["active"],a["decision"],a["winner"] if a["winner"] is not None else 2)
        self.put("random",a["rng"][-1])
        self.mask(a["mask"])
        choice=a["pending"]
        self.put("choice",len(choice["options"]) if choice else 0)
        if choice:
            self.put("request.kind",KIND[choice["kind"]])
            self.put("request.target_count",choice["need"])
            self.put("request.selected",len(choice["selected"]))
            self.put("request.player",choice["player"])
            if choice["kind"] in ("board","hand"):
                for i,(name,entity,leader) in enumerate(choice["options"]):
                    slot=leader+9 if leader is not None else None
                    if leader is not None:
                        slot=11 if leader==choice['player'] else 10
                    else:
                        for seat,p in enumerate(a["players"]):
                            for j,t in enumerate(p[choice["kind"]]):
                                if t["e"]==entity:
                                    slot=j if choice["kind"]=="hand" else j+5*(seat^choice["player"])
                    self.put(f"request.options[{i}]",slot)
        elif a["winner"] is None:
            check_supported(not a["depth"] and not a["queue"],"unsettled reference")
        for seat,p in enumerate(a["players"]):
            self.check_player(seat,p,a)
        self.put("events",len(row["events"])*2)
        for j,event in enumerate(row["events"]):
            self.put(f"event[{j}].{event['kind']}",*event_words(event))

    def check_player(self,s,p,a):
        def check(key,*values):
            self.put(f"p{s}.{key}",*values)
        for k in SETUP_FIELDS:
            check(k,p[k])
        check("flags",flags(p,FLAGS))
        check("deck",len(p["deck"]))
        for j,(cid,cost,atk,hp,boost) in enumerate(p["deck"]):
            check(f"deck[{j}]",cid,packed_fields(cost,atk,hp),boost)
        check("hand",len(p["hand"]))
        for j,h in enumerate(p["hand"]):
            check(f"hand[{j}].id",h["id"])
            check(f"hand[{j}].stats",packed_fields(h["cost"],h["atk"],h["hp"]))
            check(f"hand[{j}].flags",flags(h,"generated shown immune no_last".split()))
            check(f"hand[{j}].spellboost",h["spells"])
            check(f"hand[{j}].burst",h["boosts"],h["bonus"])
            check(f"hand[{j}].grants",h["given"],int(h["granted"]>0))
        check("board",len(p["board"]))
        for j,b in enumerate(p["board"]):
            prefix=f"board[{j}]"
            check(prefix+".id",b["id"])
            check(prefix+".amulet",b.get("amulet",False))
            if b.get("amulet"):
                check(prefix+".counters",plus1(b["countdown"]),b["earth"],b["clue"],int(bool(b["crystal"])))
                check(prefix+".activation",b["used"]==a["turn"])
            else:
                for key in "atk hp max capacity remaining".split():
                    check(prefix+"."+key,b[key])
                check(prefix+".flags",flags(b,"ready rush fresh evo super ambush immune no_last silenced".split()))
                check(prefix+".keywords",b["kw"],b["barrier"])
                check(prefix+".grants",int(b["granted"]>0),int(b["turn_end"]>0))
        check("faiths",len(p["faiths"]))
        check("emblems",len(p["emblems"]))
        for f in p["faiths"]:
            check("faith",f["cid"],f["value"],f["bonus"],len(f["grants"]))
        for e in p["emblems"]:
            check("emblem",e["cid"],META["emblems"][e["id"]],plus1(e["countdown"]),
                  dict(e["progress"]).get(0,0),dict(e["progress"]).get(1,0))
        for key in ("grave","dead","lost","entered","banished"):
            records=p[key]
            check(key,len(records))
            if key=="banished":
                check(key+".entries",*records[-16:])
                continue
            for r in records:
                check(key+".item",r[0])
        check("plays",len(p["plays"]))
        check("play_costs",bits(set(n-1 for cid,n in p["plays"] if 1<=n<=8)))
        check("last_price",0 if not p["plays"] else p["plays"][-1][1])

    def as_text(self):
        return " ".join(str(x) for x in self.words)


def segments(file):
    """Maintain uninterrupted chains, including resumed commands and forks."""
    recent = {}
    prev=None
    path=[]
    for line in file.open():
        item=json.loads(line)
        before=item["before"]
        if before["phase"]=="mulligan":
            continue  # The live-spec builder exchanges a disposable filler deck.
        if prev!=before:
            if path:
                yield path
            path=[]
            if before["pending"]:
                for key,old in reversed(list(recent.items())):
                    if old[-1].get("after")==before:
                        path=old.copy()
                        break
                if not path:
                    raise NotImplementedError("orphaned pending choice")
        path.append(item)
        prev=item.get("after",before)
        if item.get("after",{}).get("pending"):
            recent[len(recent)]=path.copy()
    if path:
        yield path


def compile_case(file):
    result=[]
    seen=set()
    for path in segments(file):
        v=Vector()
        v.init(path[0]["before"])
        v.put("steps",len(path))
        for item in path:
            v.verify(item)
        key=tuple(v.words)
        if key not in seen:
            result.append(v)
            seen.add(key)
    if not result:
        raise NotImplementedError("no command trace")
    return result


def gather(directory, limit=0):
    cases={}
    errors={}
    for src in sorted(path for d in directory for path in d.glob("*.jsonl")):
        suite,name=src.stem.split(".",1)
        full=suite+"::"+name.replace("__","::")
        if limit and src.stat().st_size>limit:
            errors[full]="large"
            continue
        try:
            cases[full]=compile_case(src)
        except Exception as exc:
            errors[full]=repr(exc)
    return cases, errors


def write_tests(cases,out):
    with out.open("w") as f:
        print("namespace swb\n",file=f)
        print("// Generated by tools/test_migration/vectors.py. Read the input and",file=f)
        print("// assertion schema in ported_fixture_tests.blood. Each payload is",file=f)
        print("// independently compressed. BLOOD alone executes all commands.\n",file=f)
        for case,rows in cases.items():
            print(f'test "{case}" {{',file=f)
            raw=bytearray(struct.pack("<Q",len(rows)))
            for row in rows:
                raw.extend(struct.pack(f"<{len(row.words)}Q",*row.words))
            encoded=base64.b64encode(zlib.compress(raw,9)).decode("ascii")
            print(f'    assert port_check("{encoded}")?',file=f)
            print("}\n",file=f)


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("directory",type=Path,nargs="+")
    ap.add_argument("--limit",type=int,default=0)
    ap.add_argument("--work",type=Path)
    ap.add_argument("--emit",type=Path)
    args=ap.parse_args()
    init_seeds()
    cases,errors=gather(args.directory, args.limit)
    print("cases",len(cases),"branches",sum(map(len,cases.values())),
          "words",sum(len(row.words) for rows in cases.values() for row in rows))
    print("manual",len(errors),Counter(errors.values()).most_common(20))
    if args.emit:
        write_tests(cases,args.emit)
    if args.work:
        import pickle
        args.work.mkdir(exist_ok=True)
        (args.work/"errors.json").write_text(json.dumps(errors,indent=2))
        with (args.work/"vectors.pkl").open("wb") as f:
            pickle.dump(cases,f)


if __name__=="__main__":
    main()
