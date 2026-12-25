"""Runs inside the single-file extension with `_payload` set to a zip archive."""


def _load(payload, path, scope):
    import builtins
    import hashlib
    import io
    import os
    import sys
    import types
    import zipfile

    with zipfile.ZipFile(io.BytesIO(payload)) as archive:
        files = {name: archive.read(name) for name in archive.namelist()}
    # Different builds may share a process. Each keeps its own modules.
    prefix = "_swb_core_" + hashlib.sha256(path.encode() + payload).hexdigest()[:16] + "."

    # A Linux build embeds the rules. The descriptor stays open so that no
    # later build in this process can get the same library name.
    rules = path
    if "libswb.so" in files:
        handle = os.memfd_create("libswb.so")
        with open(handle, "wb", closefd=False) as out:
            out.write(files.pop("libswb.so"))
        rules = f"/proc/self/fd/{handle}"

    def fetch(name):
        full = prefix + name
        if full in sys.modules:
            return sys.modules[full]
        module = types.ModuleType(full)
        module.__file__ = f"{path}/{name}.py"
        module.PACKED = rules, files, path
        module.__builtins__ = {**vars(builtins), "__import__": load}
        sys.modules[full] = module
        try:
            exec(compile(files[name + ".py"], module.__file__, "exec"), vars(module))
        except BaseException:
            del sys.modules[full]
            raise
        return module

    def load(name, scope=None, local=None, wanted=(), level=0):
        if not level and name + ".py" in files:
            return fetch(name)
        return builtins.__import__(name, scope, local, wanted, level)

    homes = {prefix + "swb_native", prefix + "swb_search"}
    for key, value in vars(fetch("swb_native")).items():
        if not key.startswith("_") and (isinstance(value, (int, str)) or getattr(value, "__module__", "") in homes):
            scope[key] = value


_load(_payload, __file__, globals())  # noqa: F821
del _load, _payload  # noqa: F821
