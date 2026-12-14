use std::fmt;

/// The compute backend a session runs on. A backend must be compiled in
/// (`vulkan`, `cuda`, `metal`, `hip` features, or present in the dynamically
/// loaded library); the CPU always is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackendKind {
    Cpu,
    Cuda,
    /// AMD ROCm/HIP.
    Hip,
    Vulkan,
    Metal,
    WebGpu,
    Sycl,
    /// The best device audio.cpp finds (a GPU when one is compiled in and present).
    Best,
}

impl BackendKind {
    pub fn as_str(self) -> &'static str {
        match self {
            BackendKind::Cpu => "cpu",
            BackendKind::Cuda => "cuda",
            BackendKind::Hip => "hip",
            BackendKind::Vulkan => "vulkan",
            BackendKind::Metal => "metal",
            BackendKind::WebGpu => "webgpu",
            BackendKind::Sycl => "sycl",
            BackendKind::Best => "best",
        }
    }

    /// Parses a backend name reported by audio.cpp (e.g. `"cuda"`, `"hip"`, `"rocm"`, `"cpu"`).
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "cpu" => Some(BackendKind::Cpu),
            "cuda" => Some(BackendKind::Cuda),
            "hip" | "rocm" => Some(BackendKind::Hip),
            "vulkan" => Some(BackendKind::Vulkan),
            "metal" => Some(BackendKind::Metal),
            "webgpu" => Some(BackendKind::WebGpu),
            "sycl" => Some(BackendKind::Sycl),
            "best" => Some(BackendKind::Best),
            _ => None,
        }
    }
}

impl fmt::Display for BackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Concrete primary backend and device resolved for a [`crate::Session`] (C ABI 0.6+).
///
/// When a session is opened with [`BackendKind::Best`], [`crate::Session::backend`]
/// reports the actual backend selected (`"cuda"`, `"hip"`, `"vulkan"`, `"metal"`,
/// `"webgpu"`, `"sycl"`, or `"cpu"`). Individual families may still run auxiliary
/// stages on CPU by design.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionBackend {
    /// Resolved backend name as reported by audio.cpp (`"rocm"` is normalized to `"hip"`).
    pub backend: String,
    /// Parsed [`BackendKind`], if recognized by this crate.
    pub kind: Option<BackendKind>,
    /// Concrete device index within the backend.
    pub device: i32,
    /// Device name reported by ggml/audio.cpp (empty if unavailable).
    pub device_name: String,
    /// Device description reported by ggml/audio.cpp (empty if unavailable).
    pub device_description: String,
}

/// Where and with how many threads a session runs.
///
/// audio.cpp's own default (no config) is the CPU with **one** thread; this
/// type's default is the CPU with [`default_threads`] threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Backend {
    pub kind: BackendKind,
    /// Device index within the backend (0 = the first).
    pub device: i32,
    /// CPU threads for the work that runs on the CPU.
    pub threads: i32,
}

impl Backend {
    pub fn new(kind: BackendKind) -> Self {
        Backend { kind, device: 0, threads: default_threads() }
    }

    pub fn cpu() -> Self {
        Backend::new(BackendKind::Cpu)
    }

    /// A GPU when one is compiled in and present, else the CPU.
    pub fn best() -> Self {
        Backend::new(BackendKind::Best)
    }

    pub fn device(mut self, device: i32) -> Self {
        self.device = device;
        self
    }

    pub fn threads(mut self, threads: i32) -> Self {
        self.threads = threads.max(1);
        self
    }
}

impl Default for Backend {
    fn default() -> Self {
        Backend::cpu()
    }
}

/// The machine's parallelism, capped at 8 (more threads rarely help a single
/// audio model, and they compete with the rest of the app).
pub fn default_threads() -> i32 {
    std::thread::available_parallelism().map(|n| n.get().min(8) as i32).unwrap_or(4)
}
