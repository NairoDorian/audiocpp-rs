# Following audio.cpp (Automated 3-Tier Pipeline)

audio.cpp is a git submodule at `audiocpp-sys/audio.cpp`. **The commit it points at is the pin**: what `bundled` builds compile and what `xtask check-abi` validates against.

**The pin follows audio.cpp's latest `main` commit automatically**, independently of any local machine.

## How the automated pipeline works

[`.github/workflows/follow-audio-cpp.yml`](../.github/workflows/follow-audio-cpp.yml) runs **twice daily** (`04:23` and `16:23` UTC) and on demand (Actions → *follow audio.cpp* → *Run workflow*):

1. Runs `cargo xtask bump --allow-additive --report-file bump-report.md`, which fetches `0xShug0/audio.cpp` `main`, classifies any change to `include/audiocpp.h` into one of three tiers, and regenerates `model-*` features:

| Tier | What changed upstream | Pin updated? | GitHub Issue & email alert |
|---|---|---|---|
| **Clean** | Engine/model/bugfix commits; `include/audiocpp.h` unchanged | **Yes** (after tests pass) | Auto-closes any stale `abi-drift` / `upstream-breakage` issue |
| **Additive** | Same `MAJOR`, `header.minor >= bindings.minor`, all existing bound functions intact; new C functions or minor bump added | **Yes** (after tests pass — downstream apps keep getting bugfixes!) | Opens/updates one deduplicated **`abi-drift`** issue assigned to the repo owner (triggers GitHub email alert) with the exact `audiocpp.h` diff |
| **Breaking** | `MAJOR` changed, bound function removed or arity changed, or build/tests failed | **No** (`main` stays green) | Opens/updates one deduplicated **`upstream-breakage`** issue assigned to the repo owner (triggers GitHub email alert) with commit range, diff, and run link |

2. Builds audio.cpp and runs real model tests in **both** `bundled` mode and `dynamic` mode (loading the freshly built `libaudiocpp.so` via `AUDIOCPP_LIB`).
3. Pushes `deps(audio.cpp): follow main to <commit>` onto `main`.
4. Triggers the full 3-OS [`ci.yml`](../.github/workflows/ci.yml) matrix (Windows, Linux, macOS) in both `bundled` and `dynamic` modes. If a Windows- or macOS-only regression occurs, `notify-matrix-failure` also opens/updates the `upstream-breakage` issue so you are alerted by email.

### Email notifications

GitHub automatically emails the assigned user whenever an Issue is opened or updated on a repository they watch/own. Because the workflow assigns `abi-drift` and `upstream-breakage` issues to the repository owner, make sure GitHub → *Settings → Notifications → Participating, @mentions and custom* has **Email** enabled.

An app that wants a fixed audio.cpp pins **this** crate by `rev` in its `Cargo.toml` (for `bundled` mode), or uses `dynamic` mode to download upstream `0xShug0/audio.cpp` GitHub Releases at runtime without rebuilding Rust at all.

## Status

```bash
cargo xtask status --fetch
#  audio.cpp pin   9f1da8d3  v0.9.8-mr3-acemusic-9-g9f1da8d3
#  checkout        9f1da8d3  = pin
#  release lane    ...       v0.9.8  ...
#  main lane       9f1da8d3  origin/main  +0 new / 0 only in the pin
```

## Updating bindings when an `abi-drift` or `upstream-breakage` issue opens

```bash
git pull --recurse-submodules
cargo xtask bump                 # strict local check: stops if audiocpp.h changed
git -C audiocpp-sys/audio.cpp diff <old>..<new> -- include/audiocpp.h
```

1. **Review the header diff.**
   - Update `audiocpp-sys/src/lib.rs` (`AUDIOCPP_ABI_VERSION_*`, typedefs, and the `define_abi!` table — mark newly added minor symbols with `#[optional(...)]` so `dynamic` mode stays backwards-compatible with `0.4+` libraries).
   - Wrap the new functions cleanly in `audiocpp/src/` (checking `require_abi(major, minor, ...)` / `supports_abi(...)`) and add a test.
   - Run `cargo xtask check-abi --update` (updates `audiocpp-sys/abi.lock`) and `cargo xtask features`.
   - A new **major** ABI version is breaking: bump this crate's version accordingly.
2. **Verify both modes:**
   ```bash
   cargo fmt --all --check
   cargo xtask check-abi
   cargo xtask features --check
   cargo clippy --no-default-features --features dynamic,log --all-targets -- -D warnings
   cargo test --release --features model-tiny_voca,model-sense_asr
   ```
3. **Commit together:** submodule move, `audiocpp-sys/`, `audiocpp/`, `docs/model-features.md`, `abi.lock`, and `CHANGELOG.md`. On the next scheduled run, the bot automatically closes the `abi-drift` / `upstream-breakage` issue.

## Pinning a specific commit or release tag

```bash
git -C audiocpp-sys/audio.cpp fetch origin --tags
git -C audiocpp-sys/audio.cpp checkout --detach v0.9.8
cargo xtask check-abi --compat
cargo xtask features
```

The scheduled workflow moves a hand-set pin back to `main` on its next run. Disable it (*Actions → follow audio.cpp → Disable workflow*) for as long as the pin must stay put.

## Testing another tree without moving the pin

Build against another checkout through `AUDIOCPP_SOURCE_DIR`, with a separate target directory:

```bash
git -C audiocpp-sys/audio.cpp worktree add --detach ../../../audio.cpp-other <commit>
AUDIOCPP_SOURCE_DIR=$PWD/../audio.cpp-other CARGO_TARGET_DIR=target-other \
    cargo test --release --features model-tiny_voca,model-sense_asr
```
