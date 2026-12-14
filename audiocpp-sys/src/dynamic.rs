//! Runtime dynamic loading of a prebuilt `audiocpp` shared library (`dynamic` feature).
//!
//! Lets Rust apps (such as Noodle or desktop apps with downloadable GPU runtimes)
//! load `audiocpp.dll` / `libaudiocpp.so` / `libaudiocpp.dylib` at run time without
//! compiling `audio.cpp` from source, and stays compatible across minor ABI bumps
//! (`0.4.x` through `0.7.x` and newer `0.N.x` releases).

use std::ffi::CStr;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::{Symbols, AUDIOCPP_ABI_VERSION_MAJOR, AUDIOCPP_MIN_ABI_VERSION_MINOR};

/// Error returned when opening or validating a dynamic `audiocpp` library.
#[derive(Debug)]
pub enum DynamicLoadError {
    /// The OS loader could not open the shared library.
    Open { path: PathBuf, source: libloading::Error },
    /// A required C ABI symbol was not exported by the library.
    MissingSymbol { symbol: &'static str, source: libloading::Error },
    /// The library's C ABI version is incompatible with these bindings.
    AbiMismatch { path: PathBuf, found: (u32, u32, u32), expected_major: u32, min_minor: u32 },
    /// Another library path was already loaded into this process.
    AlreadyLoaded { loaded: PathBuf, requested: PathBuf },
}

impl fmt::Display for DynamicLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DynamicLoadError::Open { path, source } => {
                write!(f, "failed to open audio.cpp library at `{}`: {source}", path.display())
            }
            DynamicLoadError::MissingSymbol { symbol, source } => {
                write!(f, "audio.cpp library is missing required symbol `{symbol}`: {source}")
            }
            DynamicLoadError::AbiMismatch { path, found, expected_major, min_minor } => {
                write!(
                    f,
                    "audio.cpp library `{}` has C ABI {}.{}.{}; these bindings require {expected_major}.{min_minor}.x or a later minor",
                    path.display(),
                    found.0,
                    found.1,
                    found.2,
                )
            }
            DynamicLoadError::AlreadyLoaded { loaded, requested } => {
                write!(
                    f,
                    "another audio.cpp library is already loaded (`{}`); cannot replace it with `{}`",
                    loaded.display(),
                    requested.display()
                )
            }
        }
    }
}

impl std::error::Error for DynamicLoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DynamicLoadError::Open { source, .. } | DynamicLoadError::MissingSymbol { source, .. } => Some(source),
            DynamicLoadError::AbiMismatch { .. } | DynamicLoadError::AlreadyLoaded { .. } => None,
        }
    }
}

/// Platform default shared library filename for `audio.cpp`.
pub const fn default_library_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "audiocpp.dll"
    } else if cfg!(any(target_os = "macos", target_os = "ios")) {
        "libaudiocpp.dylib"
    } else {
        "libaudiocpp.so"
    }
}

/// A dynamically loaded `audiocpp` shared library and its resolved C ABI symbol table.
pub struct DynamicLibrary {
    // Kept alive for the lifetime of `symbols`; never dropped before function calls finish.
    _lib: libloading::Library,
    path: PathBuf,
    abi_raw: u32,
    pub(crate) symbols: Symbols,
}

// SAFETY: the underlying OS module handle is immutable once loaded, and all resolved
// C function pointers are plain process-wide addresses.
unsafe impl Send for DynamicLibrary {}
unsafe impl Sync for DynamicLibrary {}

impl fmt::Debug for DynamicLibrary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (major, minor, patch) = self.abi_version();
        f.debug_struct("DynamicLibrary")
            .field("path", &self.path)
            .field("abi", &format!("{major}.{minor}.{patch}"))
            .finish_non_exhaustive()
    }
}

impl DynamicLibrary {
    /// Opens an `audiocpp` shared library from `path`, verifies its C ABI version,
    /// and resolves all required (`0.4+`) and optional (`0.5+`–`0.7+`) symbols.
    ///
    /// On Windows, when `path` contains a directory component, the DLL is loaded with
    /// `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS` so sibling
    /// runtime DLLs (CUDA runtime, OpenMP, backend DLLs) resolve from the same folder.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DynamicLoadError> {
        let requested = path.as_ref().to_path_buf();
        let lib = open_os_library(&requested)?;

        // Probe ABI version first so an incompatible library fails with AbiMismatch
        // rather than a confusing missing-symbol error.
        let abi_raw = unsafe {
            let get_abi: libloading::Symbol<'_, unsafe extern "C" fn() -> u32> = lib
                .get(b"audiocpp_abi_version\0")
                .map_err(|source| DynamicLoadError::MissingSymbol { symbol: "audiocpp_abi_version", source })?;
            get_abi()
        };
        let found = unpack_abi(abi_raw);
        if found.0 != AUDIOCPP_ABI_VERSION_MAJOR || found.1 < AUDIOCPP_MIN_ABI_VERSION_MINOR {
            return Err(DynamicLoadError::AbiMismatch {
                path: requested,
                found,
                expected_major: AUDIOCPP_ABI_VERSION_MAJOR,
                min_minor: AUDIOCPP_MIN_ABI_VERSION_MINOR,
            });
        }

        // SAFETY: all symbols live in `lib`, which is moved into `DynamicLibrary` and
        // stays alive for the lifetime of `symbols`.
        let symbols = unsafe { Symbols::load(&lib)? };

        Ok(DynamicLibrary { _lib: lib, path: requested, abi_raw, symbols })
    }

    /// Path that this library was opened from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Raw packed ABI version (`(major << 16) | (minor << 8) | patch`).
    pub fn abi_version_raw(&self) -> u32 {
        self.abi_raw
    }

    /// Unpacked `(major, minor, patch)` C ABI version reported by the loaded library.
    pub fn abi_version(&self) -> (u32, u32, u32) {
        unpack_abi(self.abi_raw)
    }

    /// Build version string reported by `audiocpp_build_version()`.
    pub fn build_version(&self) -> String {
        // SAFETY: `audiocpp_build_version` returns a static NUL-terminated string.
        let ptr = unsafe { (self.symbols.audiocpp_build_version)() };
        if ptr.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
        }
    }

    /// Raw resolved symbol table.
    pub fn symbols(&self) -> &Symbols {
        &self.symbols
    }
}

pub(crate) fn unpack_abi(raw: u32) -> (u32, u32, u32) {
    (raw >> 16, (raw >> 8) & 0xff, raw & 0xff)
}

fn open_os_library(path: &Path) -> Result<libloading::Library, DynamicLoadError> {
    #[cfg(windows)]
    {
        // LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR (0x0100) | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS (0x1000)
        // lets companion DLLs (CUDA, OpenMP, etc.) load from the same folder as audiocpp.dll
        // without mutating process-wide PATH. Win32 requires a fully-qualified path with
        // backslashes (forward slashes fail LoadLibraryExW with ERROR_INVALID_PARAMETER).
        const SEARCH_DLL_AND_DEFAULT_DIRS: u32 = 0x0000_0100 | 0x0000_1000;
        let has_dir = path.parent().is_some_and(|p| !p.as_os_str().is_empty());
        if has_dir {
            let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
            let abs_win = PathBuf::from(abs.to_string_lossy().replace('/', "\\"));
            return unsafe { libloading::os::windows::Library::load_with_flags(&abs_win, SEARCH_DLL_AND_DEFAULT_DIRS) }
                .map(libloading::Library::from)
                .map_err(|source| DynamicLoadError::Open { path: path.to_path_buf(), source });
        }
    }
    // SAFETY: loading a user-specified C ABI shared library. On Unix, libloading uses
    // RTLD_LAZY | RTLD_LOCAL so audio.cpp's private ggml symbols never pollute the process.
    unsafe { libloading::Library::new(path) }
        .map_err(|source| DynamicLoadError::Open { path: path.to_path_buf(), source })
}

static LOADED: OnceLock<DynamicLibrary> = OnceLock::new();
static INIT_LOCK: Mutex<()> = Mutex::new(());

fn same_library_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

/// Loads `path` as the process-wide `audiocpp` library for all subsequent FFI calls.
///
/// Idempotent when called again with the same library path; returns
/// [`DynamicLoadError::AlreadyLoaded`] if a different library is already loaded.
pub fn init(path: impl AsRef<Path>) -> Result<(u32, u32, u32), DynamicLoadError> {
    let path = path.as_ref();
    let _guard = INIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = LOADED.get() {
        if same_library_path(existing.path(), path) {
            return Ok(existing.abi_version());
        }
        return Err(DynamicLoadError::AlreadyLoaded {
            loaded: existing.path().to_path_buf(),
            requested: path.to_path_buf(),
        });
    }
    let lib = DynamicLibrary::open(path)?;
    let abi = lib.abi_version();
    let _ = LOADED.set(lib);
    Ok(abi)
}

/// Loads the process-wide `audiocpp` library from the `AUDIOCPP_LIB` environment
/// variable if set, or from the platform's default library name (`audiocpp.dll` /
/// `libaudiocpp.so` / `libaudiocpp.dylib`).
pub fn init_default() -> Result<(u32, u32, u32), DynamicLoadError> {
    if let Some(path) = std::env::var_os("AUDIOCPP_LIB").filter(|s| !s.is_empty()) {
        init(PathBuf::from(path))
    } else {
        init(default_library_name())
    }
}

/// Attempts to initialize from the `AUDIOCPP_LIB` environment variable if set.
/// Returns `Ok(None)` when `AUDIOCPP_LIB` is unset or empty.
pub fn try_init_from_env() -> Result<Option<(u32, u32, u32)>, DynamicLoadError> {
    if let Some(existing) = LOADED.get() {
        return Ok(Some(existing.abi_version()));
    }
    if let Some(path) = std::env::var_os("AUDIOCPP_LIB").filter(|s| !s.is_empty()) {
        init(PathBuf::from(path)).map(Some)
    } else {
        Ok(None)
    }
}

/// Whether a dynamic `audiocpp` library has been initialized in this process.
pub fn is_loaded() -> bool {
    LOADED.get().is_some()
}

/// Path of the loaded dynamic library, if initialized.
pub fn loaded_path() -> Option<&'static Path> {
    LOADED.get().map(DynamicLibrary::path)
}

/// Returns the loaded dynamic library if [`init`] has succeeded.
pub fn try_get() -> Option<&'static DynamicLibrary> {
    LOADED.get()
}

/// Returns the loaded dynamic library, panicking with instructions if [`init`] has not been called.
pub fn get() -> &'static DynamicLibrary {
    LOADED.get().expect(
        "audiocpp dynamic library is not loaded: call audiocpp::load_library(path) \
         (or audiocpp_sys::dynamic::init(path)) before calling into audio.cpp, \
         or set the AUDIOCPP_LIB environment variable",
    )
}
