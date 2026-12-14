# audiocpp-rs

Rust bindings to [**audio.cpp**](https://github.com/0xShug0/audio.cpp): local text-to-speech, voice cloning, speech recognition, VAD, diarization and 160+ audio model families on ggml, **in-process** — supporting **both** compile-from-source slim builds (`bundled`) and zero-C++ runtime shared-library loading (`dynamic`).

| Crate | What it is |
|---|---|
| [`audiocpp`](audiocpp/) | The safe API: `Registry`, `Model`, `Session`, `Request`, `TaskResult`, `Stream`, `EventView`, `SessionBackend`. |
| [`audiocpp-sys`](audiocpp-sys/) | Raw FFI for the whole C ABI (`audiocpp.h`, 82 functions, ABI 0.7.0) with two modes behind one surface: `bundled` (CMake build from the pinned submodule) and `dynamic` (`libloading` runtime loader for prebuilt `audiocpp.dll` / `.so` / `.dylib`). |

Built for [**FreeSpeech**](https://github.com/NairoDorian/FreeSpeech) (desktop + Android, next to `transcribe-cpp`, see [`docs/coexistence.md`](docs/coexistence.md)) and **Noodle** (isolated `noodle tts` worker loading upstream `audio.cpp` releases at run time).

## Two ways to use it

| Mode | Cargo dependency | Best for |
|---|---|---|
| **`bundled`** *(default)* | `audiocpp = { git = "https://github.com/NairoDorian/audiocpp-rs", features = ["model-pocket_tts"] }` | Slim custom builds (only the 1–3 families you ship), custom voices, **Android NDK** builds, zero runtime download step. |
| **`dynamic`** *(zero C++)* | `audiocpp = { git = "https://github.com/NairoDorian/audiocpp-rs", default-features = false, features = ["dynamic"] }` | Instant Rust builds (~3 s, no CMake/C++), loading official `0xShug0/audio.cpp` GitHub Release DLLs (CPU / Vulkan / CUDA / Metal) at run time, auto-updating `audio.cpp` without rebuilding your Rust app. |

Both features can also be enabled together (e.g. Cargo workspace unification): calling `audiocpp::load_library(path)` routes calls to the dynamically loaded library; otherwise calls go to the bundled library.

## Status

| | |
|---|---|
| audio.cpp pin | **audio.cpp's latest `main` commit**, followed automatically twice daily by [`.github/workflows/follow-audio-cpp.yml`](.github/workflows/follow-audio-cpp.yml) ([`docs/updating-audio-cpp.md`](docs/updating-audio-cpp.md)); C ABI **0.7.0** |
| Bindings | Whole C ABI (82 functions): offline, batched offline (`0.7`), pull and push-callback streaming (`0.5`), resolved session backend inspection (`0.6`), requests, results, model introspection, logging |
| Dynamic compatibility | Accepts any `audio.cpp` library from C ABI `0.4.x` through `0.7.x` and newer `0.N.x` minors; newer optional features degrade cleanly with `Status::NotAvailable` on older DLLs |
| Automated alerts | Backwards-compatible minor C API additions keep the pin advancing and open a deduplicated `abi-drift` GitHub Issue (assigned to the repo owner for email alerts); breaking ABI/build/test failures stop before pushing and open an `upstream-breakage` Issue |

## Quick start

### Bundled mode (slim custom build)

```toml
[dependencies]
audiocpp = { git = "https://github.com/NairoDorian/audiocpp-rs", features = ["model-kokoro_tts"] }
```

```rust
use audiocpp::{Backend, Mode, Model, ModelConfig, Options, Registry, Request, ResultData, Task};

fn main() -> audiocpp::Result<()> {
    let registry = Registry::new()?;
    let model = Model::load(&registry, "models/kokoro.gguf", &ModelConfig::default(), &Options::new())?;
    let mut tts = model.session(&Task::Tts, Mode::Offline, &Backend::cpu(), &Options::new())?;

    let mut request = Request::new();
    request.text("Hello from FreeSpeech.")?.voice_id("af_heart")?;
    let result = tts.run(&request)?;
    let audio = result.audio().expect("TTS returns audio"); // borrowed &[f32], no copy
    println!("{:.2} s at {} Hz", audio.duration().as_secs_f32(), audio.sample_rate);
    Ok(())
}
```

### Dynamic mode (prebuilt `audiocpp.dll` / `.so` / `.dylib`, zero C++ build)

```toml
[dependencies]
audiocpp = { git = "https://github.com/NairoDorian/audiocpp-rs", default-features = false, features = ["dynamic"] }
```

```rust
use audiocpp::{load_library, Backend, Mode, Model, ModelConfig, Options, Registry, Request, ResultData, Task};

fn main() -> audiocpp::Result<()> {
    // Load any prebuilt audio.cpp release library (ABI 0.4+). On Windows, companion
    // CUDA/OpenMP DLLs in the same directory are resolved automatically.
    let abi = load_library("engines/audio.cpp/v0.9.8/audiocpp.dll")?;
    println!("loaded audio.cpp C ABI {abi}");

    let registry = Registry::new()?;
    let model = Model::load(&registry, "models/pocket-tts.gguf", &ModelConfig::default(), &Options::new())?;
    let mut tts = model.session(&Task::Tts, Mode::Offline, &Backend::best(), &Options::new())?;
    if let Ok(info) = tts.backend() {
        println!("running on {} device {} ({})", info.backend, info.device, info.device_name);
    }

    let mut request = Request::try_new()?;
    request.text("Hello dynamically from Rust.")?;
    let result = tts.run(&request)?;
    let audio = result.audio().expect("TTS returns audio");
    println!("{:.2} s at {} Hz", audio.duration().as_secs_f32(), audio.sample_rate);
    Ok(())
}
```

Keep the `Session` and reuse it: audio.cpp keeps its graphs and caches warm between runs.

From this repository (Windows, Linux or macOS):

```bash
git clone --recursive https://github.com/NairoDorian/audiocpp-rs && cd audiocpp-rs
uv run scripts/fetch_test_models.py                      # tiny_voca (24 MB) + SenseVoice (254 MB), sha256-pinned
cargo test --release --features model-tiny_voca,model-sense_asr
cargo run --release --example tts --features model-tiny_voca -- \
    models/tiny-voca-GGUF/tiny-voca-orig.gguf "Hello from Rust." hello.wav M2
cargo run --release --no-default-features --features dynamic --example dynamic_tts -- \
    path/to/audiocpp.dll models/tiny-voca-GGUF/tiny-voca-orig.gguf "Hello dynamically." hello.wav M2
```

## Choosing what goes into the library

**Model families** are Cargo features (for `bundled` mode), one per audio.cpp model target: `model-kokoro_tts`, `model-pocket_tts`, `model-qwen3_tts`, `model-chatterbox`, `model-parakeet_tdt`, … The full list (162 targets) is generated from the pinned tree in [`docs/model-features.md`](docs/model-features.md). No model feature builds the core runtime alone; `all-models` builds every family.

| Feature | Effect |
|---|---|
| `bundled` *(default)* | compile and link audio.cpp via CMake (or prebuilt `AUDIOCPP_DIR`) |
| `dynamic` | load a prebuilt `audiocpp` shared library at run time via `libloading` (zero CMake/C++ when `default-features = false`) |
| `model-<target>` | compile that family in (`AUDIOCPP_MODELS`, `bundled` mode) |
| `all-models` | every family (`bundled` mode) |
| `vulkan`, `cuda`, `hip`, `metal` | GPU backends (`metal` only acts on Apple targets; it is a default feature) |
| `openmp` *(default)* | OpenMP for audio.cpp's host code, as upstream builds it. Keep it on with MSVC ([`docs/upstream.md`](docs/upstream.md) #9). Automatically off on macOS and Android (unless `AUDIOCPP_ANDROID_OPENMP=1`) |
| `native` | tune CPU kernels to the build machine: **never for a build you ship** (older CPUs crash) |
| `gpl-espeak` | statically link eSpeak-ng (GPL-3.0-or-later): changes your licence |
| `log` | `audiocpp::logging::route_to_log()` sends audio.cpp's log lines to the `log` crate |

Environment variables (`AUDIOCPP_LIB` for `dynamic` auto-load, `AUDIOCPP_DIR`, `AUDIOCPP_MODELS`, `ANDROID_NDK_HOME`, …) are documented in [`docs/building.md`](docs/building.md).

## Model files

The library loads audio.cpp's GGUF files (or model packages). Each family's file layout, voices and options are in audio.cpp's model cards (`audiocpp-sys/audio.cpp/docs/models/<family>.md`) and specs (`model_specs/<family>.json`). The crate **does not download** anything: the app owns downloads, and should pin each file by sha256. See [`docs/models.md`](docs/models.md).

A model tells you what it accepts at runtime, so an app can build its settings screens without hardcoding a family:

```rust
for option in model.options(audiocpp::OptionScope::Request) {
    println!("{} = {} ({})", option.name, option.default_value, option.description);
}
```

## Shipping it in an app

- The library is **shared**: `audiocpp.dll` (+ `audiocpp.lib`), `libaudiocpp.so`, `libaudiocpp.dylib`. In `bundled` mode, your build script finds it in `DEP_AUDIOCPP_LIB_DIR` and copies it (plus `assets/`) next to the executable or into the app bundle.
- In `dynamic` mode, keep the downloaded `audio.cpp` release directory intact (sibling CUDA/OpenMP DLLs and `assets/` stay next to `audiocpp.dll`) and pass the full path to `audiocpp::load_library(path)` — never shadow-copy `audiocpp.dll` alone into a separate directory.
- Details, Tauri and Android NDK included: [`docs/building.md`](docs/building.md#shipping).

## Documentation

| Read | For |
|---|---|
| [`docs/api.md`](docs/api.md) | The API, ABI 0.5–0.7 features (push streaming, backend info, batching), and dynamic loading |
| [`docs/building.md`](docs/building.md) | `bundled` vs `dynamic`, features, environment variables, Windows, Android NDK, shipping |
| [`docs/coexistence.md`](docs/coexistence.md) | Running next to transcribe-cpp, llama.cpp and other ggml users |
| [`docs/models.md`](docs/models.md) · [`docs/model-features.md`](docs/model-features.md) | Choosing families, getting files, licences |
| [`docs/updating-audio-cpp.md`](docs/updating-audio-cpp.md) | Automated 3-tier pin following, GitHub Issue email alerts, and manual updates |
| [`docs/upstream.md`](docs/upstream.md) | What to send to audio.cpp as pull requests, and why |
| [`AGENTS.md`](AGENTS.md) | Conventions for coding agents working here |

## Licence

The crates' own code is MIT ([`LICENSE`](LICENSE)). audio.cpp (the `audiocpp-sys/audio.cpp` submodule, compiled into the library in `bundled` mode) is Apache-2.0 with its own third-party notices. Model weights have their own licences: read each model card before shipping one.
