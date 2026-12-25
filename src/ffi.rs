//! Hand-written bindings to the NeuTTS C API (`neutts.h`).
//! Only the functions this app uses are bound.

use std::ffi::{c_char, c_int, c_void, CString};
use std::path::Path;
use std::ptr;

pub const SAMPLE_RATE: u32 = 24_000;

#[repr(C)]
pub struct NeuttsModel {
    _private: [u8; 0],
}
#[repr(C)]
pub struct NeuttsVoice {
    _private: [u8; 0],
}
#[repr(C)]
pub struct NeuttsAudio {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NeuttsOptions {
    pub n_threads: c_int,
    pub data_dir: *const c_char,
    pub neural_engine: c_int,
    pub telemetry: c_int,
    pub reserved: [c_int; 4],
}

type Status = c_int;
const OK: Status = 0;

extern "C" {
    fn neutts_version() -> *const c_char;
    fn neutts_last_error() -> *const c_char;
    fn neutts_options_default() -> NeuttsOptions;
    fn neutts_model_open(
        backbone_path: *const c_char,
        decoder_path: *const c_char,
        options: *const NeuttsOptions,
        out_model: *mut *mut NeuttsModel,
    ) -> Status;
    fn neutts_model_close(model: *mut NeuttsModel);
    fn neutts_voice_open(
        model: *mut NeuttsModel,
        voice_path: *const c_char,
        transcript: *const c_char,
        language: *const c_char,
        out_voice: *mut *mut NeuttsVoice,
    ) -> Status;
    fn neutts_voice_close(voice: *mut NeuttsVoice);
    fn neutts_voice_create_ex(
        model: *mut NeuttsModel,
        encoder_path: *const c_char,
        samples: *const f32,
        n_samples: usize,
        sample_rate: c_int,
        transcript: *const c_char,
        language: *const c_char,
        out_path: *const c_char,
        out_warnings: *mut u32,
    ) -> Status;
    fn neutts_synthesize(
        model: *mut NeuttsModel,
        voice: *const NeuttsVoice,
        text: *const c_char,
        language: *const c_char,
        seed: u64,
        out_audio: *mut *mut NeuttsAudio,
    ) -> Status;
    fn neutts_audio_samples(audio: *const NeuttsAudio, out_n: *mut usize) -> *const f32;
    fn neutts_audio_cut_short(audio: *const NeuttsAudio) -> c_int;
    fn neutts_audio_free(audio: *mut NeuttsAudio);
}

// Keep the linker honest about the one symbol we only use for diagnostics.
#[allow(dead_code)]
fn _unused(_: *mut c_void) {}

fn cstring(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|_| "text contains a NUL byte".to_string())
}

fn path_cstring(p: &Path) -> Result<CString, String> {
    cstring(&p.to_string_lossy())
}

pub fn last_error() -> String {
    unsafe {
        let p = neutts_last_error();
        if p.is_null() {
            return "unknown NeuTTS error".to_string();
        }
        std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

pub fn version() -> String {
    unsafe {
        let p = neutts_version();
        if p.is_null() {
            return String::new();
        }
        std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// Owns the model and at most one open voice. Calls on one model run one at
/// a time, so the app serialises access with a Mutex.
pub struct Engine {
    model: *mut NeuttsModel,
    voice: *mut NeuttsVoice,
    voice_key: String,
}

// The pointers are only touched while holding the app's Mutex.
unsafe impl Send for Engine {}

impl Engine {
    pub fn open(backbone: &Path, decoder: &Path, data_dir: &Path) -> Result<Self, String> {
        let backbone_c = path_cstring(backbone)?;
        let decoder_c = path_cstring(decoder)?;
        let data_c = path_cstring(data_dir)?;
        unsafe {
            let mut options = neutts_options_default();
            options.data_dir = data_c.as_ptr();
            options.telemetry = 0; // personal app: send nothing, ever
            let mut model: *mut NeuttsModel = ptr::null_mut();
            let st = neutts_model_open(
                backbone_c.as_ptr(),
                decoder_c.as_ptr(),
                &options,
                &mut model,
            );
            if st != OK || model.is_null() {
                return Err(format!("could not open the model: {}", last_error()));
            }
            Ok(Self {
                model,
                voice: ptr::null_mut(),
                voice_key: String::new(),
            })
        }
    }

    fn ensure_voice(
        &mut self,
        key: &str,
        voice_path: &Path,
        transcript: &str,
        language: &str,
    ) -> Result<(), String> {
        if self.voice_key == key && !self.voice.is_null() {
            return Ok(());
        }
        self.close_voice();
        let path_c = path_cstring(voice_path)?;
        let transcript_c = cstring(transcript)?;
        let language_c = cstring(language)?;
        unsafe {
            let mut voice: *mut NeuttsVoice = ptr::null_mut();
            let st = neutts_voice_open(
                self.model,
                path_c.as_ptr(),
                transcript_c.as_ptr(),
                language_c.as_ptr(),
                &mut voice,
            );
            if st != OK || voice.is_null() {
                return Err(format!("could not open the voice: {}", last_error()));
            }
            self.voice = voice;
            self.voice_key = key.to_string();
        }
        Ok(())
    }

    fn close_voice(&mut self) {
        if !self.voice.is_null() {
            unsafe { neutts_voice_close(self.voice) };
            self.voice = ptr::null_mut();
            self.voice_key.clear();
        }
    }

    /// Synthesise one chunk (at most ~30 s of speech) as mono f32 samples.
    pub fn synthesize(
        &mut self,
        voice_key: &str,
        voice_path: &Path,
        transcript: &str,
        text: &str,
        language: &str,
        seed: u64,
    ) -> Result<Vec<f32>, String> {
        // The voice is opened in the language of its recording ("en");
        // synthesis language may be "en" or "en-GB".
        self.ensure_voice(voice_key, voice_path, transcript, "en")?;
        let text_c = cstring(text)?;
        let language_c = cstring(language)?;
        unsafe {
            let mut audio: *mut NeuttsAudio = ptr::null_mut();
            let st = neutts_synthesize(
                self.model,
                self.voice,
                text_c.as_ptr(),
                language_c.as_ptr(),
                seed,
                &mut audio,
            );
            if st != OK || audio.is_null() {
                return Err(format!("synthesis failed: {}", last_error()));
            }
            let mut n: usize = 0;
            let samples = neutts_audio_samples(audio, &mut n);
            let out = if samples.is_null() || n == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(samples, n).to_vec()
            };
            let cut = neutts_audio_cut_short(audio) != 0;
            neutts_audio_free(audio);
            if out.is_empty() {
                return Err("the model produced no audio".to_string());
            }
            if cut {
                // Should not happen: the app splits long text first.
                eprintln!("warning: audio hit the 30 s limit and was cut short");
            }
            Ok(out)
        }
    }

    /// Create a cloned voice (.mtv) from mono samples. Returns warning bits.
    pub fn create_voice(
        &mut self,
        encoder: &Path,
        samples: &[f32],
        sample_rate: u32,
        transcript: &str,
        out_path: &Path,
    ) -> Result<u32, String> {
        let encoder_c = path_cstring(encoder)?;
        let transcript_c = cstring(transcript)?;
        let language_c = cstring("en")?;
        let out_c = path_cstring(out_path)?;
        unsafe {
            let mut warnings: u32 = 0;
            let st = neutts_voice_create_ex(
                self.model,
                encoder_c.as_ptr(),
                samples.as_ptr(),
                samples.len(),
                sample_rate as c_int,
                transcript_c.as_ptr(),
                language_c.as_ptr(),
                out_c.as_ptr(),
                &mut warnings,
            );
            if st != OK {
                return Err(format!("voice cloning failed: {}", last_error()));
            }
            // A freshly created voice replaces any cached one with this key.
            self.close_voice();
            Ok(warnings)
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.close_voice();
        if !self.model.is_null() {
            unsafe { neutts_model_close(self.model) };
            self.model = ptr::null_mut();
        }
    }
}

/// Human-readable text for NEUTTS_VOICE_WARN_* bits.
pub fn warning_texts(bits: u32) -> Vec<&'static str> {
    const TABLE: &[(u32, &str)] = &[
        (1 << 0, "the recording is under 3 seconds of speech, so the voice is less like you"),
        (1 << 1, "the recording is over 15 seconds, so every request will be slower"),
        (1 << 2, "there may be a sound just before the first word or after the last"),
        (1 << 3, "some word timings in the recording may be off"),
        (1 << 4, "the transcript does not seem to match what is said"),
        (1 << 5, "steady background noise was heard; the cloned voice will have it too"),
        (1 << 6, "the recording sounds like a phone call"),
        (1 << 7, "there is a lot of echo in the recording"),
    ];
    TABLE
        .iter()
        .filter(|(bit, _)| bits & bit != 0)
        .map(|(_, text)| *text)
        .collect()
}
