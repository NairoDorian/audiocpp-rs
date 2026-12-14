# audiocpp-sys

Raw FFI bindings to [audio.cpp](https://github.com/0xShug0/audio.cpp)'s C ABI (`include/audiocpp.h`, ABI 0.7.0, 82 functions), supporting two loading modes behind one surface:

- **`bundled` (default):** compiles the pinned audio.cpp submodule into one shared library with only the model families you enable (`model-<target>` features), or links a prebuilt directory via `AUDIOCPP_DIR`.
- **`dynamic` (`default-features = false, features = ["dynamic"]`):** skips CMake completely and loads a prebuilt `audiocpp.dll` / `libaudiocpp.so` / `libaudiocpp.dylib` (ABI `0.4+`) at run time via `libloading`.

Use the safe [`audiocpp`](../audiocpp) crate unless you need the raw surface. The declarations are written by hand and proved against the pinned header by `cargo xtask check-abi`. Build details, features and environment variables: [`docs/building.md`](../docs/building.md).
