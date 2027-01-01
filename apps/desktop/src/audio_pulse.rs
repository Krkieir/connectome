//! System-wide audio beat & spectrum analyzer for the home-page brain visualization.
//!
//! - Windows: WASAPI shared-mode loopback on the default render endpoint (zero extra crates,
//!   captures any audio played by any app or media file on the machine with no permission prompt).
//! - Linux: PulseAudio / PipeWire-Pulse monitor capture via `parec` (zero extra crates,
//!   reusing the shared `AudioAnalyzer` and emitting the same `audio-pulse` event).
//! - Android: delegates to `app.connectome.desktop.AudioPulsePlugin` (global output-mix
//!   `Visualizer(0)` emitting `connectome-audio-pulse` DOM events to the WebView).
//! - macOS: pending parity implementation (currently a no-op stub).

use serde::Serialize;
use tauri::{AppHandle, Runtime};

#[cfg(any(target_os = "windows", target_os = "linux"))]
pub const AUDIO_PULSE_EVENT: &str = "audio-pulse";

#[derive(Debug, Clone, Copy, Default, Serialize)]
#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
pub struct AudioPulseFrame {
    pub bass: f32,
    pub mid: f32,
    pub high: f32,
    pub level: f32,
    pub beat: f32,
    pub active: bool,
}

/// Lightweight 3-band crossover + adaptive beat detector shared by capture backends and tests.
#[cfg(any(target_os = "windows", target_os = "linux", test))]
struct AudioAnalyzer {
    lp_bass_1: f32,
    lp_bass_2: f32,
    lp_mid: f32,
    a_bass: f32,
    a_mid: f32,
    sample_rate: f32,
    sum_bass: f64,
    sum_mid: f64,
    sum_high: f64,
    sum_all: f64,
    samples_in_window: usize,
    window_samples: usize,
    bass_avg: f32,
    bass_floor: f32,
    bass_ceil: f32,
    prev_bass: f32,
    peak_env: f32,
    beat_hold: f32,
    cooldown_secs: f32,
    smooth_bass: f32,
    smooth_mid: f32,
    smooth_high: f32,
    smooth_level: f32,
}

#[cfg(any(target_os = "windows", target_os = "linux", test))]
impl AudioAnalyzer {
    fn new(sample_rate: u32) -> Self {
        let sr = (sample_rate as f32).clamp(8_000.0, 384_000.0);
        let a_bass = 1.0 - (-2.0 * std::f32::consts::PI * 165.0 / sr).exp();
        let a_mid = 1.0 - (-2.0 * std::f32::consts::PI * 2400.0 / sr).exp();
        let window_samples = ((sr * 0.022) as usize).max(128);
        Self {
            lp_bass_1: 0.0,
            lp_bass_2: 0.0,
            lp_mid: 0.0,
            a_bass,
            a_mid,
            sample_rate: sr,
            sum_bass: 0.0,
            sum_mid: 0.0,
            sum_high: 0.0,
            sum_all: 0.0,
            samples_in_window: 0,
            window_samples,
            bass_avg: 0.008,
            bass_floor: 0.0,
            bass_ceil: 0.035,
            prev_bass: 0.0,
            peak_env: 0.035,
            beat_hold: 0.0,
            cooldown_secs: 0.0,
            smooth_bass: 0.0,
            smooth_mid: 0.0,
            smooth_high: 0.0,
            smooth_level: 0.0,
        }
    }

    fn push_sample(&mut self, x: f32) -> Option<AudioPulseFrame> {
        self.lp_bass_1 += self.a_bass * (x - self.lp_bass_1);
        self.lp_bass_2 += self.a_bass * (self.lp_bass_1 - self.lp_bass_2);
        self.lp_mid += self.a_mid * (x - self.lp_mid);

        let bass = self.lp_bass_2;
        let mid = self.lp_mid - bass;
        let high = x - self.lp_mid;

        self.sum_bass += (bass * bass) as f64;
        self.sum_mid += (mid * mid) as f64;
        self.sum_high += (high * high) as f64;
        self.sum_all += (x * x) as f64;
        self.samples_in_window += 1;

        if self.samples_in_window >= self.window_samples {
            Some(self.finish_window())
        } else {
            None
        }
    }

    fn finish_window(&mut self) -> AudioPulseFrame {
        let n = self.samples_in_window.max(1) as f64;
        let dt = self.samples_in_window as f32 / self.sample_rate;
        let raw_bass = (self.sum_bass / n).sqrt() as f32;
        let raw_mid = (self.sum_mid / n).sqrt() as f32;
        let raw_high = (self.sum_high / n).sqrt() as f32;
        let raw_all = (self.sum_all / n).sqrt() as f32;

        self.sum_bass = 0.0;
        self.sum_mid = 0.0;
        self.sum_high = 0.0;
        self.sum_all = 0.0;
        self.samples_in_window = 0;

        self.cooldown_secs = (self.cooldown_secs - dt).max(0.0);

        // Adaptive peak envelope with a modest floor so quiet media still drives visible motion
        // while true digital silence decays cleanly to zero.
        let instant_max = raw_all.max(raw_bass * 1.15);
        if instant_max > self.peak_env {
            self.peak_env += (instant_max - self.peak_env) * 0.35;
        } else {
            self.peak_env = (self.peak_env * (-dt * 0.45).exp()).max(0.032);
        }

        // Track local dynamic range of bass so loudness-compressed tracks (Spotify, pop, EDM)
        // still drop cleanly between kicks and punch up to 1.0 on every beat.
        let silent = raw_all < 0.0005 && raw_bass < 0.0004;
        if !silent {
            if raw_bass < self.bass_floor || self.bass_floor == 0.0 {
                self.bass_floor += (raw_bass - self.bass_floor) * 0.25;
            } else {
                self.bass_floor += (raw_bass - self.bass_floor) * 0.015;
            }
            if raw_bass > self.bass_ceil {
                self.bass_ceil += (raw_bass - self.bass_ceil) * 0.45;
            } else {
                self.bass_ceil = (self.bass_ceil * (-dt * 0.55).exp()).max(self.bass_floor + 0.012);
            }
        } else {
            self.bass_floor *= (-dt * 2.0).exp();
            self.bass_ceil = (self.bass_ceil * (-dt * 0.8).exp()).max(0.025);
        }

        let norm = |v: f32, boost: f32| -> f32 {
            let scaled = (v * boost) / self.peak_env.max(0.028);
            scaled.clamp(0.0, 1.0).powf(0.75)
        };

        let bass_span = (self.bass_ceil - self.bass_floor).max(0.012);
        let bass_dyn = ((raw_bass - self.bass_floor * 0.82) / bass_span)
            .clamp(0.0, 1.0)
            .powf(1.25);

        let (target_bass, target_mid, target_high, target_level) = if silent {
            (0.0, 0.0, 0.0, 0.0)
        } else {
            let abs_bass = norm(raw_bass, 1.35);
            (
                bass_dyn.max(abs_bass * 0.72),
                norm(raw_mid, 1.6),
                norm(raw_high, 2.2),
                norm(raw_all, 1.25),
            )
        };

        let follow = |cur: f32, target: f32| -> f32 {
            let k = if target > cur { 0.82 } else { 0.34 };
            cur + (target - cur) * k
        };
        self.smooth_bass = follow(self.smooth_bass, target_bass);
        self.smooth_mid = follow(self.smooth_mid, target_mid);
        self.smooth_high = follow(self.smooth_high, target_high);
        self.smooth_level = follow(self.smooth_level, target_level);

        // Adaptive onset / kick detector tuned for both dynamic and compressed streaming music.
        let avg_k = if raw_bass > self.bass_avg { 0.05 } else { 0.12 };
        self.bass_avg = (self.bass_avg + (raw_bass - self.bass_avg) * avg_k).max(0.0012);

        let rise = raw_bass - self.prev_bass;
        let is_transient = raw_bass > self.bass_avg * 1.14 && rise > self.bass_avg * 0.06;
        let is_punch = bass_dyn > 0.78 && rise > self.bass_avg * 0.04;
        let is_beat = !silent && self.cooldown_secs <= 0.0 && raw_bass > 0.002 && (is_transient || is_punch);
        if is_beat {
            let ratio = raw_bass / self.bass_avg;
            self.beat_hold = ((ratio - 0.85) * 1.45).max(bass_dyn).clamp(0.65, 1.0);
            self.cooldown_secs = 0.135;
        } else {
            self.beat_hold *= (-dt * 7.2).exp();
            if self.beat_hold < 0.01 {
                self.beat_hold = 0.0;
            }
        }
        self.prev_bass = raw_bass;

        let active = !silent
            || self.smooth_level > 0.015
            || self.smooth_bass > 0.015
            || self.beat_hold > 0.02;

        if !active {
            self.smooth_bass = 0.0;
            self.smooth_mid = 0.0;
            self.smooth_high = 0.0;
            self.smooth_level = 0.0;
            self.beat_hold = 0.0;
        }

        AudioPulseFrame {
            bass: self.smooth_bass,
            mid: self.smooth_mid,
            high: self.smooth_high,
            level: self.smooth_level,
            beat: self.beat_hold,
            active,
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::{Duration, Instant};

    use tauri::{AppHandle, Emitter, Runtime};
    use tracing::debug;

    use super::{AUDIO_PULSE_EVENT, AudioAnalyzer, AudioPulseFrame};

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    const CLSID_MM_DEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xBCDE_0395,
        data2: 0xE52F,
        data3: 0x467C,
        data4: [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
    };
    const IID_IMM_DEVICE_ENUMERATOR: Guid = Guid {
        data1: 0xA956_64D2,
        data2: 0x9614,
        data3: 0x4F35,
        data4: [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
    };
    const IID_I_AUDIO_CLIENT: Guid = Guid {
        data1: 0x1CB9_AD4C,
        data2: 0xDBFA,
        data3: 0x4C32,
        data4: [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2],
    };
    const IID_I_AUDIO_CAPTURE_CLIENT: Guid = Guid {
        data1: 0xC8AD_BD64,
        data2: 0xE71E,
        data3: 0x48A0,
        data4: [0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17],
    };
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: Guid = Guid {
        data1: 0x0000_0003,
        data2: 0x0000,
        data3: 0x0010,
        data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
    };
    const KSDATAFORMAT_SUBTYPE_PCM: Guid = Guid {
        data1: 0x0000_0001,
        data2: 0x0000,
        data3: 0x0010,
        data4: [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71],
    };

    const COINIT_MULTITHREADED: u32 = 0x0;
    const CLSCTX_ALL: u32 = 23;
    const E_RENDER: u32 = 0;
    const E_CONSOLE: u32 = 0;
    const AUDCLNT_SHAREMODE_SHARED: u32 = 0;
    const AUDCLNT_STREAMFLAGS_LOOPBACK: u32 = 0x0002_0000;
    const AUDCLNT_BUFFERFLAGS_SILENT: u32 = 0x2;
    const AUDCLNT_E_DEVICE_INVALIDATED: i32 = 0x8889_0004_u32 as i32;
    const RPC_E_CHANGED_MODE: i32 = 0x8001_0106_u32 as i32;
    const WAVE_FORMAT_PCM: u16 = 1;
    const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

    #[repr(C, packed)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C, packed)]
    struct WaveFormatExtensible {
        format: WaveFormatEx,
        w_valid_bits_per_sample: u16,
        dw_channel_mask: u32,
        sub_format: Guid,
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const Guid,
            p_unk_outer: *mut c_void,
            dw_cls_context: u32,
            riid: *const Guid,
            ppv: *mut *mut c_void,
        ) -> i32;
        fn CoTaskMemFree(pv: *mut c_void);
    }

    struct ComPtr(*mut c_void);

    impl ComPtr {
        fn is_null(&self) -> bool {
            self.0.is_null()
        }

        unsafe fn vtable_entry(&self, index: usize) -> *const c_void {
            let vtbl = unsafe { *(self.0 as *const *const *const c_void) };
            unsafe { *vtbl.add(index) }
        }
    }

    impl Drop for ComPtr {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let release: unsafe extern "system" fn(*mut c_void) -> u32 =
                        std::mem::transmute(self.vtable_entry(2));
                    release(self.0);
                }
                self.0 = null_mut();
            }
        }
    }

    struct CoInitGuard(bool);

    impl CoInitGuard {
        fn init() -> Result<Self, i32> {
            let hr = unsafe { CoInitializeEx(null_mut(), COINIT_MULTITHREADED) };
            if hr == 0 || hr == 1 {
                Ok(Self(true))
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self(false))
            } else {
                Err(hr)
            }
        }
    }

    impl Drop for CoInitGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    struct CoTaskMem(*mut WaveFormatEx);

    impl Drop for CoTaskMem {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CoTaskMemFree(self.0 as *mut c_void) };
                self.0 = null_mut();
            }
        }
    }

    #[derive(Clone, Copy)]
    enum SampleFormat {
        Float32,
        Int16,
        Int32,
    }

    struct CaptureSession {
        audio_client: ComPtr,
        capture_client: ComPtr,
        sample_rate: u32,
        channels: usize,
        block_align: usize,
        format: SampleFormat,
    }

    impl Drop for CaptureSession {
        fn drop(&mut self) {
            if !self.audio_client.is_null() {
                unsafe {
                    let stop: unsafe extern "system" fn(*mut c_void) -> i32 =
                        std::mem::transmute(self.audio_client.vtable_entry(11));
                    let _ = stop(self.audio_client.0);
                }
            }
        }
    }

    fn detect_sample_format(fmt: *const WaveFormatEx) -> Option<(SampleFormat, u32, usize, usize)> {
        let f = unsafe { &*fmt };
        let tag = f.w_format_tag;
        let channels = f.n_channels as usize;
        let sample_rate = f.n_samples_per_sec;
        let bits = f.w_bits_per_sample;
        let block_align = f.n_block_align as usize;
        if channels == 0 || sample_rate == 0 || block_align == 0 {
            return None;
        }
        let sample_fmt = if tag == WAVE_FORMAT_IEEE_FLOAT && bits == 32 {
            SampleFormat::Float32
        } else if tag == WAVE_FORMAT_PCM && bits == 16 {
            SampleFormat::Int16
        } else if tag == WAVE_FORMAT_PCM && bits == 32 {
            SampleFormat::Int32
        } else if tag == WAVE_FORMAT_EXTENSIBLE && f.cb_size >= 22 {
            let ext = unsafe { &*(fmt as *const WaveFormatExtensible) };
            let sub = ext.sub_format;
            if sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT && bits == 32 {
                SampleFormat::Float32
            } else if sub == KSDATAFORMAT_SUBTYPE_PCM && bits == 16 {
                SampleFormat::Int16
            } else if sub == KSDATAFORMAT_SUBTYPE_PCM && bits == 32 {
                SampleFormat::Int32
            } else {
                return None;
            }
        } else {
            return None;
        };
        Some((sample_fmt, sample_rate, channels, block_align))
    }

    fn open_loopback() -> Result<CaptureSession, i32> {
        let mut enum_raw: *mut c_void = null_mut();
        let hr = unsafe {
            CoCreateInstance(
                &CLSID_MM_DEVICE_ENUMERATOR,
                null_mut(),
                CLSCTX_ALL,
                &IID_IMM_DEVICE_ENUMERATOR,
                &mut enum_raw,
            )
        };
        if hr < 0 {
            return Err(hr);
        }
        let enumerator = ComPtr(enum_raw);

        let mut dev_raw: *mut c_void = null_mut();
        let hr = unsafe {
            let get_default: unsafe extern "system" fn(
                *mut c_void,
                u32,
                u32,
                *mut *mut c_void,
            ) -> i32 = std::mem::transmute(enumerator.vtable_entry(4));
            get_default(enumerator.0, E_RENDER, E_CONSOLE, &mut dev_raw)
        };
        if hr < 0 || dev_raw.is_null() {
            return Err(hr);
        }
        let device = ComPtr(dev_raw);

        let mut client_raw: *mut c_void = null_mut();
        let hr = unsafe {
            let activate: unsafe extern "system" fn(
                *mut c_void,
                *const Guid,
                u32,
                *mut c_void,
                *mut *mut c_void,
            ) -> i32 = std::mem::transmute(device.vtable_entry(3));
            activate(device.0, &IID_I_AUDIO_CLIENT, CLSCTX_ALL, null_mut(), &mut client_raw)
        };
        if hr < 0 || client_raw.is_null() {
            return Err(hr);
        }
        let audio_client = ComPtr(client_raw);

        let mut mix_fmt_raw: *mut WaveFormatEx = null_mut();
        let hr = unsafe {
            let get_mix_format: unsafe extern "system" fn(
                *mut c_void,
                *mut *mut WaveFormatEx,
            ) -> i32 = std::mem::transmute(audio_client.vtable_entry(8));
            get_mix_format(audio_client.0, &mut mix_fmt_raw)
        };
        if hr < 0 || mix_fmt_raw.is_null() {
            return Err(hr);
        }
        let mix_fmt = CoTaskMem(mix_fmt_raw);

        let Some((format, sample_rate, channels, block_align)) = detect_sample_format(mix_fmt.0)
        else {
            return Err(-1);
        };

        // 100 ms buffer in 100-ns units.
        let hns_buffer_duration: i64 = 1_000_000;
        let hr = unsafe {
            let initialize: unsafe extern "system" fn(
                *mut c_void,
                u32,
                u32,
                i64,
                i64,
                *const WaveFormatEx,
                *const Guid,
            ) -> i32 = std::mem::transmute(audio_client.vtable_entry(3));
            initialize(
                audio_client.0,
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                hns_buffer_duration,
                0,
                mix_fmt.0,
                null(),
            )
        };
        if hr < 0 {
            return Err(hr);
        }

        let mut capture_raw: *mut c_void = null_mut();
        let hr = unsafe {
            let get_service: unsafe extern "system" fn(
                *mut c_void,
                *const Guid,
                *mut *mut c_void,
            ) -> i32 = std::mem::transmute(audio_client.vtable_entry(14));
            get_service(audio_client.0, &IID_I_AUDIO_CAPTURE_CLIENT, &mut capture_raw)
        };
        if hr < 0 || capture_raw.is_null() {
            return Err(hr);
        }
        let capture_client = ComPtr(capture_raw);

        let hr = unsafe {
            let start: unsafe extern "system" fn(*mut c_void) -> i32 =
                std::mem::transmute(audio_client.vtable_entry(10));
            start(audio_client.0)
        };
        if hr < 0 {
            return Err(hr);
        }

        Ok(CaptureSession {
            audio_client,
            capture_client,
            sample_rate,
            channels,
            block_align,
            format,
        })
    }

    fn decode_mono(frame: &[u8], channels: usize, format: SampleFormat) -> f32 {
        let mut sum = 0.0f32;
        match format {
            SampleFormat::Float32 => {
                for ch in 0..channels {
                    let off = ch * 4;
                    if off + 4 <= frame.len() {
                        let s = f32::from_le_bytes([
                            frame[off],
                            frame[off + 1],
                            frame[off + 2],
                            frame[off + 3],
                        ]);
                        if s.is_finite() {
                            sum += s;
                        }
                    }
                }
            }
            SampleFormat::Int16 => {
                for ch in 0..channels {
                    let off = ch * 2;
                    if off + 2 <= frame.len() {
                        let s = i16::from_le_bytes([frame[off], frame[off + 1]]);
                        sum += s as f32 / 32768.0;
                    }
                }
            }
            SampleFormat::Int32 => {
                for ch in 0..channels {
                    let off = ch * 4;
                    if off + 4 <= frame.len() {
                        let s = i32::from_le_bytes([
                            frame[off],
                            frame[off + 1],
                            frame[off + 2],
                            frame[off + 3],
                        ]);
                        sum += s as f32 / 2_147_483_648.0;
                    }
                }
            }
        }
        (sum / channels.max(1) as f32).clamp(-1.0, 1.0)
    }

    struct WorkerHandle {
        stop: Arc<AtomicBool>,
    }

    static WORKER: Mutex<Option<WorkerHandle>> = Mutex::new(None);

    pub fn set_enabled<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> bool {
        let Ok(mut slot) = WORKER.lock() else {
            return false;
        };
        if !enabled {
            if let Some(w) = slot.take() {
                w.stop.store(true, Ordering::Release);
            }
            let _ = app.emit(AUDIO_PULSE_EVENT, AudioPulseFrame::default());
            return true;
        }
        if slot.is_some() {
            return true;
        }

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let app_bg = app.clone();
        let spawned = thread::Builder::new()
            .name("connectome-audio-pulse".into())
            .spawn(move || run_capture_loop(app_bg, stop_bg));
        if spawned.is_ok() {
            *slot = Some(WorkerHandle { stop });
            true
        } else {
            false
        }
    }

    pub fn shutdown() {
        if let Ok(mut slot) = WORKER.lock()
            && let Some(w) = slot.take()
        {
            w.stop.store(true, Ordering::Release);
        }
    }

    fn run_capture_loop<R: Runtime>(app: AppHandle<R>, stop: Arc<AtomicBool>) {
        let Ok(_co) = CoInitGuard::init() else {
            debug!("WASAPI audio pulse: CoInitializeEx failed");
            return;
        };

        while !stop.load(Ordering::Acquire) {
            let session = match open_loopback() {
                Ok(s) => s,
                Err(hr) => {
                    debug!("WASAPI audio pulse: open_loopback failed (0x{hr:08x})");
                    thread::sleep(Duration::from_millis(900));
                    continue;
                }
            };

            let mut analyzer = AudioAnalyzer::new(session.sample_rate);
            let mut was_active = false;
            let mut last_packet = Instant::now();
            let mut last_emit = Instant::now();

            while !stop.load(Ordering::Acquire) {
                let mut packet_len: u32 = 0;
                let hr = unsafe {
                    let get_next: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
                        std::mem::transmute(session.capture_client.vtable_entry(5));
                    get_next(session.capture_client.0, &mut packet_len)
                };
                if hr == AUDCLNT_E_DEVICE_INVALIDATED || hr < 0 {
                    debug!("WASAPI audio pulse: device invalidated/error (0x{hr:08x}), re-opening");
                    break;
                }

                if packet_len == 0 {
                    // When no audio is playing, push silence periodically so the envelope decays to 0.
                    if was_active && last_packet.elapsed() > Duration::from_millis(60) {
                        let silence_steps = ((session.sample_rate as f32 * 0.03) as usize).max(128);
                        for _ in 0..silence_steps {
                            if let Some(frame) = analyzer.push_sample(0.0) {
                                let _ = app.emit(AUDIO_PULSE_EVENT, frame);
                                was_active = frame.active;
                                last_emit = Instant::now();
                            }
                        }
                    }
                    thread::sleep(Duration::from_millis(16));
                    continue;
                }

                last_packet = Instant::now();
                let mut latest_frame: Option<AudioPulseFrame> = None;

                while packet_len > 0 && !stop.load(Ordering::Acquire) {
                    let mut data_ptr: *mut u8 = null_mut();
                    let mut num_frames: u32 = 0;
                    let mut flags: u32 = 0;
                    let hr = unsafe {
                        let get_buffer: unsafe extern "system" fn(
                            *mut c_void,
                            *mut *mut u8,
                            *mut u32,
                            *mut u32,
                            *mut u64,
                            *mut u64,
                        ) -> i32 = std::mem::transmute(session.capture_client.vtable_entry(3));
                        get_buffer(
                            session.capture_client.0,
                            &mut data_ptr,
                            &mut num_frames,
                            &mut flags,
                            null_mut(),
                            null_mut(),
                        )
                    };
                    if hr == AUDCLNT_E_DEVICE_INVALIDATED || hr < 0 {
                        break;
                    }

                    let silent = (flags & AUDCLNT_BUFFERFLAGS_SILENT) != 0 || data_ptr.is_null();
                    let frame_count = num_frames as usize;
                    if silent {
                        for _ in 0..frame_count {
                            if let Some(f) = analyzer.push_sample(0.0) {
                                latest_frame = Some(f);
                            }
                        }
                    } else {
                        let total_bytes = frame_count.saturating_mul(session.block_align);
                        let bytes = unsafe { std::slice::from_raw_parts(data_ptr, total_bytes) };
                        for i in 0..frame_count {
                            let start = i * session.block_align;
                            let end = start + session.block_align;
                            let mono = decode_mono(&bytes[start..end], session.channels, session.format);
                            if let Some(f) = analyzer.push_sample(mono) {
                                latest_frame = Some(f);
                            }
                        }
                    }

                    unsafe {
                        let release_buf: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
                            std::mem::transmute(session.capture_client.vtable_entry(4));
                        let _ = release_buf(session.capture_client.0, num_frames);
                    }

                    let hr_next = unsafe {
                        let get_next: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
                            std::mem::transmute(session.capture_client.vtable_entry(5));
                        get_next(session.capture_client.0, &mut packet_len)
                    };
                    if hr_next < 0 {
                        break;
                    }
                }

                if let Some(frame) = latest_frame
                    && (frame.active || was_active)
                    && (frame.beat > 0.35 || !frame.active || last_emit.elapsed() >= Duration::from_millis(20))
                {
                    let _ = app.emit(AUDIO_PULSE_EVENT, frame);
                    was_active = frame.active;
                    last_emit = Instant::now();
                }

                thread::sleep(Duration::from_millis(10));
            }
        }

        let _ = app.emit(AUDIO_PULSE_EVENT, AudioPulseFrame::default());
    }
}

#[cfg(target_os = "android")]
mod platform {
    use serde::Serialize;
    use tauri::plugin::{self, PluginHandle, TauriPlugin};
    use tauri::{AppHandle, Manager, Runtime};

    const PLUGIN_NAME: &str = "audio-pulse";

    struct AudioPulsePluginState<R: Runtime>(PluginHandle<R>);

    #[derive(Serialize)]
    struct SetEnabledArgs {
        enabled: bool,
    }

    pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
        plugin::Builder::new(PLUGIN_NAME)
            .setup(|app, api| {
                let handle =
                    api.register_android_plugin("app.connectome.desktop", "AudioPulsePlugin")?;
                app.manage(AudioPulsePluginState(handle));
                Ok(())
            })
            .build()
    }

    pub fn set_enabled<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> bool {
        let Some(state) = app.try_state::<AudioPulsePluginState<R>>() else {
            return false;
        };
        state
            .0
            .run_mobile_plugin::<()>("setEnabled", SetEnabledArgs { enabled })
            .is_ok()
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn shutdown() {}
}

#[cfg(target_os = "linux")]
mod platform {
    use std::io::{ErrorKind, Read};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use tauri::{AppHandle, Emitter, Runtime};
    use tracing::warn;

    use super::{AUDIO_PULSE_EVENT, AudioAnalyzer, AudioPulseFrame};

    const SAMPLE_RATE: u32 = 48_000;
    const CHANNELS: usize = 2;
    const BYTES_PER_FRAME: usize = CHANNELS * 2; // s16le stereo

    struct Worker {
        stop: Arc<AtomicBool>,
        child: Arc<Mutex<Option<Child>>>,
        join: Option<JoinHandle<()>>,
    }

    static WORKER: OnceLock<Mutex<Option<Worker>>> = OnceLock::new();

    fn worker_slot() -> &'static Mutex<Option<Worker>> {
        WORKER.get_or_init(|| Mutex::new(None))
    }

    fn resolve_monitor_device() -> String {
        if let Ok(output) = Command::new("pactl")
            .arg("get-default-sink")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            && output.status.success()
        {
            let sink = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !sink.is_empty() {
                return format!("{sink}.monitor");
            }
        }
        "@DEFAULT_MONITOR@".to_string()
    }

    pub fn set_enabled<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> bool {
        let mut guard = worker_slot().lock().unwrap_or_else(|e| e.into_inner());
        if !enabled {
            stop_locked(&mut guard);
            return true;
        }
        if guard.is_some() {
            return true;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let child = Arc::new(Mutex::new(None));
        let thread_stop = Arc::clone(&stop);
        let thread_child = Arc::clone(&child);
        let handle = app.clone();
        match thread::Builder::new()
            .name("connectome-audio-pulse".to_string())
            .spawn(move || run_capture(handle, thread_stop, thread_child))
        {
            Ok(join) => {
                *guard = Some(Worker {
                    stop,
                    child,
                    join: Some(join),
                });
                true
            }
            Err(err) => {
                warn!("Failed to spawn Linux audio pulse thread: {err}");
                false
            }
        }
    }

    pub fn shutdown() {
        let mut guard = worker_slot().lock().unwrap_or_else(|e| e.into_inner());
        stop_locked(&mut guard);
    }

    fn stop_locked(guard: &mut Option<Worker>) {
        if let Some(mut worker) = guard.take() {
            worker.stop.store(true, Ordering::Release);
            if let Some(mut child) = worker.child.lock().unwrap_or_else(|e| e.into_inner()).take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            if let Some(join) = worker.join.take() {
                let _ = join.join();
            }
        }
    }

    fn run_capture<R: Runtime>(
        app: AppHandle<R>,
        stop: Arc<AtomicBool>,
        child_slot: Arc<Mutex<Option<Child>>>,
    ) {
        let mut analyzer = AudioAnalyzer::new(SAMPLE_RATE);
        let mut was_active = false;
        let mut last_emit = Instant::now();
        let mut warned_missing = false;

        while !stop.load(Ordering::Acquire) {
            let device = resolve_monitor_device();
            let mut child = match Command::new("parec")
                .args([
                    "--format=s16le",
                    "--rate=48000",
                    "--channels=2",
                    "--raw",
                    "--latency-msec=20",
                    "--device",
                ])
                .arg(&device)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(c) => c,
                Err(err) if err.kind() == ErrorKind::NotFound => {
                    if !warned_missing {
                        warn!("Audio pulse on Linux requires `parec` (PulseAudio / PipeWire-Pulse)");
                        warned_missing = true;
                    }
                    break;
                }
                Err(err) => {
                    warn!("Failed to start `parec` ({device}): {err}");
                    thread::sleep(Duration::from_millis(1200));
                    continue;
                }
            };

            let Some(mut stdout) = child.stdout.take() else {
                let _ = child.kill();
                let _ = child.wait();
                break;
            };

            {
                let mut slot = child_slot.lock().unwrap_or_else(|e| e.into_inner());
                if stop.load(Ordering::Acquire) {
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                *slot = Some(child);
            }

            let mut buf = [0u8; 3840];
            let mut carry = [0u8; BYTES_PER_FRAME];
            let mut carry_len = 0usize;

            while !stop.load(Ordering::Acquire) {
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let mut offset = 0usize;
                        let mut latest_frame: Option<AudioPulseFrame> = None;

                        if carry_len > 0 {
                            let need = BYTES_PER_FRAME - carry_len;
                            if n < need {
                                carry[carry_len..carry_len + n].copy_from_slice(&buf[..n]);
                                carry_len += n;
                                continue;
                            }
                            carry[carry_len..BYTES_PER_FRAME].copy_from_slice(&buf[..need]);
                            let mono = decode_stereo_s16le(&carry);
                            if let Some(f) = analyzer.push_sample(mono) {
                                latest_frame = Some(f);
                            }
                            carry_len = 0;
                            offset = need;
                        }

                        while offset + BYTES_PER_FRAME <= n {
                            let mono = decode_stereo_s16le(&buf[offset..offset + BYTES_PER_FRAME]);
                            if let Some(f) = analyzer.push_sample(mono) {
                                latest_frame = Some(f);
                            }
                            offset += BYTES_PER_FRAME;
                        }

                        if offset < n {
                            carry_len = n - offset;
                            carry[..carry_len].copy_from_slice(&buf[offset..n]);
                        }

                        if let Some(frame) = latest_frame
                            && (frame.active || was_active)
                            && (frame.beat > 0.35
                                || !frame.active
                                || last_emit.elapsed() >= Duration::from_millis(20))
                        {
                            let _ = app.emit(AUDIO_PULSE_EVENT, frame);
                            was_active = frame.active;
                            last_emit = Instant::now();
                        }
                    }
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }

            if let Some(mut c) = child_slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
                let _ = c.kill();
                let _ = c.wait();
            }

            if was_active {
                let _ = app.emit(AUDIO_PULSE_EVENT, AudioPulseFrame::default());
                was_active = false;
            }

            if !stop.load(Ordering::Acquire) {
                thread::sleep(Duration::from_millis(800));
            }
        }

        let _ = app.emit(AUDIO_PULSE_EVENT, AudioPulseFrame::default());
    }

    #[inline]
    fn decode_stereo_s16le(frame: &[u8]) -> f32 {
        let left = i16::from_le_bytes([frame[0], frame[1]]) as f32;
        let right = i16::from_le_bytes([frame[2], frame[3]]) as f32;
        ((left + right) * 0.5 / 32_768.0).clamp(-1.0, 1.0)
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "android")))]
mod platform {
    use tauri::{AppHandle, Runtime};

    pub fn set_enabled<R: Runtime>(_app: &AppHandle<R>, _enabled: bool) -> bool {
        false
    }

    pub fn shutdown() {}
}

#[cfg(target_os = "android")]
pub fn plugin<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    platform::plugin()
}

#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
pub fn shutdown() {
    platform::shutdown();
}

#[tauri::command]
pub fn set_audio_pulse_enabled<R: Runtime>(app: AppHandle<R>, enabled: bool) -> bool {
    platform::set_enabled(&app, enabled)
}

#[cfg(test)]
mod tests {
    use super::AudioAnalyzer;

    #[test]
    fn silence_stays_inactive() {
        let mut analyzer = AudioAnalyzer::new(48_000);
        let mut last = None;
        for _ in 0..24_000 {
            if let Some(frame) = analyzer.push_sample(0.0) {
                last = Some(frame);
            }
        }
        let frame = last.expect("expected analyzed frame");
        assert!(!frame.active);
        assert_eq!(frame.level, 0.0);
        assert_eq!(frame.beat, 0.0);
    }

    #[test]
    fn bass_kick_triggers_beat_and_energy() {
        let sr = 48_000u32;
        let mut analyzer = AudioAnalyzer::new(sr);
        let mut max_beat = 0.0f32;
        let mut max_bass = 0.0f32;

        // Warm up with low ambient signal.
        for i in 0..12_000 {
            let t = i as f32 / sr as f32;
            let s = (2.0 * std::f32::consts::PI * 65.0 * t).sin() * 0.04;
            let _ = analyzer.push_sample(s);
        }
        // Inject a strong 65 Hz kick burst.
        for i in 0..6_000 {
            let t = i as f32 / sr as f32;
            let s = (2.0 * std::f32::consts::PI * 65.0 * t).sin() * 0.65;
            if let Some(frame) = analyzer.push_sample(s) {
                max_beat = max_beat.max(frame.beat);
                max_bass = max_bass.max(frame.bass);
                assert!(frame.active);
            }
        }
        assert!(max_bass > 0.4, "expected bass energy, got {max_bass}");
        assert!(max_beat > 0.4, "expected beat trigger, got {max_beat}");
    }
}
