use std::fmt;
#[cfg(feature = "dynamic")]
use std::path::Path;

use audiocpp_sys as sys;

use crate::{Error, Result, Status};

/// `(major, minor, patch)` of audio.cpp's C ABI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AbiVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl AbiVersion {
    /// The ABI these bindings were written against (0.7.0).
    pub const BINDINGS: AbiVersion = AbiVersion {
        major: sys::AUDIOCPP_ABI_VERSION_MAJOR,
        minor: sys::AUDIOCPP_ABI_VERSION_MINOR,
        patch: sys::AUDIOCPP_ABI_VERSION_PATCH,
    };

    /// The oldest ABI accepted in `dynamic` loading mode (0.4.0).
    /// Newer optional functions (0.5–0.7) return [`Status::NotAvailable`] or `false`
    /// when called against an older compatible library.
    pub const MIN_DYNAMIC: AbiVersion =
        AbiVersion { major: sys::AUDIOCPP_ABI_VERSION_MAJOR, minor: sys::AUDIOCPP_MIN_ABI_VERSION_MINOR, patch: 0 };

    pub(crate) fn from_raw(raw: u32) -> Self {
        AbiVersion { major: raw >> 16, minor: (raw >> 8) & 0xff, patch: raw & 0xff }
    }
}

impl fmt::Display for AbiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Loads an `audiocpp` shared library (`audiocpp.dll` / `libaudiocpp.so` /
/// `libaudiocpp.dylib`) at run time for all subsequent calls in this process.
///
/// Verifies that the library's C ABI is compatible (`0.4.x` or any later `0.N.x`
/// minor). Calling again with the same path is idempotent; calling with a
/// different path returns [`Status::InvalidArgument`].
///
/// On Windows, companion runtime DLLs (CUDA, OpenMP, etc.) are automatically
/// resolved from the same directory as `path`.
#[cfg(feature = "dynamic")]
pub fn load_library(path: impl AsRef<Path>) -> Result<AbiVersion> {
    sys::dynamic::init(path).map(|(major, minor, patch)| AbiVersion { major, minor, patch }).map_err(map_dynamic_error)
}

/// Loads the `audiocpp` shared library from the `AUDIOCPP_LIB` environment
/// variable if set, or from the platform's default library name (`audiocpp.dll`,
/// `libaudiocpp.so`, `libaudiocpp.dylib`).
#[cfg(feature = "dynamic")]
pub fn load_default_library() -> Result<AbiVersion> {
    sys::dynamic::init_default()
        .map(|(major, minor, patch)| AbiVersion { major, minor, patch })
        .map_err(map_dynamic_error)
}

/// Path of the dynamically loaded library, if [`load_library`] has been called.
#[cfg(feature = "dynamic")]
pub fn loaded_library_path() -> Option<&'static Path> {
    sys::dynamic::loaded_path()
}

/// Whether an audio.cpp library is ready to serve calls.
///
/// Always `true` when the `bundled` feature is active; in `dynamic`-only mode,
/// becomes `true` once [`load_library`] (or [`load_default_library`]) succeeds.
pub fn is_library_loaded() -> bool {
    #[cfg(feature = "bundled")]
    {
        true
    }
    #[cfg(all(feature = "dynamic", not(feature = "bundled")))]
    {
        sys::dynamic::is_loaded()
    }
    #[cfg(all(not(feature = "bundled"), not(feature = "dynamic")))]
    {
        false
    }
}

#[cfg(feature = "dynamic")]
fn map_dynamic_error(err: sys::dynamic::DynamicLoadError) -> Error {
    let status = match &err {
        sys::dynamic::DynamicLoadError::AbiMismatch { .. } => Status::AbiMismatch,
        sys::dynamic::DynamicLoadError::AlreadyLoaded { .. } => Status::InvalidArgument,
        sys::dynamic::DynamicLoadError::Open { .. } | sys::dynamic::DynamicLoadError::MissingSymbol { .. } => {
            Status::LoadFailed
        }
    };
    Error::new(status, "audiocpp::load_library", err.to_string())
}

/// Ensures a library is loaded (auto-loading from `AUDIOCPP_LIB` in `dynamic`
/// mode if set) and verifies its C ABI version is compatible.
pub(crate) fn ensure_compatible() -> Result<()> {
    #[cfg(feature = "dynamic")]
    {
        if !sys::dynamic::is_loaded() {
            let loaded_from_env = sys::dynamic::try_init_from_env().map_err(map_dynamic_error)?;
            #[cfg(not(feature = "bundled"))]
            if loaded_from_env.is_none() {
                return Err(Error::new(
                    Status::LoadFailed,
                    "audiocpp::load_library",
                    "no audio.cpp library loaded; call audiocpp::load_library(path) first or set AUDIOCPP_LIB",
                ));
            }
            #[cfg(feature = "bundled")]
            let _ = loaded_from_env;
        }
    }

    let lib = abi_version();
    #[cfg(feature = "dynamic")]
    let using_dynamic = sys::dynamic::is_loaded();
    #[cfg(not(feature = "dynamic"))]
    let using_dynamic = false;

    let min = if using_dynamic { AbiVersion::MIN_DYNAMIC } else { AbiVersion::BINDINGS };
    if lib.major != min.major || lib.minor < min.minor {
        Err(Error::new(
            Status::AbiMismatch,
            "audiocpp_abi_version",
            format!(
                "the loaded audio.cpp library has C ABI {lib}; these bindings need {}.{}.x or a later minor",
                min.major, min.minor
            ),
        ))
    } else {
        Ok(())
    }
}

/// Whether the currently loaded library supports at least C ABI `(major, minor)`.
/// Returns `false` if no dynamic library has been loaded yet.
pub fn supports_abi(major: u32, minor: u32) -> bool {
    if !is_library_loaded() {
        return false;
    }
    let lib = abi_version();
    lib.major == major && lib.minor >= minor
}

/// Checks that the loaded library supports at least `(major, minor)` before
/// invoking an optional C ABI function, returning [`Status::NotAvailable`] cleanly
/// instead of a stale C thread-local error.
pub(crate) fn require_abi(major: u32, minor: u32, call: &'static str) -> Result<()> {
    ensure_compatible()?;
    let lib = abi_version();
    if lib.major == major && lib.minor >= minor {
        Ok(())
    } else {
        Err(Error::new(
            Status::NotAvailable,
            call,
            format!("loaded audio.cpp library has C ABI {lib}; {call} requires C ABI {major}.{minor}+"),
        ))
    }
}

/// The ABI of the audio.cpp library actually loaded.
///
/// In `dynamic`-only mode, call [`load_library`] first or use [`try_abi_version`].
pub fn abi_version() -> AbiVersion {
    // SAFETY: no arguments, no state.
    AbiVersion::from_raw(unsafe { sys::audiocpp_abi_version() })
}

/// Non-panicking version of [`abi_version`], checking that a library is loaded first.
pub fn try_abi_version() -> Result<AbiVersion> {
    ensure_compatible()?;
    Ok(abi_version())
}

/// audio.cpp's build version, e.g. "v0.9.8".
///
/// In `dynamic`-only mode, call [`load_library`] first or use [`try_build_version`].
pub fn build_version() -> String {
    // SAFETY: a static string.
    unsafe { crate::ffi::string(sys::audiocpp_build_version()) }
}

/// Non-panicking version of [`build_version`], checking that a library is loaded first.
pub fn try_build_version() -> Result<String> {
    ensure_compatible()?;
    Ok(build_version())
}
