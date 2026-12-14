//! Synthesize speech using a prebuilt `audiocpp` shared library loaded at run time
//! (zero CMake / zero C++ compilation):
//!
//!   cargo run --release --no-default-features --features dynamic --example dynamic_tts -- \
//!       path/to/audiocpp.dll models/tiny-voca-GGUF/tiny-voca-orig.gguf "Hello dynamically." out.wav M2

use std::env;
use std::process::ExitCode;

use audiocpp::{
    build_version, load_library, Backend, Mode, Model, ModelConfig, Options, Registry, Request, ResultData, Task,
};

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.len() < 4 {
        eprintln!("usage: dynamic_tts <audiocpp-lib> <model-path> <text> <out.wav> [voice-id]");
        return ExitCode::from(2);
    }
    let (lib_path, model_path, text, out_wav) = (&args[0], &args[1], &args[2], &args[3]);
    let voice = args.get(4).map(String::as_str);

    let abi = match load_library(lib_path) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("failed to load {lib_path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    eprintln!("loaded audio.cpp {} (C ABI {abi})", build_version());

    let run = || -> audiocpp::Result<()> {
        let registry = Registry::new()?;
        let model = Model::load(&registry, model_path, &ModelConfig::default(), &Options::new())?;
        let mut session = model.session(&Task::Tts, Mode::Offline, &Backend::best(), &Options::new())?;
        if let Ok(info) = session.backend() {
            eprintln!("resolved backend: {} (device {}: {})", info.backend, info.device, info.device_name);
        }
        let mut req = Request::try_new()?;
        req.text(text)?;
        if let Some(v) = voice {
            req.voice_id(v)?;
        }
        let result = session.run(&req)?;
        let audio = result.audio().expect("TTS model returned no audio");
        let spec = hound::WavSpec {
            channels: audio.channels,
            sample_rate: audio.sample_rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(out_wav, spec).expect("create wav");
        for &s in audio.samples {
            writer.write_sample(s).expect("write sample");
        }
        writer.finalize().expect("finalize wav");
        eprintln!("wrote {out_wav} ({:.2} s at {} Hz)", audio.duration().as_secs_f32(), audio.sample_rate);
        Ok(())
    };

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
