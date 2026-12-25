"""Read a copy of the native lane for differential diagnostics.

Only the diagnostics import this module. Public observations and search never
use the private layout. The generated header is the source of truth.
"""
import ctypes as ct
import re
from functools import lru_cache

import swb_native as native


@lru_cache
def structs():
    raw = (native.BUILD / "swb.h").read_text()
    types = {"bool":ct.c_bool, "float":ct.c_float, "double":ct.c_double}
    for k in (8,16,32,64):
        for sign in ("","u"):
            types[f"{sign}int{k}_t"] = getattr(ct,f"c_{sign}int{k}")
    for name, rows in re.findall(r"typedef struct (\w+) \{(.*?)\}",raw,re.S):
        fields = []
        for row in rows.strip().splitlines():
            base, key, dims = re.fullmatch(r"(\w+) (\w+)((?:\[\d+\])*)\;",row.strip()).groups()
            typ = types[base]
            for n in reversed(re.findall(r"\d+",dims)):
                typ = typ * int(n)
            fields.append((key,typ))
        obj = type(name,(ct.Structure,),{"_fields_":fields})
        size = int(re.search(r"sizeof\("+name+r"\) == (\d+)",raw)[1])
        assert ct.sizeof(obj)==size, (name,ct.sizeof(obj),size)
        types[name]=obj
    return types


def lane(game):
    return structs()["swb_Lane"].from_buffer_copy(game._state)
