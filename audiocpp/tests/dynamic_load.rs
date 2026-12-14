//! Dynamic runtime loading tests (`--no-default-features --features dynamic`).
//!
//! Runs both without a library (verifying clean, panic-free error handling) and
//! with `AUDIOCPP_LIB` pointing at a built `audiocpp.dll` / `libaudiocpp.so` /
//! `libaudiocpp.dylib` (verifying full FFI, ABI 0.6/0.7 queries, and real TTS).
#![cfg(feature = "dynamic")]

mod common;

use std::path::PathBuf;

use audiocpp::{
    abi_version, build_version, is_library_loaded, load_library, loaded_library_path, supports_abi, try_abi_version,
    try_build_version, try_tasks, Backend, BackendKind, Mode, Model, ModelConfig, Options, Registry, Request,
    ResultData, Status, Task,
};

#[test]
fn missing_library_returns_clean_load_failed() {
    let err = audiocpp::sys::dynamic::DynamicLibrary::open("this/path/does/not/exist/audiocpp.bin")
        .expect_err("missing library must fail");
    assert!(err.to_string().contains("failed to open"), "{err}");

    if std::env::var_os("AUDIOCPP_LIB").is_none() && !is_library_loaded() {
        assert_eq!(Registry::new().unwrap_err().status(), Status::LoadFailed);
        assert_eq!(try_abi_version().unwrap_err().status(), Status::LoadFailed);
        assert_eq!(try_build_version().unwrap_err().status(), Status::LoadFailed);
        assert_eq!(try_tasks().unwrap_err().status(), Status::LoadFailed);
        assert_eq!(Request::try_new().unwrap_err().status(), Status::LoadFailed);
        assert_eq!(load_library("no/such/audiocpp.dll").unwrap_err().status(), Status::LoadFailed);
    }
}

#[test]
fn dynamic_load_and_optional_tts_roundtrip() {
    let Some(lib_path) = std::env::var_os("AUDIOCPP_LIB").filter(|s| !s.is_empty()).map(PathBuf::from) else {
        eprintln!("SKIPPED dynamic_load_and_optional_tts_roundtrip: set AUDIOCPP_LIB to test a real shared library");
        return;
    };

    let abi = load_library(&lib_path).expect("load dynamic audiocpp library");
    assert!(is_library_loaded());
    assert!(loaded_library_path().is_some());
    assert_eq!(abi, abi_version());
    assert_eq!(abi, try_abi_version().unwrap());
    assert!(!build_version().is_empty());

    // Idempotent reload of the same library path succeeds.
    assert_eq!(load_library(&lib_path).expect("idempotent reload"), abi);

    // Replacing with a different library path is rejected cleanly.
    let other = load_library("some/other/audiocpp.dll").expect_err("different path must fail");
    assert_eq!(other.status(), Status::InvalidArgument);

    let all_tasks = try_tasks().expect("tasks");
    assert!(all_tasks.contains(&Task::Tts), "{all_tasks:?}");

    let registry = Registry::new().expect("registry");
    let families = registry.families();
    println!("dynamic library {abi} ({}) families: {families:?}", build_version());

    if families.iter().any(|f| f == "tiny_voca") {
        if let Some(model_path) = common::model(common::TINY_VOCA) {
            let model = Model::load(&registry, &model_path, &ModelConfig::family("tiny_voca"), &Options::new())
                .expect("load tiny_voca dynamically");
            let mut session = model
                .session(&Task::Tts, Mode::Offline, &Backend::cpu(), &Options::new())
                .expect("open dynamic session");
            if supports_abi(0, 6) {
                let info = session.backend().expect("session backend");
                assert_eq!(info.kind, Some(BackendKind::Cpu));
                assert_eq!(info.backend, "cpu");
            }
            let _supports_batch = session.supports_batch();
            let mut req = Request::try_new().expect("request");
            req.text("Dynamic loading works from Rust.").unwrap().voice_id("M2").unwrap().seed(0).unwrap();
            let result = session.run(&req).expect("dynamic run");
            let audio = result.audio().expect("audio output");
            assert_eq!(audio.sample_rate, 24_000);
            assert!(common::rms(audio.samples) > 1e-3, "silent dynamic output");
        }
    }
}
