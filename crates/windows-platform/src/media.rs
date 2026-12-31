//! Frame-paced hardware video playback for animated/video wallpapers.
//!
//! Pipeline (Direct3D 11 + Media Foundation):
//!
//! 1. `IMFSourceReader` decodes the file with the system hardware decoder
//!    (D3D11 device manager + NV12 output; Media Foundation falls back to its
//!    software decoder automatically when no hardware decoder is present).
//! 2. `ID3D11VideoProcessor` converts NV12 to RGB, scales and crops the frame
//!    to fill the host window (GPU work, no shaders).
//! 3. A DXGI flip-model swap chain presents the frame into the desktop host
//!    window.
//!
//! Because the app owns the presentation loop ([`VideoEngine::pump`]), we can
//! pace frames ourselves: the caller chooses a maximum presentation rate
//! ("smoothness", e.g. 60/30/24/15 FPS) and we drop frames between slots
//! instead of showing every decoded frame. Audio is played by a separate
//! audio-only `IMFMediaEngine` so sound, volume and mute keep working without
//! tying us to its fixed presentation rate.
//!
//! Threading: everything is created and used on the renderer's worker thread
//! that owns the host window. `pump` never blocks longer than one decoded
//! frame (a few milliseconds), and sleeps are done by the caller.

use std::ffi::c_void;
use std::io::Seek;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use windows::core::{implement, BSTR, Interface, PCWSTR};
use windows::Win32::Foundation::{HMODULE, HWND, RECT};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D10::ID3D10Multithread;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, ID3D11VideoContext,
    ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorInputView, ID3D11VideoProcessorOutputView,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
    D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
    D3D11_VIDEO_PROCESSOR_COLOR_SPACE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_PLAYBACK_NORMAL, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIAdapter, IDXGIDevice, IDXGIFactory2, IDXGISwapChain1, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Media::MediaFoundation::{
    IMFDXGIBuffer, IMFDXGIDeviceManager, IMFMediaBuffer, IMFMediaEngine, IMFMediaEngineClassFactory,
    IMFMediaEngineNotify, IMFMediaEngineNotify_Impl, IMFMediaType, IMFSample, IMFSourceReader,
    MFCreateAttributes, MFCreateDXGIDeviceManager, MFCreateMediaType, MFCreateSourceReaderFromURL,
    MFStartup, CLSID_MFMediaEngineClassFactory, MFSTARTUP_FULL, MFMediaType_Audio, MFMediaType_Video,
    MFVideoFormat_NV12, MF_MEDIA_ENGINE_AUDIOONLY, MF_MEDIA_ENGINE_CALLBACK,
    MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_REAL_TIME_MODE,
    MFVideoFormat_RGB32, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_MT_VIDEO_NOMINAL_RANGE, MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_D3D_MANAGER,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplaySettingsW, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::GetClientRect;

use crate::PlatformError;

/// `MF_VERSION` from mfapi.h: `MF_SDK_VERSION << 16 | MF_API_VERSION`.
const MF_VERSION: u32 = 0x0002_0070;
/// No FPS cap: present every frame as soon as it is due.
const UNLIMITED: u32 = 0;

/// Ask Windows for 1 ms timer resolution for the rest of the process.
///
/// The default Windows timer step is about 15.6 ms, which is longer than one
/// frame at 60 fps or higher. Without this, frame pacing on a 144/240 Hz
/// display is late and uneven (visible stutter).
pub fn enable_precise_timers() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        // SAFETY: timeBeginPeriod(1) is a plain WinMM call; 1 ms is valid.
        unsafe {
            let _ = windows::Win32::Media::timeBeginPeriod(1);
        }
    });
}

/// Refresh rate (Hz) of the DXGI output that contains `window`, or 60 Hz
/// when it cannot be read. Used to time presents against the display's
/// vertical blank.
///
/// # Safety
/// `window` must be a live window handle.
unsafe fn output_refresh_hz(adapter: &IDXGIAdapter, window: HWND) -> f64 {
    let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
    for index in 0..8u32 {
        let Ok(output) = adapter.EnumOutputs(index) else {
            break;
        };
        let Ok(desc) = output.GetDesc() else {
            continue;
        };
        if desc.Monitor == monitor {
            let mut mode = DEVMODEW {
                dmSize: core::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            let ok = EnumDisplaySettingsW(PCWSTR(desc.DeviceName.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode);
            if ok.as_bool() {
                let hz = mode.dmDisplayFrequency;
                if (20..=1000).contains(&hz) {
                    return hz as f64;
                }
            }
        }
    }
    60.0
}

/// Start Media Foundation once per process.
fn ensure_started() -> Result<(), PlatformError> {
    static STARTED: OnceLock<Result<(), String>> = OnceLock::new();
    let result = STARTED.get_or_init(|| {
        // SAFETY: MFStartup has no preconditions beyond being called before
        // any other Media Foundation API; MFSTARTUP_FULL initialises the
        // whole stack including the byte-stream handlers for local files.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.map_err(|err| err.to_string())
    });
    result.clone().map_err(PlatformError::Media)
}

/// COM callback for the audio-only engine: records errors for logging.
#[implement(IMFMediaEngineNotify)]
struct AudioNotify {
    error_code: Arc<AtomicI32>,
}

impl IMFMediaEngineNotify_Impl for AudioNotify_Impl {
    fn EventNotify(&self, event: u32, param1: usize, _param2: u32) -> windows::core::Result<()> {
        if event as i32 == MF_MEDIA_ENGINE_EVENT_ERROR.0 {
            self.error_code.store(param1 as i32, Ordering::Relaxed);
        }
        Ok(())
    }
}

/// Video processor objects sized for one input resolution.
struct Processor {
    input_width: u32,
    input_height: u32,
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
}

/// Live video playback session feeding the desktop host window `hwnd`.
pub struct VideoEngine {
    device: ID3D11Device,
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext,
    swapchain: IDXGISwapChain1,
    device_manager: IMFDXGIDeviceManager,
    out_width: u32,
    out_height: u32,

    url: String,
    /// Local file being played (used to read its codec for error messages).
    path: Option<std::path::PathBuf>,
    reader: Option<IMFSourceReader>,
    video_stream: u32,
    processor: Option<Processor>,

    /// Newest decoded frame not shown yet: (texture, presentation time in
    /// 100 ns units).
    pending: Option<(ID3D11Texture2D, i64)>,

    playing: bool,
    ended: bool,
    loop_playback: bool,
    rate: f64,
    fps_cap: u32,
    /// `D3D11_VIDEO_PROCESSOR_COLOR_SPACE` bits for the decoder output:
    /// BT.709 YCbCr matrix with the stream's own nominal range (default
    /// 16-235 limited range).
    input_color: u32,

    /// Wall-clock instant that corresponds to media time 0 on the current
    /// timeline (used to convert frame timestamps to "due" times).
    base: Instant,
    /// Media time elapsed when the playback was paused.
    paused_at: Duration,
    /// Earliest wall-clock instant at which the next frame may be presented.
    next_present: Instant,
    /// How long before a frame's media time it is handed to the display:
    /// half a display refresh period. The frame then waits in the flip queue
    /// and is shown at the next vertical blank, instead of racing the blank.
    present_lead: Duration,
    /// When the previous frame was presented (for the max-gap diagnostic).
    last_present_at: Option<Instant>,
    /// Longest gap between two presents since the last stats read.
    max_gap: Duration,
    /// Longest lateness of a present against its target time.
    max_late: Duration,

    audio: Option<IMFMediaEngine>,
    audio_error: Arc<AtomicI32>,
    /// True when the current file has an audio stream (the audio engine is
    /// only created for files that do).
    has_audio: bool,
    error: Option<String>,
    /// Number of frames presented to the desktop so far (diagnostics/tests).
    presented: u64,
    /// Time spent inside `ReadSample` (decode) since the last stats read.
    read_time: Duration,
    /// Time spent inside `Present` (wait for the display) since the last stats read.
    present_time: Duration,
    /// Frames decoded since the last stats read.
    decoded: u64,
    /// Last `Present` HRESULT (0 = ok, 0x087A0001 = occluded, ...).
    last_present: i32,
}

impl VideoEngine {
    /// Create the GPU pipeline for the host window `hwnd`.
    ///
    /// Call this on the thread that owns the window and controls playback.
    pub fn new(hwnd: isize) -> Result<Self, PlatformError> {
        if hwnd == 0 {
            return Err(PlatformError::Media(
                "no host window available for video rendering".into(),
            ));
        }
        ensure_started()?;

        // SAFETY: initialising COM on this thread is required before creating
        // COM objects. RPC_E_CHANGED_MODE means the thread already joined an
        // apartment, which is fine for our use.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }

        let window = HWND(hwnd as *mut c_void);
        let mut client = RECT::default();
        // SAFETY: `window` is a live window owned by the caller.
        unsafe { GetClientRect(window, &mut client)? };
        let out_width = (client.right - client.left).max(1) as u32;
        let out_height = (client.bottom - client.top).max(1) as u32;

        // SAFETY: standard D3D11 device creation. VIDEO_SUPPORT is required
        // for hardware decoding and the video processor; BGRA_SUPPORT lets
        // the video processor target a BGRA swap chain.
        let (device, video_device, video_context) = unsafe {
            let mut device: Option<ID3D11Device> = None;
            let mut context: Option<ID3D11DeviceContext> = None;
            let levels: [D3D_FEATURE_LEVEL; 2] = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE(null_mut()),
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT | D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device = device
                .ok_or_else(|| PlatformError::Media("D3D11CreateDevice returned no device".into()))?;
            let context = context.ok_or_else(|| {
                PlatformError::Media("D3D11CreateDevice returned no context".into())
            })?;
            // Media Foundation decodes on its own threads; the device must be
            // thread-safe before it is handed to the source reader.
            let multithread: ID3D10Multithread = device.cast()?;
            let _ = multithread.SetMultithreadProtected(true);
            let video_device: ID3D11VideoDevice = device.cast()?;
            let video_context: ID3D11VideoContext = context.cast()?;
            (device, video_device, video_context)
        };

        // SAFETY: a fresh DXGI device manager bound to our device.
        let (device_manager, reset_token) = unsafe {
            let mut token = 0u32;
            let mut manager: Option<IMFDXGIDeviceManager> = None;
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.ok_or_else(|| {
                PlatformError::Media("MFCreateDXGIDeviceManager returned no manager".into())
            })?;
            manager.ResetDevice(&device, token)?;
            (manager, token)
        };
        let _ = reset_token;

        // Lead time for presenting frames: half a display refresh period.
        // SAFETY: `device` and `window` are live; the helper only reads
        // adapter/output descriptions.
        let present_lead = unsafe {
            let dxgi_device: IDXGIDevice = device.cast()?;
            let adapter = dxgi_device.GetAdapter()?;
            let hz = output_refresh_hz(&adapter, window);
            Duration::from_secs_f64(0.5 / hz)
        };

        // SAFETY: the swap chain is created on our device for our window.
        let swapchain = unsafe {
            let dxgi_device: IDXGIDevice = device.cast()?;
            let adapter = dxgi_device.GetAdapter()?;
            let factory: IDXGIFactory2 = adapter.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: out_width,
                Height: out_height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: 0,
            };
            factory.CreateSwapChainForHwnd(&device, window, &desc, None, None)?
        };

        let audio_error = Arc::new(AtomicI32::new(0));
        let now = Instant::now();
        Ok(Self {
            device,
            video_device,
            video_context,
            swapchain,
            device_manager,
            out_width,
            out_height,
            url: String::new(),
            path: None,
            reader: None,
            video_stream: 0,
            processor: None,
            pending: None,
            playing: false,
            ended: false,
            loop_playback: true,
            rate: 1.0,
            fps_cap: UNLIMITED,
            input_color: 0x14,
            base: now,
            paused_at: Duration::ZERO,
            next_present: now,
            present_lead,
            last_present_at: None,
            max_gap: Duration::ZERO,
            max_late: Duration::ZERO,
            audio: None,
            audio_error,
            has_audio: false,
            error: None,
            presented: 0,
            read_time: Duration::ZERO,
            present_time: Duration::ZERO,
            decoded: 0,
            last_present: 0,
        })
    }

    /// Load a local media file. Playback starts on [`VideoEngine::play`].
    pub fn open(&mut self, path: &Path) -> Result<(), PlatformError> {
        let url = file_url(path)?;
        self.url = url.clone();
        self.path = Some(path.to_path_buf());
        self.restart_reader()?;
        // The audio-only engine rejects files without a sound track (error 4),
        // so only create it when the file really has an audio stream.
        self.audio = if self.has_audio {
            self.create_audio_engine(&url)
                .inspect_err(|err| {
                    tracing::warn!(%err, "audio engine unavailable; video will play muted");
                })
                .ok()
        } else {
            tracing::debug!("video has no audio stream; playing silently");
            None
        };
        Ok(())
    }

    /// Build the audio-only engine that plays the soundtrack.
    fn create_audio_engine(&self, url: &str) -> Result<IMFMediaEngine, PlatformError> {
        // SAFETY: documented creation sequence for an audio-only engine (no
        // playback window is set, so it never renders video).
        unsafe {
            self.audio_error.store(0, Ordering::Relaxed);
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 1)?;
            let attributes = attributes.ok_or_else(|| {
                PlatformError::Media("MFCreateAttributes returned no object".into())
            })?;
            let notify = AudioNotify {
                error_code: self.audio_error.clone(),
            };
            let notify: windows::core::IUnknown = notify.into();
            attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_ALL)?;
            let engine: IMFMediaEngine = factory.CreateInstance(
                MF_MEDIA_ENGINE_AUDIOONLY.0 as u32 | MF_MEDIA_ENGINE_REAL_TIME_MODE.0 as u32,
                &attributes,
            )?;
            let source = BSTR::from(url);
            engine.SetSource(&source)?;
            engine.SetAutoPlay(false)?;
            engine.SetLoop(self.loop_playback)?;
            Ok(engine)
        }
    }

    /// (Re)build the source reader for the current file and reset the
    /// timeline to the beginning.
    fn restart_reader(&mut self) -> Result<(), PlatformError> {
        // SAFETY: attributes + source reader creation follow the documented
        // order: attach the D3D device manager, then open the URL.
        unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 1)?;
            let attributes = attributes.ok_or_else(|| {
                PlatformError::Media("MFCreateAttributes returned no object".into())
            })?;
            attributes.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &self.device_manager)?;

            let url_wide: Vec<u16> = self.url.encode_utf16().chain(std::iter::once(0)).collect();
            let path = self.path.as_deref();
            let reader = MFCreateSourceReaderFromURL(PCWSTR(url_wide.as_ptr()), &attributes)
                .map_err(|err| describe_media_error(err, path))?;

            // Find the first video stream and disable audio/video others so
            // the reader never decodes sound (the audio engine handles it).
            let mut video_stream = None;
            let mut has_audio = false;
            let mut nominal_range = 0u32;
            for index in 0..16u32 {
                let native = match reader.GetNativeMediaType(index, 0) {
                    Ok(media_type) => media_type,
                    Err(_) => break,
                };
                let major = native.GetGUID(&MF_MT_MAJOR_TYPE)?;
                if major == MFMediaType_Video {
                    if video_stream.is_none() {
                        video_stream = Some(index);
                        // MFNominalRange: 1 = 0-255 (full), 2 = 16-235 (limited).
                        nominal_range = native
                            .GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE)
                            .unwrap_or(0);
                    } else {
                        let _ = reader.SetStreamSelection(index, false);
                    }
                } else {
                    if major == MFMediaType_Audio {
                        has_audio = true;
                    }
                    let _ = reader.SetStreamSelection(index, false);
                }
            }
            let video_stream = video_stream.ok_or_else(|| {
                PlatformError::Media("the file has no video stream".into())
            })?;

            // Decoded frames arrive as NV12 textures on our D3D11 device.
            let media_type: IMFMediaType = MFCreateMediaType()?;
            media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            media_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            reader
                .SetCurrentMediaType(video_stream, None, &media_type)
                .map_err(|err| describe_media_error(err, path))?;

            if nominal_range == 0 {
                if let Ok(current) = reader.GetCurrentMediaType(video_stream) {
                    nominal_range = current
                        .GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE)
                        .unwrap_or(0);
                }
            }
            // D3D11_VIDEO_PROCESSOR_COLOR_SPACE: YCbCr_Matrix bit 2 set =
            // BT.709, Nominal_Range (bits 4-5) 1 = 16-235, 2 = 0-255.
            let d3d_range = if nominal_range == 1 { 2u32 } else { 1u32 };
            self.input_color = (d3d_range << 4) | 0x04;

            self.reader = Some(reader);
            self.video_stream = video_stream;
            self.has_audio = has_audio;
            self.pending = None;
            let now = Instant::now();
            self.base = now;
            self.next_present = now;
            self.paused_at = Duration::ZERO;
            self.ended = false;
            Ok(())
        }
    }

    pub fn play(&mut self) -> Result<(), PlatformError> {
        if self.playing {
            return Ok(());
        }
        let now = Instant::now();
        // Resume the timeline where it was paused.
        self.base = now.checked_sub(self.paused_at).unwrap_or(now);
        self.next_present = now;
        self.playing = true;
        if let Some(audio) = &self.audio {
            // SAFETY: valid COM interface owned by `self`.
            let _ = unsafe { audio.Play() };
        }
        Ok(())
    }

    pub fn pause(&mut self) -> Result<(), PlatformError> {
        if !self.playing {
            return Ok(());
        }
        let now = Instant::now();
        self.paused_at = now.saturating_duration_since(self.base);
        self.playing = false;
        if let Some(audio) = &self.audio {
            let _ = unsafe { audio.Pause() };
        }
        Ok(())
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Volume as 0..=100.
    pub fn set_volume(&mut self, volume: u8) -> Result<(), PlatformError> {
        let value = (volume.min(100) as f64) / 100.0;
        if let Some(audio) = &self.audio {
            let _ = unsafe { audio.SetVolume(value) };
        }
        Ok(())
    }

    pub fn set_muted(&mut self, muted: bool) -> Result<(), PlatformError> {
        if let Some(audio) = &self.audio {
            let _ = unsafe { audio.SetMuted(muted) };
        }
        Ok(())
    }

    pub fn set_loop(&mut self, loop_playback: bool) -> Result<(), PlatformError> {
        self.loop_playback = loop_playback;
        if let Some(audio) = &self.audio {
            let _ = unsafe { audio.SetLoop(loop_playback) };
        }
        Ok(())
    }

    /// Playback speed multiplier (1.0 = normal).
    pub fn set_playback_rate(&mut self, rate: f64) -> Result<(), PlatformError> {
        if !(0.25..=4.0).contains(&rate) {
            return Err(PlatformError::Media(format!(
                "playback rate {rate} is outside the supported range 0.25..=4.0"
            )));
        }
        self.rate = rate;
        if let Some(audio) = &self.audio {
            let _ = unsafe { audio.SetPlaybackRate(rate) };
        }
        Ok(())
    }

    /// Maximum presentation rate in frames per second; `None` presents every
    /// frame of the source ("original").
    pub fn set_fps(&mut self, fps: Option<u32>) {
        self.fps_cap = match fps {
            Some(fps) if fps > 0 => fps.clamp(1, 240),
            _ => UNLIMITED,
        };
        // Apply the new cadence from now on.
        self.next_present = Instant::now();
    }

    /// Media Foundation playback error code, if one was reported.
    pub fn error_code(&self) -> Option<i32> {
        if !self.has_audio {
            return None;
        }
        let code = self.audio_error.load(Ordering::Relaxed);
        (code != 0).then_some(code)
    }

    /// A fatal playback error, if the video pipeline failed.
    pub fn last_error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// True after the video reached its end (only when looping is off).
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// Frames presented to the desktop since the engine was created.
    pub fn frames_presented(&self) -> u64 {
        self.presented
    }

    /// Take the timing counters since the previous call:
    /// (frames presented, frames decoded, decode time, present time,
    /// last Present HRESULT, longest gap between presents, longest present
    /// lateness against the planned time).
    pub fn take_stats(&mut self) -> (u64, u64, Duration, Duration, i32, Duration, Duration) {
        let decoded = self.decoded;
        let read = self.read_time;
        let present = self.present_time;
        self.decoded = 0;
        self.read_time = Duration::ZERO;
        self.present_time = Duration::ZERO;
        let frames = self.presented;
        self.presented = 0;
        let gap = core::mem::take(&mut self.max_gap);
        let late = core::mem::take(&mut self.max_late);
        (frames, decoded, read, present, self.last_present, gap, late)
    }

    /// Time until the next frame should be presented (or decoded). The worker
    /// sleeps this long instead of polling at a fixed interval, so frame
    /// timing stays exact on high-refresh displays.
    pub fn next_wait(&self) -> Duration {
        if !self.playing || self.error.is_some() {
            return Duration::from_millis(100);
        }
        let now = Instant::now();
        match &self.pending {
            None => Duration::ZERO,
            Some((_, pts)) => {
                let due = self.present_due(*pts);
                if due > now {
                    due - now
                } else if now < self.next_present {
                    self.next_present - now
                } else {
                    Duration::ZERO
                }
            }
        }
    }

    /// Advance playback: decode, drop or present frames according to the
    /// current frame-rate cap. Call this often (a few milliseconds apart);
    /// it blocks at most for one decoded frame.
    pub fn pump(&mut self) {
        if !self.playing || self.error.is_some() {
            return;
        }
        // Bounded work per call so commands stay responsive.
        for _ in 0..32 {
            let now = Instant::now();

            // Make sure we hold a decoded frame.
            let Some((_, pts)) = &self.pending else {
                if !self.read_next() {
                    return;
                }
                continue;
            };
            let pts = *pts;

            // Never show a frame before its present time.
            if now < self.present_due(pts) {
                return;
            }

            // Due and a cadence slot is open: present it.
            if now >= self.next_present {
                let (texture, _) = self.pending.take().expect("pending checked above");
                let late = now.saturating_duration_since(self.present_due(pts));
                if late > self.max_late {
                    self.max_late = late;
                }
                if let Some(previous) = self.last_present_at {
                    let gap = now.saturating_duration_since(previous);
                    if gap > self.max_gap {
                        self.max_gap = gap;
                    }
                }
                self.last_present_at = Some(now);
                if let Err(err) = self.present(&texture) {
                    self.fail(err);
                    return;
                }
                self.next_present = if self.fps_cap == UNLIMITED {
                    now
                } else {
                    // Keep a steady cadence from the previous slot instead of
                    // adding drift after each (vsynced) present.
                    let interval = Duration::from_secs_f64(1.0 / self.fps_cap as f64);
                    let scheduled = self.next_present + interval;
                    if scheduled < now {
                        now + interval
                    } else {
                        scheduled
                    }
                };
                continue;
            }

            // Frame is due but the next cadence slot is later (FPS cap): read
            // newer due frames so the slot shows the latest one instead of
            // falling behind.
            if self.fps_cap != UNLIMITED {
                if !self.read_next() {
                    return;
                }
            } else {
                return;
            }
        }
    }

    fn fail(&mut self, message: String) {
        tracing::error!(%message, "video playback failed");
        self.error = Some(message);
        self.playing = false;
    }

    /// Wall-clock time at which a frame with timestamp `pts` (100 ns units)
    /// becomes due.
    fn due_at(&self, pts: i64) -> Instant {
        let seconds = (pts.max(0) as f64) / 10_000_000.0 / self.rate.max(0.01);
        self.base + Duration::from_secs_f64(seconds)
    }

    /// Wall-clock time at which a frame with timestamp `pts` is handed to
    /// the display: its media time minus the present lead (half a refresh
    /// period). The present lands in the middle of a display interval, so
    /// small wake-up jitter never flips a frame to the next vertical blank.
    fn present_due(&self, pts: i64) -> Instant {
        let due = self.due_at(pts);
        due.checked_sub(self.present_lead).unwrap_or(due)
    }

    /// Read and decode one frame into `pending`. Returns false when playback
    /// ended, looped into a fresh reader, or failed.
    fn read_next(&mut self) -> bool {
        let Some(reader) = self.reader.clone() else {
            return false;
        };
        for _ in 0..16 {
            let mut flags = 0u32;
            let mut timestamp = 0i64;
            let mut sample: Option<IMFSample> = None;
            let mut actual_stream = 0u32;
            let read_started = Instant::now();
            // SAFETY: synchronous read; `sample` receives a new reference.
            let result = unsafe {
                reader.ReadSample(
                    self.video_stream,
                    0,
                    Some(&mut actual_stream),
                    Some(&mut flags),
                    Some(&mut timestamp),
                    Some(&mut sample),
                )
            };
            self.read_time += read_started.elapsed();
            if let Err(err) = result {
                self.fail(format!("video decode failed: {err}"));
                return false;
            }

            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                if self.loop_playback {
                    // Restart from the beginning with a fresh reader. An
                    // in-place seek (SetCurrentPosition) stalled the decoder
                    // after the seam, so reopen instead.
                    self.pending = None;
                    if let Err(err) = self.restart_reader() {
                        self.fail(err.to_string());
                        return false;
                    }
                    return true;
                }
                self.ended = true;
                self.playing = false;
                if let Some(audio) = &self.audio {
                    let _ = unsafe { audio.Pause() };
                }
                return false;
            }

            if let Some(sample) = sample {
                match texture_from_sample(&sample) {
                    Ok(texture) => {
                        // Dropping the previous pending texture releases the
                        // decoder surface back to its pool.
                        self.decoded += 1;
                        self.pending = Some((texture, timestamp));
                        return true;
                    }
                    Err(message) => {
                        self.fail(message);
                        return false;
                    }
                }
            }
        }
        true
    }

    /// Blit `texture` into the swap chain back buffer and present it.
    fn present(&mut self, texture: &ID3D11Texture2D) -> Result<(), String> {
        // SAFETY: all handles are COM interfaces owned by `self` or the
        // decoded sample, used on the thread that created them.
        unsafe {
            let mut desc: windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE2D_DESC =
                core::mem::zeroed();
            texture.GetDesc(&mut desc);
            let (in_w, in_h) = (desc.Width, desc.Height);
            self.ensure_processor(in_w, in_h)
                .map_err(|err| err.to_string())?;
            let processor = self
                .processor
                .as_ref()
                .ok_or_else(|| "video processor missing".to_string())?;

            // Input view for this decoded frame.
            let input_desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                FourCC: 0,
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV {
                        MipSlice: 0,
                        ArraySlice: 0,
                    },
                },
            };
            let mut input_view: Option<ID3D11VideoProcessorInputView> = None;
            self.video_device
                .CreateVideoProcessorInputView(
                    texture,
                    &processor.enumerator,
                    &input_desc,
                    Some(&mut input_view),
                )
                .map_err(|err| format!("video input view failed: {err}"))?;
            let input_view = input_view
                .ok_or_else(|| "video input view was not created".to_string())?;

            // Output view on the current back buffer.
            let back_buffer: ID3D11Texture2D = self
                .swapchain
                .GetBuffer(0)
                .map_err(|err| format!("back buffer unavailable: {err}"))?;
            let output_desc = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            };
            let mut output_view: Option<ID3D11VideoProcessorOutputView> = None;
            self.video_device
                .CreateVideoProcessorOutputView(
                    &back_buffer,
                    &processor.enumerator,
                    &output_desc,
                    Some(&mut output_view),
                )
                .map_err(|err| format!("video output view failed: {err}"))?;
            let output_view = output_view
                .ok_or_else(|| "video output view was not created".to_string())?;

            // Fill the window: crop the source to the window's aspect ratio.
            let source_rect = cover_rect(in_w, in_h, self.out_width, self.out_height);
            let target_rect = RECT {
                left: 0,
                top: 0,
                right: self.out_width as i32,
                bottom: self.out_height as i32,
            };
            let video = &processor.processor;
            self.video_context
                .VideoProcessorSetStreamSourceRect(video, 0, true, Some(&source_rect));
            self.video_context
                .VideoProcessorSetOutputTargetRect(video, true, Some(&target_rect));
            // Input is BT.709 YCbCr in the stream's own range (usually
            // 16-235 limited), output is full-range RGB (0-255) — the driver
            // then expands the range correctly and the picture is not washed
            // out. Let the driver's "auto processing" (which may add extra
            // sharpening/noise filters) stay off so the frame is untouched.
            let input_color = D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
                _bitfield: self.input_color,
            };
            self.video_context
                .VideoProcessorSetStreamColorSpace(video, 0, &input_color);
            self.video_context
                .VideoProcessorSetStreamAutoProcessingMode(video, 0, false);
            let output_color = D3D11_VIDEO_PROCESSOR_COLOR_SPACE {
                _bitfield: 0x20, // RGB full range 0-255 (RGB_Range bit clear)
            };
            self.video_context
                .VideoProcessorSetOutputColorSpace(video, &output_color);

            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                OutputIndex: 0,
                InputFrameOrField: 0,
                PastFrames: 0,
                FutureFrames: 0,
                ppPastSurfaces: null_mut(),
                pInputSurface: core::mem::ManuallyDrop::new(Some(input_view)),
                ppFutureSurfaces: null_mut(),
                ppPastSurfacesRight: null_mut(),
                pInputSurfaceRight: core::mem::ManuallyDrop::new(None),
                ppFutureSurfacesRight: null_mut(),
            };
            let blt = self
                .video_context
                .VideoProcessorBlt(video, &output_view, 0, core::slice::from_ref(&stream));
            // `pInputSurface` is ManuallyDrop inside the struct; release our
            // reference explicitly to keep the COM ref count balanced.
            core::mem::ManuallyDrop::drop(&mut stream.pInputSurface);
            blt.map_err(|err| format!("video blit failed: {err}"))?;

            // Present with vsync; paced by `pump`, so at most fps_cap calls/s.
            let present_started = Instant::now();
            let result = self.swapchain.Present(1, DXGI_PRESENT(0));
            self.present_time += present_started.elapsed();
            self.last_present = result.0;
            self.presented = self.presented.saturating_add(1);
        }
        Ok(())
    }

    /// Create (or reuse) the video processor for an input resolution.
    fn ensure_processor(&mut self, in_w: u32, in_h: u32) -> Result<(), PlatformError> {
        if let Some(p) = &self.processor {
            if p.input_width == in_w && p.input_height == in_h {
                return Ok(());
            }
        }
        // SAFETY: plain COM factory calls on our own video device.
        unsafe {
            let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
                InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
                InputFrameRate: DXGI_RATIONAL {
                    Numerator: 60,
                    Denominator: 1,
                },
                InputWidth: in_w,
                InputHeight: in_h,
                OutputFrameRate: DXGI_RATIONAL {
                    Numerator: 60,
                    Denominator: 1,
                },
                OutputWidth: self.out_width,
                OutputHeight: self.out_height,
                Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
            };
            let enumerator = self
                .video_device
                .CreateVideoProcessorEnumerator(&content)?;
            let processor = self.video_device.CreateVideoProcessor(&enumerator, 0)?;
            self.processor = Some(Processor {
                input_width: in_w,
                input_height: in_h,
                enumerator,
                processor,
            });
        }
        Ok(())
    }

    /// Stop playback and release the decoder, renderer and audio engine.
    pub fn shutdown(mut self) {
        self.playing = false;
        if let Some(audio) = self.audio.take() {
            // SAFETY: `self` owns the interface reference.
            unsafe {
                let _ = audio.Shutdown();
            }
        }
    }
}

impl Drop for VideoEngine {
    fn drop(&mut self) {
        let _ = &self.device;
    }
}

/// One decoded video frame in RGBA order (used for library thumbnails).
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decode one frame near `at_ms` milliseconds of a video file into a CPU
/// bitmap. Runs through Media Foundation's software path (no GPU or window),
/// so it works on any file Windows can play.
pub fn capture_video_frame(path: &Path, at_ms: u64) -> Result<VideoFrame, PlatformError> {
    ensure_started()?;
    let url = file_url(path)?;
    // SAFETY: documented source-reader sequence on this thread; all objects
    // stay alive until the function returns.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let mut attributes = None;
        MFCreateAttributes(&mut attributes, 1)?;
        let attributes = attributes.ok_or_else(|| {
            PlatformError::Media("MFCreateAttributes returned no object".into())
        })?;
        // Lets the reader insert its converter to RGB32.
        attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;

        let url_wide: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        let reader = MFCreateSourceReaderFromURL(PCWSTR(url_wide.as_ptr()), &attributes)?;

        let mut video_stream = None;
        for index in 0..16u32 {
            let native = match reader.GetNativeMediaType(index, 0) {
                Ok(media_type) => media_type,
                Err(_) => break,
            };
            let major = native.GetGUID(&MF_MT_MAJOR_TYPE)?;
            if major == MFMediaType_Video && video_stream.is_none() {
                video_stream = Some(index);
            } else {
                let _ = reader.SetStreamSelection(index, false);
            }
        }
        let video_stream = video_stream.ok_or_else(|| {
            PlatformError::Media("the file has no video stream".into())
        })?;

        let media_type: IMFMediaType = MFCreateMediaType()?;
        media_type.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        media_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        reader.SetCurrentMediaType(video_stream, None, &media_type)?;

        // Read up to `at_ms`; avoid the very first frames (often black or a
        // fade-in). Fall back to the last frame seen if the clip is shorter.
        let target = (at_ms as i64) * 10_000;
        let mut chosen: Option<IMFSample> = None;
        let mut last: Option<IMFSample> = None;
        for _ in 0..600 {
            let mut flags = 0u32;
            let mut timestamp = 0i64;
            let mut sample: Option<IMFSample> = None;
            let mut actual_stream = 0u32;
            reader.ReadSample(
                video_stream,
                0,
                Some(&mut actual_stream),
                Some(&mut flags),
                Some(&mut timestamp),
                Some(&mut sample),
            )?;
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                break;
            }
            if let Some(sample) = sample {
                if actual_stream == video_stream {
                    if timestamp >= target {
                        chosen = Some(sample);
                        break;
                    }
                    last = Some(sample);
                }
            }
        }
        let sample = chosen.or(last).ok_or_else(|| {
            PlatformError::Media("could not decode a video frame".into())
        })?;

        let current = reader.GetCurrentMediaType(video_stream)?;
        let frame_size = current.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let width = (frame_size >> 32) as u32;
        let height = (frame_size & 0xFFFF_FFFF) as u32;
        if width == 0 || height == 0 {
            return Err(PlatformError::Media("decoded frame has no size".into()));
        }
        // Negative stride means the rows are stored bottom-up.
        let stride = current
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map(|raw| raw as i32)
            .unwrap_or(width as i32 * 4);

        let buffer: IMFMediaBuffer = sample.ConvertToContiguousBuffer()?;
        let mut data: *mut u8 = null_mut();
        let mut current_len = 0u32;
        let locked = buffer.Lock(&mut data, None, Some(&mut current_len));
        if let Err(err) = locked {
            return Err(PlatformError::Media(format!(
                "could not read decoded frame: {err}"
            )));
        }
        let result = (|| {
            if data.is_null() {
                return Err(PlatformError::Media(
                    "decoder returned an empty frame".into(),
                ));
            }
            let bytes = core::slice::from_raw_parts(data, current_len as usize);
            let row_bytes = width as usize * 4;
            let abs_stride = stride.unsigned_abs() as usize;
            if abs_stride < row_bytes {
                return Err(PlatformError::Media("unexpected frame stride".into()));
            }
            let mut rgba = vec![0u8; row_bytes * height as usize];
            for y in 0..height as usize {
                let src_row = if stride >= 0 {
                    y
                } else {
                    height as usize - 1 - y
                };
                let start = src_row * abs_stride;
                if start + row_bytes > bytes.len() {
                    break;
                }
                let src = &bytes[start..start + row_bytes];
                let dst = &mut rgba[y * row_bytes..(y + 1) * row_bytes];
                for x in 0..width as usize {
                    dst[x * 4] = src[x * 4 + 2];
                    dst[x * 4 + 1] = src[x * 4 + 1];
                    dst[x * 4 + 2] = src[x * 4];
                    dst[x * 4 + 3] = 255;
                }
            }
            Ok(VideoFrame {
                width,
                height,
                rgba,
            })
        })();
        let _ = buffer.Unlock();
        result
    }
}

/// Video codec name for the sample-entry fourcc codes used by MP4 and WebM.
fn codec_name_for_fourcc(fourcc: &[u8; 4]) -> Option<&'static str> {
    match fourcc {
        b"avc1" | b"avc3" => Some("H.264"),
        b"hvc1" | b"hev1" => Some("HEVC (H.265)"),
        b"av01" => Some("AV1"),
        b"vp09" => Some("VP9"),
        b"vp08" => Some("VP8"),
        b"mp4v" => Some("MPEG-4 Part 2"),
        _ => None,
    }
}

/// Best-effort codec name of the first video stream in `path`, read from the
/// file's own headers (WebM `CodecID` or MP4 `stsd` sample entry). `None` when
/// the container is not recognised. Only used to build a helpful error message.
pub fn detect_video_codec(path: &Path) -> Option<&'static str> {
    // WebM/Matroska: the video CodecID is an ASCII string near the start.
    if let Ok(mut file) = std::fs::File::open(path) {
        let mut head = vec![0u8; 128 * 1024];
        let n = std::io::Read::read(&mut file, &mut head).unwrap_or(0);
        head.truncate(n);
        for (needle, name) in [
            (&b"V_VP9"[..], "VP9"),
            (&b"V_AV1"[..], "AV1"),
            (&b"V_VP8"[..], "VP8"),
            (&b"V_MPEGH/ISO/HEVC"[..], "HEVC (H.265)"),
            (&b"V_MPEG4/ISO/AVC"[..], "H.264"),
        ] {
            if head.windows(needle.len()).any(|w| w == needle) {
                return Some(name);
            }
        }
    }
    // MP4/MOV: the first entry of the video sample description (`stsd`).
    // `stsd` has 8 bytes of header data before the entry, and the entry has a
    // 4-byte size before its 4-byte format code: format sits 16 bytes after
    // the `stsd` type name.
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let mut offset = 0u64;
    let mut chunk = vec![0u8; 1 << 20];
    while offset < len {
        file.seek(std::io::SeekFrom::Start(offset)).ok()?;
        let want = chunk.len().min((len - offset) as usize);
        let n = std::io::Read::read(&mut file, &mut chunk[..want]).unwrap_or(0);
        if n < 20 {
            break;
        }
        let data = &chunk[..n];
        let mut from = 0usize;
        while let Some(pos) = data[from..].windows(4).position(|w| w == b"stsd") {
            let entry = from + pos + 16;
            if entry + 4 > n {
                break;
            }
            let fourcc: [u8; 4] = [data[entry], data[entry + 1], data[entry + 2], data[entry + 3]];
            if let Some(name) = codec_name_for_fourcc(&fourcc) {
                return Some(name);
            }
            from = from + pos + 4;
        }
        if n < want {
            break;
        }
        // Keep 19 bytes of overlap so a header split across chunks is found.
        offset += (n as u64) - 19;
    }
    None
}

/// Turn a Media Foundation failure into a clear message for the user.
/// `0xC00D5212` (MF_E_TOPO_CODEC_NOT_FOUND) means Windows has no decoder for
/// the file's video codec, for example HEVC or AV1 without the Microsoft
/// Store extension (or any codec on Windows 'N' without the Media Feature
/// Pack).
fn describe_media_error(err: windows::core::Error, path: Option<&Path>) -> PlatformError {
    if err.code().0 as u32 == 0xC00D_5212 {
        let codec = path.and_then(detect_video_codec);
        let what = match codec {
            Some(name) => format!("This video uses {name}."),
            None => "This video uses a codec that this PC cannot decode.".to_string(),
        };
        let hint = match codec {
            Some("HEVC (H.265)") => {
                "Install \"HEVC Video Extensions\" from the Microsoft Store, or use an H.264 video."
            }
            Some("AV1") => {
                "Install \"AV1 Video Extension\" from the Microsoft Store, or use an H.264 video."
            }
            Some("VP9" | "VP8") => {
                "Install \"Web Media Extensions\" from the Microsoft Store, or use an H.264 video."
            }
            _ => {
                "Install the missing codec from the Microsoft Store (HEVC Video Extensions, AV1 Video Extension or Web Media Extensions), or use an H.264 video."
            }
        };
        return PlatformError::Media(format!(
            "{what} {hint} On Windows 'N' editions, install the Media Feature Pack. (0xC00D5212)"
        ));
    }
    PlatformError::Win32(err)
}

/// Pull the decoded D3D11 texture out of a source-reader sample.
fn texture_from_sample(sample: &IMFSample) -> Result<ID3D11Texture2D, String> {
    // SAFETY: the sample owns its buffer; the DXGI buffer exposes the
    // decoder's texture with a reference we take via GetResource.
    unsafe {
        let buffer: IMFMediaBuffer = sample
            .GetBufferByIndex(0)
            .map_err(|err| format!("decoded frame has no buffer: {err}"))?;
        let dxgi_buffer: IMFDXGIBuffer = buffer
            .cast()
            .map_err(|err| format!("decoded frame is not a GPU texture: {err}"))?;
        let mut raw: *mut c_void = null_mut();
        dxgi_buffer
            .GetResource(&ID3D11Texture2D::IID, &mut raw)
            .map_err(|err| format!("could not access decoded texture: {err}"))?;
        if raw.is_null() {
            return Err("decoder returned an empty texture".into());
        }
        Ok(ID3D11Texture2D::from_raw(raw))
    }
}

/// Source rectangle (in pixels) that crops `in_w × in_h` to the aspect ratio
/// of `out_w × out_h`, centred — the "fill" positioning mode.
fn cover_rect(in_w: u32, in_h: u32, out_w: u32, out_h: u32) -> RECT {
    if in_w == 0 || in_h == 0 || out_w == 0 || out_h == 0 {
        return RECT {
            left: 0,
            top: 0,
            right: in_w as i32,
            bottom: in_h as i32,
        };
    }
    let in_aspect = in_w as f64 / in_h as f64;
    let out_aspect = out_w as f64 / out_h as f64;
    if in_aspect > out_aspect {
        // Input is wider: crop the sides.
        let crop_w = (in_h as f64 * out_aspect).round() as i32;
        let left = ((in_w as i32) - crop_w) / 2;
        RECT {
            left,
            top: 0,
            right: left + crop_w,
            bottom: in_h as i32,
        }
    } else {
        // Input is taller: crop top and bottom.
        let crop_h = (in_w as f64 / out_aspect).round() as i32;
        let top = ((in_h as i32) - crop_h) / 2;
        RECT {
            left: 0,
            top,
            right: in_w as i32,
            bottom: top + crop_h,
        }
    }
}

/// Convert a local path into a `file:///` URL that Media Foundation accepts.
///
/// Canonicalisation also resolves relative paths and verifies the file
/// exists; the `\\?\` verbatim prefix Windows adds is stripped because the
/// byte-stream handler does not accept it.
pub fn file_url(path: &Path) -> Result<String, PlatformError> {
    let absolute = std::fs::canonicalize(path).map_err(PlatformError::Io)?;
    let text = absolute.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let mut url = String::from("file:///");
    for ch in text.chars() {
        match ch {
            '\\' => url.push('/'),
            ' ' => url.push_str("%20"),
            '#' => url.push_str("%23"),
            '%' => url.push_str("%25"),
            '?' => url.push_str("%3F"),
            _ => url.push(ch),
        }
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_url_has_forward_slashes_and_escapes_spaces() {
        let dir = std::env::temp_dir().join("cloudy media test");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("my clip #1.mp4");
        std::fs::write(&file, b"not a real video").unwrap();

        let url = file_url(&file).unwrap();
        assert!(url.starts_with("file:///"), "unexpected url: {url}");
        assert!(!url.contains('\\'), "backslashes must be converted: {url}");
        assert!(!url.contains("%5C"), "no verbatim prefix escape: {url}");
        assert!(url.ends_with("/my%20clip%20%231.mp4"), "unexpected url: {url}");

        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn missing_file_is_an_io_error() {
        let err = file_url(Path::new(r"C:\definitely\not\here.mp4")).unwrap_err();
        assert!(matches!(err, PlatformError::Io(_)));
    }

    #[test]
    fn detects_codec_from_fake_mp4_and_webm_headers() {
        let dir = std::env::temp_dir().join("cloudy codec test");
        let _ = std::fs::create_dir_all(&dir);

        let mp4 = dir.join("hevc.bin");
        let mut data = vec![0u8; 4];
        data.extend_from_slice(b"stsd");
        data.extend_from_slice(&[0u8; 12]);
        data.extend_from_slice(b"hvc1");
        std::fs::write(&mp4, &data).unwrap();
        assert_eq!(detect_video_codec(&mp4), Some("HEVC (H.265)"));

        let webm = dir.join("av1.bin");
        std::fs::write(&webm, b"\x1a\x45\xdf\xa3...V_AV1...").unwrap();
        assert_eq!(detect_video_codec(&webm), Some("AV1"));

        let unknown = dir.join("plain.bin");
        std::fs::write(&unknown, b"not a video").unwrap();
        assert_eq!(detect_video_codec(&unknown), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn engine_requires_a_window() {
        assert!(matches!(
            VideoEngine::new(0),
            Err(PlatformError::Media(_))
        ));
    }

    #[test]
    fn cover_rect_crops_wider_input_on_the_sides() {
        // 1920x1080 (16:9) into 1920x1200 (16:10): crop the sides.
        let rect = cover_rect(1920, 1080, 1920, 1200);
        assert_eq!(rect.top, 0);
        assert_eq!(rect.bottom, 1080);
        let width = rect.right - rect.left;
        assert!((width - 1728).abs() <= 1, "crop width was {width}");
        assert_eq!(rect.left, (1920 - width) / 2);
    }

    #[test]
    fn cover_rect_crops_taller_input_on_top_and_bottom() {
        // 1080x1920 (9:16) into 1920x1080 (16:9): crop top and bottom.
        let rect = cover_rect(1080, 1920, 1920, 1080);
        assert_eq!(rect.left, 0);
        assert_eq!(rect.right, 1080);
        let height = rect.bottom - rect.top;
        assert!((height - 608).abs() <= 1, "crop height was {height}");
    }

    #[test]
    fn cover_rect_matching_aspect_is_full_frame() {
        let rect = cover_rect(1920, 1080, 1280, 720);
        assert_eq!(
            (rect.left, rect.top, rect.right, rect.bottom),
            (0, 0, 1920, 1080)
        );
    }
}
