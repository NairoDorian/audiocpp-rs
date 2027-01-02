# Changelog

## Unreleased — 2027-01-02

**C ABI 0.8.0 (83 functions, 179 model targets) and safe cross-thread session cancellation.**

Pin moved to `audio.cpp` `e1f9ed3a` (`v0.9.10-preview-72-ge1f9ed3a`, 290 commits ahead of `9f1da8d3`).

### Added
- **C ABI 0.8.0 support:** bound `audiocpp_cancel_session` (optional in `dynamic` mode for backwards compatibility with ABI 0.4–0.7 libraries), mapped `AUDIOCPP_ERR_CANCELLED` to `Status::Cancelled`, and added thread-safe `CancelHandle` (`Session::cancel_handle() -> CancelHandle`, automatically detached on `Session::drop`).
- Regenerated model features (`179` model targets) and updated `audiocpp-sys/abi.lock`.

## 0.3.0 — 2026-12-14

**C ABI 0.7.0, runtime `dynamic` loading mode, Android NDK build wiring, and self-healing 3-tier upstream automation.**

Pin moved to `audio.cpp` `9f1da8d3` (`v0.9.8-mr3-acemusic-9-g9f1da8d3`, 191 commits ahead of `604904ad`).

### Added
- **Dual loading modes behind one API (`bundled` + `dynamic`):**
  - `bundled` *(default)*: compiles/links `audio.cpp` from the pinned submodule (or `AUDIOCPP_DIR`), keeping slim custom model builds and Android NDK support. `cmake` is now an optional build dependency (`bundled = ["dep:cmake"]`).
  - `dynamic` (`default-features = false, features = ["dynamic"]`): zero-C++ runtime loading via `libloading` (`audiocpp::load_library`, `load_default_library`, `is_library_loaded`, `loaded_library_path`, `supports_abi`, `try_abi_version`, `try_build_version`, `try_tasks`, `Request::try_new`, `logging::try_set_log_callback`).
  - Both features may be enabled simultaneously without conflict (Workspace feature unification safe): calls route to the dynamic library once loaded, otherwise to the bundled library.
  - Accepts any compatible `audio.cpp` shared library from **C ABI 0.4.x through 0.7.x and newer 0.N.x minors**, resolving 0.5–0.7 symbols optionally and returning `Status::NotAvailable` / `false` cleanly on older libraries.
  - On Windows, loads explicit DLL paths with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS` (with backslash normalization) so companion runtime DLLs (CUDA, OpenMP) resolve from the DLL's own directory without mutating `PATH`.
  - New example [`audiocpp/examples/dynamic_tts.rs`](audiocpp/examples/dynamic_tts.rs) and test suite [`audiocpp/tests/dynamic_load.rs`](audiocpp/tests/dynamic_load.rs).
- **C ABI 0.5, 0.6, and 0.7 support (82 functions total, up from 77):**
  - **ABI 0.5 (#1520):** `Session::set_stream_event_callback` / `clear_stream_event_callback` + borrowed `EventView<'_>` for push-based streaming (such as TTS frame streaming), with panic-safe FFI trampoline and automatic cleanup on `Drop`.
  - **ABI 0.6 (#1576):** `Session::backend() -> Result<SessionBackend>` and `BackendKind::from_name` to inspect the concrete primary backend and device resolved by `BackendKind::Best`.
  - **ABI 0.7 (#1633):** `Session::supports_batch()`, `Session::run_batch(&[&Request])`, and `Session::run_batch_with_callback(&[&Request], F)` (catches callback panics across FFI and resumes them safely in Rust).
- **Android NDK wiring in `audiocpp-sys/build.rs`:** detects `ANDROID_NDK_HOME` / `ANDROID_NDK_ROOT` / `NDK_HOME`, configures `android.toolchain.cmake`, `ANDROID_ABI`, `ANDROID_PLATFORM` (`AUDIOCPP_ANDROID_API`, default 26), `ANDROID_STL=c++_shared`, 16 KB ELF page alignment (`-Wl,-z,max-page-size=16384`), and disables OpenMP by default on Android (`AUDIOCPP_ANDROID_OPENMP=1` to opt in).
- **3-tier self-healing automation + GitHub Issue / email alerts:**
  - `cargo xtask check-abi` now classifies changes as **Clean**, **Additive** (backwards-compatible minor bump/new functions), or **Breaking** (`--compat` passes on Clean + Additive).
  - `cargo xtask bump --allow-additive --report-file <path>` keeps the daily pin moving through backwards-compatible additive minor C API changes instead of stalling, while stopping before push on breaking changes.
  - `.github/workflows/follow-audio-cpp.yml` now runs twice daily, tests **both** `bundled` and `dynamic` modes before pushing, opens/updates deduplicated GitHub Issues assigned to the repo owner (triggering GitHub email alerts) on `abi-drift` or `upstream-breakage`, and auto-closes them once resolved.
  - `.github/workflows/ci.yml` adds fast zero-C++ `dynamic` clippy/test gates on every push, tests both `bundled` and `dynamic` across Windows/Linux/macOS, and opens an `upstream-breakage` issue if a scheduled follow-up breaks Windows or macOS.
- **Model features:** regenerated to **162 targets** (up from 147).

### Verified
Windows 11, MSVC 14.52, CPU, `audio.cpp` `9f1da8d3` (`v0.9.8-mr3-acemusic-9-g9f1da8d3`, ABI `0.7.0`):
- **Bundled mode** (`AUDIOCPP_REQUIRE_MODELS=1 cargo test --release --features model-tiny_voca,model-sense_asr`): **13 passed, 0 failed, 0 skipped** (`api` 7, `roundtrip` 3, `tiny_voca` 2 including ABI 0.6/0.7 assertions, doctest 1).
- **Dynamic-only mode** (`AUDIOCPP_LIB=<built audiocpp.dll> AUDIOCPP_REQUIRE_MODELS=1 cargo test --release --no-default-features --features dynamic --test api --test dynamic_load`): **9 passed, 0 failed** (`api` 7, `dynamic_load` 2 including real TTS synthesis and ABI 0.6/0.7 queries, 0.16 s).
- `cargo clippy --no-default-features --features dynamic,log --all-targets -- -D warnings`: clean (0 warnings).
- `cargo clippy --features bundled,dynamic,log,model-tiny_voca,model-sense_asr --all-targets -- -D warnings`: clean (0 warnings).
- `cargo fmt --all --check`, `cargo xtask check-abi`, `cargo xtask check-abi --compat`, `cargo xtask features --check`: all pass.

## 0.2.0 — 2026-11-26

**The audio.cpp pin now follows audio.cpp's latest `main` commit** (`dd1ad8bd`, 41 commits after v0.9.6).

### Changed
- **Following audio.cpp's `main`:**
  - `cargo xtask bump` moves the pin to audio.cpp's `main`, proves the bindings against the header, and regenerates the features.
  - `.github/workflows/follow-audio-cpp.yml` runs it daily, builds and tests on Linux, and pushes the move. A changed C header, a failed build or a failed test stops it before the push.
  - [`docs/updating-audio-cpp.md`](docs/updating-audio-cpp.md) describes both.
- **This pin brings four audio.cpp fixes sent from here:**
  - the default VAD model is found beside the library (#1403);
  - VAD chunking takes any sample rate (#1404);
  - audio.cpp now bundles the official Silero v6.2 weights (#1409);
  - and, upstream's own change, LFM2/LFM3 `auto` chunking is unchanged.
- **The default VAD works in apps:** `audiocpp-sys` stages `assets/framework/models/silero_vad/` (1.2 MB) beside every copy of the library it builds. SenseVoice with default options now runs anywhere. Apps ship `assets/` next to the library ([`docs/building.md`](docs/building.md#shipping)).
- **The build reruns when the audio.cpp checkout moves** (its git `HEAD`), not only when `audiocpp.h`, `CMakeLists.txt` or the C API source change. A bump that touched only model code used to keep the old library.
- **Model features:** 147, up from 145 (two new families upstream). The C ABI is unchanged (0.4.0, 77 functions).
- **Examples:** `asr` and `roundtrip` use default options; the fixed-chunk and no-chunk workarounds are gone.
- **macOS builds:** `openmp` no longer applies on Apple targets, whose clang has no OpenMP. CMake used to stop with "Could NOT find OpenMP_CXX". ggml uses its own thread pool there, as in audio.cpp's macOS releases. This was found by the first CI run on all three systems: Linux and Windows passed.
- **Tests:**
  - New: `default_options_chunk_with_the_vad_beside_the_library` (SenseVoice at 24 kHz, no options; it fails when the staged asset is removed).
  - The explicit-VAD-path test feeds 24 kHz audio directly.
  - The test-only resampler is gone.

### Test run
Windows 11, i9-13900H, MSVC 14.52, CPU, audio.cpp `dd1ad8bd`, features `model-tiny_voca,model-sense_asr`, `AUDIOCPP_REQUIRE_MODELS=1`: **13 passed**.

| Suite | Result |
|---|---|
| `api` | 7 passed |
| `roundtrip` | 3 passed: no chunking; the default VAD beside the library; an explicit VAD path |
| `tiny_voca` | 2 passed |
| doctest | 1 passed |

`cargo xtask check-abi`, `cargo xtask features --check` and `cargo fmt --check` pass.

CI matrix ([run 45756583551](https://github.com/NairoDorian/audiocpp-rs/actions/runs/45756583551), commit `b8de8a4`, the same features, models required): **13 passed** on each of `windows-latest`, `ubuntu-latest` and `macos-latest`. It is the first time the crate has run on Linux and macOS.

## 0.1.0 — 2026-11-25

First version: Rust bindings to audio.cpp's C ABI, for ZER0 / FreeSpeech.

### What exists
- **`audiocpp-sys`**: hand-written FFI for all 77 functions of `audiocpp.h` (ABI 0.4.0).
  - `cargo xtask check-abi` proves it against the pinned header: names, parameter counts, the ABI version, and the header hash in `abi.lock`.
  - `build.rs` builds the pinned audio.cpp **v0.9.6** (submodule `audiocpp-sys/audio.cpp`, release lane) into one shared library with only the enabled families.
  - Features: 145 generated `model-<target>` features, `all-models`, `vulkan` / `cuda` / `hip` / `metal`, `openmp` (default), `native`, `gpl-espeak`.
  - Prebuilt libraries through `AUDIOCPP_DIR`, other trees through `AUDIOCPP_SOURCE_DIR`, extra CMake arguments through `AUDIOCPP_CMAKE_ARGS`.
- **`audiocpp`**: the safe API.
  - Handle types: `Registry`, `Model`, `Session`, `Request`, `TaskResult` / `ResultData`, `Stream` / `Event`.
  - Option introspection (`Model::options`), tasks and modes, backends, artifacts, logging (with `log` support).
  - Handles are `Send` and not `Sync`, audio is borrowed, errors carry audio.cpp's own message, and the ABI is checked once per process.
- **Examples**: `info`, `tts`, `asr`, `roundtrip`.
- **Tests**:
  - the contract without models;
  - tiny_voca synthesis, including session reuse and speaking rate;
  - a TTS → ASR round trip inside audio.cpp (tiny_voca → SenseVoice), with and without VAD chunking.
- **Docs**: README, `docs/` (api, building, coexistence, models, model-features, updating-audio-cpp, upstream), AGENTS.md.
- **CI**: format, ABI and feature checks on every push; a Windows / Linux / macOS build-and-test matrix on demand.

### Found while building it
- **Portable CPU kernels.** audio.cpp defaults `ENGINE_ENABLE_NATIVE_CPU=ON`, which ties the library to the build machine's CPU (SIGILL elsewhere). The crate defaults it OFF (ggml's AVX2-class floor); the `native` feature opts in.
- **MSVC flags.**
  - `cmake-rs` replaces `CMAKE_CXX_FLAGS` with the cc crate's flags, which drops `/EHsc`: C++ exceptions would unwind without running destructors.
  - The build now defines CMake's own MSVC defaults (`/DWIN32 /D_WINDOWS /EHsc`, Release `/O2 /Ob2 /DNDEBUG`).
  - transcribe.cpp protects itself against this in its CMakeLists; audio.cpp does not.
- **The sccache hook.** ggml's `GGML_CCACHE` hook wraps the Windows resource compiler in sccache, which cannot run it. The hook is off here; sccache is applied to C/C++ through compiler launchers.
- **audio.cpp behaviours that an embedding app must know** (`docs/api.md`, and PR candidates in `docs/upstream.md`):
  - session option names carry the family prefix, and an unknown session key is silently ignored;
  - several ASR families default their VAD model path to a path relative to the working directory;
  - VAD chunking needs 16 kHz input.

### Verified
Windows 11, i9-13900H, MSVC 14.52, CPU, audio.cpp v0.9.6, features `model-tiny_voca,model-sense_asr`:
`AUDIOCPP_REQUIRE_MODELS=1 cargo test --release --features model-tiny_voca,model-sense_asr` (results below).

**12 passed, 0 failed, 0 skipped** (models were required, so a missing model would have failed):

| Test binary | Tests | Result |
|---|---|---|
| `api` | ABI vs bindings, task vocabulary, compiled families (`marblenet_vad, sense_asr, silero_vad, tiny_voca`), missing-file error, setter validation, backend and option defaults | 7 passed |
| `tiny_voca` | speaks English at 24 kHz (> 1 s, finite, non-silent); a second run on the same session gives the same length; a higher speaking rate gives shorter audio | 2 passed |
| `roundtrip` | "The quick brown fox jumps over the lazy dog." → tiny_voca → SenseVoice → **heard exactly** (WER 0/9), with `audio_chunk_mode=none`, and again with VAD chunking from an explicit Silero path at 16 kHz | 2 passed |
| doc-test | the crate-level example compiles | 1 passed |

`cargo xtask check-abi` and `cargo xtask features --check` pass at v0.9.6. A clean build of audio.cpp with these two families took 6 min 49 s (3 min 23 s for a rebuild with sccache). `audiocpp.dll` is 4.9 MB.

Timings from this session are **not benchmarks**. Other agent sessions were running a transcribe.cpp benchmark and several builds on the same machine (CPU at 100 %). Identical tiny_voca syntheses took between 2 s and 42 s, for both the native and the portable library, and the round-trip tests took 730 s instead of seconds. Benchmark on an idle machine: ≥ 3 runs, run 1 = warm-up, the mean of runs 2..N.

### Not done yet
- Linux, macOS, Android and GPU backends have not been run here: the on-demand CI matrix is the next proof.
- No streaming test yet: a streaming TTS family and a model to test it are still to be chosen.
