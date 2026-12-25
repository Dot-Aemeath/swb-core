"""Turn one build directory into a single-file `swb_core` extension.

python tools/pack_module.py out/<build>

The result holds the rules, the threaded batch path, the Python layer and
the rule data, so one SHA-256 identifies the whole release.
"""
import ast
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
WINDOWS = os.name == "nt"


def modules(first):
    """The local modules reachable from `first`, lazy imports included."""
    found, queue = {}, [first]
    while queue:
        name = queue.pop()
        path = ROOT / "python" / f"{name}.py"
        if path.name in found or not path.is_file():
            continue
        found[path.name] = path
        for node in ast.walk(ast.parse(path.read_bytes())):
            if isinstance(node, ast.Import):
                queue += [a.name for a in node.names]
            elif isinstance(node, ast.ImportFrom) and node.module:
                queue.append(node.module)
    return found


def layout(folder):
    return re.findall(r"sizeof\(swb_\w+\) == \d+", (folder / "swb.h").read_text(encoding="utf8"))


def archive(build):
    bundle = build / "bundle.json"
    if not bundle.is_file():
        bundle = ROOT.parent / "swb-core/data/bundle.json"
    files = modules("swb_native")
    files["schema_v4.json"] = ROOT / "python/schema_v4.json"
    files["bundle.json"] = bundle
    files["swb.h"] = build / "swb.h"
    for name in ("supported.json", "bytecode.json"):
        files[name] = build / name if (build / name).is_file() else ROOT / name
    data = {name: path.read_bytes() for name, path in files.items()}
    if not WINDOWS:
        data["libswb.so"] = (build / "libswb.so").read_bytes()
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name in sorted(data):
            z.writestr(zipfile.ZipInfo(name), data[name], zipfile.ZIP_DEFLATED, 9)
    return out.getvalue()


def main(build):
    build = Path(build).resolve()
    payload = archive(build)
    target = build / ("swb_core.pyd" if WINDOWS else "swb_core.so")
    loader = (ROOT / "python/loader.py").read_text(encoding="utf8")
    lines = ["#include <stddef.h>"]
    if WINDOWS:
        library = (Path(sys.base_prefix) / "libs/python3.lib").as_posix()
        lines.append(f"#pragma comment(lib, {json.dumps(library)})")
    lines += ["const char swb_loader[] =", *(json.dumps(line + "\n") for line in loader.splitlines()), ";",
              "const unsigned char swb_payload[] = {",
              *(",".join(map(str, payload[i:i + 32])) + "," for i in range(0, len(payload), 32)),
              "};", f"const size_t swb_payload_size = {len(payload)};", ""]
    # Compile a clean copy. Kept for diagnostics, like the build scripts do.
    stage = Path(tempfile.mkdtemp(prefix="swb-module-"))
    print("Building from", stage)
    for path in (*ROOT.glob("*.blood"), *(ROOT / "python").glob("_swb_*.[ch]")):
        shutil.copy(path, stage)
    (stage / "_swb_payload.c").write_text("\n".join(lines), encoding="utf8")
    sources = ["_swb_fast.c", "_swb_module.c", "_swb_payload.c"]
    if WINDOWS:
        package = stage / "package.blood"
        text = package.read_text(encoding="utf8")
        old = 'c_sources: ["_swb_host.c"]'
        if text.count(old) != 1:
            raise RuntimeError("package.blood lists other C sources, update tools/pack_module.py")
        new = "c_sources: " + json.dumps(["_swb_host.c", *sources])
        package.write_text(text.replace(old, new), encoding="utf8", newline="\n")
        subprocess.run(["blood", "build", "swb", "--release", "--opt", "3", "--lto", "full", "--emit", "cdylib",
                        "--emit-header", str(stage / "swb.h"), "-o", str(target)], cwd=stage, check=True)
        # The first lines carry the output name.
        if layout(stage) != layout(build):
            raise RuntimeError("the sources changed after this build directory was made")
        target.with_name(target.name + ".lib").unlink(missing_ok=True)
    else:
        # A Linux cdylib drops C code it does not call, so embed the library.
        subprocess.run([os.environ["BLOOD_CC"], "-O3", "-march=x86-64-v3", "-shared", "-fPIC", "-pthread",
                        *sources, "-ldl", "-o", str(target)], cwd=stage, check=True)
    if b"PyInit_swb_core" not in target.read_bytes():
        raise RuntimeError("the extension has no entry point")
    print(target)


if __name__ == "__main__":
    main(*sys.argv[1:])
