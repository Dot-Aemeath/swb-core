# Source from Bash. Use the isolated toolchain when available.
base=${SWB_TOOLCHAIN:-$HOME/swb-blood-local}
if [ -d "$base/.blood/bin" ]; then
    export PATH="$base/.blood/bin:$base/deps/usr/lib/llvm-18/bin:$HOME/.cargo/bin:$PATH"
    export LD_LIBRARY_PATH="$base/deps/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    export BLOOD_CC="$base/deps/usr/lib/llvm-18/bin/clang"
    export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$base/rust-target}"
fi
