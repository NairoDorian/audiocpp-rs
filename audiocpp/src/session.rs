use std::any::Any;
use std::fmt;
use std::os::raw::{c_int, c_void};
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::ptr::{self, NonNull};
use std::sync::{Arc, Mutex};

use audiocpp_sys as sys;

use crate::error::check;
use crate::version::{require_abi, supports_abi};
use crate::{
    ffi, BackendKind, Error, EventView, Request, Result, ResultView, SessionBackend, Stream, StreamPolicy, TaskResult,
};

type StreamCallbackFn = Box<dyn FnMut(EventView<'_>) + Send + 'static>;

/// Heap-allocated box whose stable address is passed as `user_data` to
/// `audiocpp_stream_set_event_callback`.
struct StreamCallbackBox {
    callback: StreamCallbackFn,
}

unsafe extern "C" fn stream_event_trampoline(event: *const sys::audiocpp_event, user_data: *mut c_void) {
    if event.is_null() || user_data.is_null() {
        return;
    }
    // SAFETY: `user_data` points to the `StreamCallbackBox` owned by `Session`,
    // which stays alive until cleared or dropped, and C invokes the callback
    // synchronously while a stream method holds `&mut Session`.
    let state = unsafe { &mut *user_data.cast::<StreamCallbackBox>() };
    let _ = catch_unwind(AssertUnwindSafe(|| {
        (state.callback)(EventView::new(event));
    }));
}

struct BatchCallbackCtx<F> {
    callback: F,
    panic: Option<Box<dyn Any + Send>>,
}

unsafe extern "C" fn batch_result_trampoline<F>(
    index: usize,
    result: *const sys::audiocpp_result,
    user_data: *mut c_void,
) where
    F: FnMut(usize, ResultView<'_>),
{
    if user_data.is_null() {
        return;
    }
    let ctx = unsafe { &mut *user_data.cast::<BatchCallbackCtx<F>>() };
    if ctx.panic.is_some() {
        return;
    }
    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| {
        (ctx.callback)(index, ResultView::new(result));
    })) {
        ctx.panic = Some(payload);
    }
}

/// Thread-safe handle to cancel a [`Session`]'s active offline run from another thread (C ABI 0.8+).
///
/// The handle becomes a safe no-op once its [`Session`] is dropped. Per audio.cpp's C ABI contract,
/// after a run is cancelled the caller must discard the [`Session`]; the parent [`crate::Model`]
/// may be kept.
#[derive(Clone)]
pub struct CancelHandle {
    live_ptr: Arc<Mutex<Option<usize>>>,
}

impl CancelHandle {
    /// Requests that the session's active offline run stop (C ABI 0.8+).
    ///
    /// Safe to call from any thread. Returns `Ok(())` if the session was already dropped or not
    /// currently running, or [`crate::Status::NotAvailable`] if the loaded library is older than
    /// C ABI 0.8.
    pub fn cancel(&self) -> Result<()> {
        const CALL: &str = "audiocpp_cancel_session";
        require_abi(0, 8, CALL)?;
        let guard = self.live_ptr.lock().unwrap_or_else(|e| e.into_inner());
        let Some(addr) = *guard else {
            return Ok(());
        };
        // SAFETY: `live_ptr` is cleared under this mutex before `audiocpp_session_free` runs in
        // `Session::drop`, and `audiocpp_cancel_session` is documented thread-safe in `audiocpp.h`.
        check(unsafe { sys::audiocpp_cancel_session(addr as *mut sys::audiocpp_session) }, CALL)
    }
}

impl fmt::Debug for CancelHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let alive = self.live_ptr.lock().map(|g| g.is_some()).unwrap_or(false);
        f.debug_struct("CancelHandle").field("alive", &alive).finish()
    }
}

/// A model opened for one task on one backend. Keep it alive between requests:
/// audio.cpp reuses its graphs and caches across runs of the same session.
///
/// `Send` but not `Sync`: one thread at a time. Run several in parallel by
/// opening several sessions.
pub struct Session {
    ptr: NonNull<sys::audiocpp_session>,
    live_ptr: Arc<Mutex<Option<usize>>>,
    stream_callback: Option<Box<StreamCallbackBox>>,
}

// SAFETY: see Registry. `stream_callback` is `Send` as well.
unsafe impl Send for Session {}

impl Session {
    pub(crate) fn from_raw(ptr: NonNull<sys::audiocpp_session>) -> Self {
        let live_ptr = Arc::new(Mutex::new(Some(ptr.as_ptr() as usize)));
        Session { ptr, live_ptr, stream_callback: None }
    }

    /// Returns a thread-safe handle that can cancel this session's active offline run (C ABI 0.8+).
    pub fn cancel_handle(&self) -> CancelHandle {
        CancelHandle { live_ptr: Arc::clone(&self.live_ptr) }
    }

    /// The family of the model this session runs.
    pub fn family(&self) -> String {
        // SAFETY: valid handle; borrowed string copied at once.
        unsafe { ffi::string(sys::audiocpp_session_family(self.ptr.as_ptr())) }
    }

    /// The concrete primary backend and device selected for this session (C ABI 0.6+).
    ///
    /// When created with [`BackendKind::Best`], this returns the resolved backend
    /// (e.g. `"cuda"`, `"vulkan"`, `"metal"`, or `"cpu"`). Returns
    /// [`crate::Status::NotAvailable`] if the loaded library is older than C ABI 0.6
    /// or the session carries no backend metadata.
    pub fn backend(&self) -> Result<SessionBackend> {
        const CALL: &str = "audiocpp_session_backend";
        require_abi(0, 6, CALL)?;
        let (mut backend, mut device, mut device_name, mut device_desc) =
            (ptr::null(), 0 as c_int, ptr::null(), ptr::null());
        // SAFETY: valid session handle and out pointers; borrowed strings copied at once.
        check(
            unsafe {
                sys::audiocpp_session_backend(
                    self.ptr.as_ptr(),
                    &mut backend,
                    &mut device,
                    &mut device_name,
                    &mut device_desc,
                )
            },
            CALL,
        )?;
        let backend_str = unsafe { ffi::string(backend) };
        let kind = BackendKind::from_name(&backend_str);
        Ok(SessionBackend {
            backend: backend_str,
            kind,
            device,
            device_name: unsafe { ffi::string(device_name) },
            device_description: unsafe { ffi::string(device_desc) },
        })
    }

    /// Allocates for a request like `request` ahead of time, so the next run of
    /// a latency-sensitive request skips that cost. Optional: [`Session::run`]
    /// always prepares.
    pub fn prepare(&mut self, request: &Request) -> Result<()> {
        // SAFETY: valid handles.
        check(unsafe { sys::audiocpp_session_prepare(self.ptr.as_ptr(), request.as_ptr()) }, "audiocpp_session_prepare")
    }

    /// Runs one request to completion.
    pub fn run(&mut self, request: &Request) -> Result<TaskResult> {
        const CALL: &str = "audiocpp_session_run";
        let mut out = ptr::null_mut();
        // SAFETY: valid handles; out receives a new result.
        check(unsafe { sys::audiocpp_session_run(self.ptr.as_ptr(), request.as_ptr(), &mut out) }, CALL)?;
        NonNull::new(out).map(TaskResult::from_raw).ok_or_else(|| Error::null_handle(CALL))
    }

    /// Whether this offline session supports native batching (C ABI 0.7+).
    /// Returns `false` for streaming sessions, models without native batching,
    /// or libraries older than C ABI 0.7.
    pub fn supports_batch(&self) -> bool {
        if !supports_abi(0, 7) {
            return false;
        }
        // SAFETY: valid session handle.
        unsafe { sys::audiocpp_session_supports_batch(self.ptr.as_ptr()) == 1 }
    }

    /// Executes `requests` as a single native offline batch (C ABI 0.7+).
    ///
    /// Returns [`crate::Status::NotAvailable`] if the session is streaming, does
    /// not support native batching, or the loaded library is older than C ABI 0.7.
    pub fn run_batch(&mut self, requests: &[&Request]) -> Result<Vec<TaskResult>> {
        const CALL: &str = "audiocpp_session_run_batch";
        require_abi(0, 7, CALL)?;
        if requests.is_empty() {
            // Still call into C so non-batch sessions report NotAvailable as specified.
            check(
                unsafe { sys::audiocpp_session_run_batch(self.ptr.as_ptr(), ptr::null(), 0, ptr::null_mut()) },
                CALL,
            )?;
            return Ok(Vec::new());
        }
        let req_ptrs: Vec<*const sys::audiocpp_request> = requests.iter().map(|r| r.as_ptr()).collect();
        let mut out_ptrs: Vec<*mut sys::audiocpp_result> = vec![ptr::null_mut(); requests.len()];
        // SAFETY: valid session, `req_ptrs` and `out_ptrs` both have length `requests.len()`.
        check(
            unsafe {
                sys::audiocpp_session_run_batch(
                    self.ptr.as_ptr(),
                    req_ptrs.as_ptr(),
                    req_ptrs.len(),
                    out_ptrs.as_mut_ptr(),
                )
            },
            CALL,
        )?;
        let mut results = Vec::with_capacity(out_ptrs.len());
        let mut missing = false;
        for ptr in out_ptrs {
            match NonNull::new(ptr) {
                Some(nn) => results.push(TaskResult::from_raw(nn)),
                None => missing = true,
            }
        }
        if missing {
            // `results` drops cleanly here so no handles leak.
            return Err(Error::null_handle(CALL));
        }
        Ok(results)
    }

    /// Executes `requests` as a single native offline batch, invoking `callback`
    /// synchronously for each item as soon as it completes (C ABI 0.7+).
    ///
    /// Items may complete out of order; `index` is the 0-based position in
    /// `requests`. Any panic in `callback` is caught across the FFI boundary and
    /// resumed once the C call returns.
    pub fn run_batch_with_callback<F>(&mut self, requests: &[&Request], callback: F) -> Result<()>
    where
        F: FnMut(usize, ResultView<'_>),
    {
        const CALL: &str = "audiocpp_session_run_batch_callback";
        require_abi(0, 7, CALL)?;
        let req_ptrs: Vec<*const sys::audiocpp_request> = requests.iter().map(|r| r.as_ptr()).collect();
        let req_ptr = if req_ptrs.is_empty() { ptr::null() } else { req_ptrs.as_ptr() };
        let mut ctx = BatchCallbackCtx { callback, panic: None };
        // SAFETY: `ctx` lives on the stack for the entire synchronous C call, and
        // `batch_result_trampoline` catches any panic before unwinding into C.
        let status = unsafe {
            sys::audiocpp_session_run_batch_callback(
                self.ptr.as_ptr(),
                req_ptr,
                req_ptrs.len(),
                Some(batch_result_trampoline::<F>),
                (&mut ctx as *mut BatchCallbackCtx<F>).cast(),
            )
        };
        if let Some(payload) = ctx.panic.take() {
            resume_unwind(payload);
        }
        check(status, CALL)
    }

    /// How a streaming session wants its input (chunk size) and gives its output.
    pub fn stream_policy(&self) -> Result<StreamPolicy> {
        StreamPolicy::query(self.ptr.as_ptr())
    }

    /// Registers a synchronous callback for streaming sessions that push events,
    /// such as TTS frame streaming (C ABI 0.5+).
    ///
    /// Panics inside `callback` are caught and never unwind across C. Call
    /// [`Session::clear_stream_event_callback`] to unregister it; dropping the
    /// session also clears it automatically.
    pub fn set_stream_event_callback<F>(&mut self, callback: F) -> Result<()>
    where
        F: FnMut(EventView<'_>) + Send + 'static,
    {
        const CALL: &str = "audiocpp_stream_set_event_callback";
        require_abi(0, 5, CALL)?;
        let mut boxed = Box::new(StreamCallbackBox { callback: Box::new(callback) });
        let user_data = (&mut *boxed as *mut StreamCallbackBox).cast::<c_void>();
        // SAFETY: `boxed` has a stable heap address; it is kept in `self.stream_callback`
        // only after registration succeeds, and cleared before dropping.
        check(
            unsafe {
                sys::audiocpp_stream_set_event_callback(self.ptr.as_ptr(), Some(stream_event_trampoline), user_data)
            },
            CALL,
        )?;
        self.stream_callback = Some(boxed);
        Ok(())
    }

    /// Clears any callback previously registered via [`Session::set_stream_event_callback`].
    pub fn clear_stream_event_callback(&mut self) -> Result<()> {
        const CALL: &str = "audiocpp_stream_set_event_callback";
        require_abi(0, 5, CALL)?;
        // SAFETY: passing NULL clears the sink before dropping the boxed closure.
        check(unsafe { sys::audiocpp_stream_set_event_callback(self.ptr.as_ptr(), None, ptr::null_mut()) }, CALL)?;
        self.stream_callback = None;
        Ok(())
    }

    /// Starts a stream (the session must be [`crate::Mode::Streaming`]). Any
    /// stream already in flight is reset.
    pub fn stream(&mut self, request: Option<&Request>) -> Result<Stream<'_>> {
        Stream::start(self, request)
    }

    pub(crate) fn as_ptr(&self) -> *mut sys::audiocpp_session {
        self.ptr.as_ptr()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Detach any outstanding `CancelHandle`s before freeing the C handle so a concurrent
        // `cancel()` call can never observe a dangling pointer.
        {
            let mut guard = self.live_ptr.lock().unwrap_or_else(|e| e.into_inner());
            *guard = None;
        }
        if self.stream_callback.is_some() && supports_abi(0, 5) {
            // SAFETY: clear the C callback pointer before freeing the session and
            // before dropping `self.stream_callback`.
            unsafe {
                let _ = sys::audiocpp_stream_set_event_callback(self.ptr.as_ptr(), None, ptr::null_mut());
            }
        }
        // SAFETY: we own the handle.
        unsafe { sys::audiocpp_session_free(self.ptr.as_ptr()) }
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session").field("family", &self.family()).finish()
    }
}
