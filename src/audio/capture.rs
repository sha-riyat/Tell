use crate::audio::dsp::{AtomicSpectrum14, AudioDspPipeline};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE, eCapture, eCommunications, eConsole,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};

const WAVE_FORMAT_IEEE_FLOAT_TAG: u16 = 0x0003;
const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;

/// Active WASAPI event-driven microphone capture session.
/// Stops cleanly and releases the OS microphone handle as soon as dropped (so Windows hides
/// the taskbar microphone privacy icon immediately when dictation ends!).
pub struct ActiveMicCapture {
    stop_flag: Arc<AtomicBool>,
    wake_event: isize,
    join_handle: Option<JoinHandle<()>>,
}

impl ActiveMicCapture {
    pub fn start(
        pcm_16k_tx: Sender<Vec<f32>>,
        spectrum_out: Arc<AtomicSpectrum14>,
    ) -> Result<Self, String> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let event: HANDLE = unsafe {
            CreateEventW(None, false, false, None)
                .map_err(|e| format!("CreateEventW failed: {e}"))?
        };
        let wake_event = event.0 as isize;
        let stop_clone = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("tell-wasapi-mic".to_string())
            .spawn(move || {
                let ev = HANDLE(wake_event as *mut std::ffi::c_void);
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let _ = run_wasapi_loop(ev, &stop_clone, &pcm_16k_tx, &spectrum_out);
                    spectrum_out.clear();
                    let _ = CloseHandle(ev);
                    CoUninitialize();
                }
            })
            .map_err(|e| format!("Failed to spawn WASAPI thread: {e}"))?;

        Ok(Self {
            stop_flag,
            wake_event,
            join_handle: Some(handle),
        })
    }

    pub fn stop(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if self.wake_event != 0 {
            unsafe {
                let _ = SetEvent(HANDLE(self.wake_event as *mut std::ffi::c_void));
            }
        }
        if let Some(h) = self.join_handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for ActiveMicCapture {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

#[derive(Clone, Copy)]
enum SampleEncoding {
    Float32,
    Pcm16,
    Pcm24,
    Pcm32,
}

unsafe fn run_wasapi_loop(
    audio_event: HANDLE,
    stop_flag: &AtomicBool,
    pcm_16k_tx: &Sender<Vec<f32>>,
    spectrum_out: &AtomicSpectrum14,
) -> Result<(), String> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("MMDeviceEnumerator: {e}"))?;

        let device = enumerator
            .GetDefaultAudioEndpoint(eCapture, eConsole)
            .or_else(|_| enumerator.GetDefaultAudioEndpoint(eCapture, eCommunications))
            .map_err(|e| format!("No microphone found: {e}"))?;

        let audio_client: IAudioClient = device
            .Activate(CLSCTX_ALL, None)
            .map_err(|e| format!("IAudioClient Activate: {e}"))?;

        let mix_ptr = audio_client
            .GetMixFormat()
            .map_err(|e| format!("GetMixFormat: {e}"))?;

        let wf: WAVEFORMATEX = *mix_ptr;
        let sample_rate = wf.nSamplesPerSec;
        let channels = (wf.nChannels as usize).max(1);
        let encoding = detect_sample_encoding(mix_ptr)?;

        // 20 ms shared-mode event-driven buffer (200,000 * 100ns units)
        let init_res = audio_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            200_000,
            0,
            mix_ptr,
            None,
        );
        CoTaskMemFree(Some(mix_ptr.cast()));
        init_res.map_err(|e| format!("IAudioClient Initialize: {e}"))?;

        audio_client
            .SetEventHandle(audio_event)
            .map_err(|e| format!("SetEventHandle: {e}"))?;

        let capture_client: IAudioCaptureClient = audio_client
            .GetService()
            .map_err(|e| format!("IAudioCaptureClient: {e}"))?;

        let mut dsp = AudioDspPipeline::new(sample_rate);
        let mut mono_scratch = Vec::with_capacity(2048);

        audio_client
            .Start()
            .map_err(|e| format!("IAudioClient Start: {e}"))?;

        while !stop_flag.load(Ordering::Relaxed) {
            let wait = WaitForSingleObject(audio_event, 50);
            if stop_flag.load(Ordering::Relaxed) {
                break;
            }
            if wait != WAIT_OBJECT_0 {
                continue;
            }

            loop {
                let Ok(packet_frames) = capture_client.GetNextPacketSize() else {
                    break;
                };
                if packet_frames == 0 {
                    break;
                }

                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames: u32 = 0;
                let mut flags: u32 = 0;
                if capture_client
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                    .is_err()
                {
                    break;
                }

                mono_scratch.clear();
                let frames = num_frames as usize;
                let is_silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;

                if is_silent || data_ptr.is_null() {
                    mono_scratch.resize(frames, 0.0);
                } else {
                    decode_to_mono(data_ptr, frames, channels, encoding, &mut mono_scratch);
                }

                let _ = capture_client.ReleaseBuffer(num_frames);

                if !mono_scratch.is_empty() {
                    let mut out_16k = Vec::with_capacity(mono_scratch.len() / 2 + 16);
                    let bands = dsp.process_chunk(&mono_scratch, &mut out_16k);
                    spectrum_out.store(&bands);
                    if !out_16k.is_empty() && pcm_16k_tx.send(out_16k).is_err() {
                        let _ = audio_client.Stop();
                        return Ok(());
                    }
                }
            }
        }

        let _ = audio_client.Stop();
        Ok(())
    }
}

unsafe fn detect_sample_encoding(wf_ptr: *const WAVEFORMATEX) -> Result<SampleEncoding, String> {
    unsafe {
        let wf = *wf_ptr;
        if wf.wFormatTag == WAVE_FORMAT_IEEE_FLOAT_TAG {
            return Ok(SampleEncoding::Float32);
        }
        if wf.wFormatTag == WAVE_FORMAT_PCM as u16 {
            return match wf.wBitsPerSample {
                16 => Ok(SampleEncoding::Pcm16),
                24 => Ok(SampleEncoding::Pcm24),
                32 => Ok(SampleEncoding::Pcm32),
                b => Err(format!("Unsupported PCM bit depth: {b}")),
            };
        }
        if wf.wFormatTag == WAVE_FORMAT_EXTENSIBLE_TAG {
            let ext = *(wf_ptr.cast::<WAVEFORMATEXTENSIBLE>());
            let sub = ext.SubFormat;
            // IEEE_FLOAT GUID data1 == 0x00000003, PCM GUID data1 == 0x00000001
            if sub.data1 == 0x0000_0003 && wf.wBitsPerSample == 32 {
                return Ok(SampleEncoding::Float32);
            }
            if sub.data1 == 0x0000_0001 {
                return match wf.wBitsPerSample {
                    16 => Ok(SampleEncoding::Pcm16),
                    24 => Ok(SampleEncoding::Pcm24),
                    32 => Ok(SampleEncoding::Pcm32),
                    b => Err(format!("Unsupported Extensible PCM depth: {b}")),
                };
            }
        }
        let tag = wf.wFormatTag;
        Err(format!("Unsupported WASAPI format tag: {tag}"))
    }
}

unsafe fn decode_to_mono(
    data_ptr: *const u8,
    frames: usize,
    channels: usize,
    encoding: SampleEncoding,
    out: &mut Vec<f32>,
) {
    let inv_ch = 1.0 / (channels as f32);
    unsafe {
        match encoding {
            SampleEncoding::Float32 => {
                let slice = std::slice::from_raw_parts(data_ptr.cast::<f32>(), frames * channels);
                for frame in slice.chunks_exact(channels) {
                    let sum: f32 = frame.iter().copied().sum();
                    out.push((sum * inv_ch).clamp(-1.0, 1.0));
                }
            }
            SampleEncoding::Pcm16 => {
                let slice = std::slice::from_raw_parts(data_ptr.cast::<i16>(), frames * channels);
                for frame in slice.chunks_exact(channels) {
                    let sum: f32 = frame.iter().map(|&v| v as f32 / 32768.0).sum();
                    out.push((sum * inv_ch).clamp(-1.0, 1.0));
                }
            }
            SampleEncoding::Pcm24 => {
                let bytes = std::slice::from_raw_parts(data_ptr, frames * channels * 3);
                for frame in bytes.chunks_exact(channels * 3) {
                    let mut sum = 0.0f32;
                    for ch_b in frame.chunks_exact(3) {
                        let raw = ((ch_b[2] as i32) << 24)
                            | ((ch_b[1] as u32 as i32) << 16)
                            | ((ch_b[0] as u32 as i32) << 8);
                        sum += (raw >> 8) as f32 / 8_388_608.0;
                    }
                    out.push((sum * inv_ch).clamp(-1.0, 1.0));
                }
            }
            SampleEncoding::Pcm32 => {
                let slice = std::slice::from_raw_parts(data_ptr.cast::<i32>(), frames * channels);
                for frame in slice.chunks_exact(channels) {
                    let sum: f32 = frame.iter().map(|&v| v as f32 / 2_147_483_648.0).sum();
                    out.push((sum * inv_ch).clamp(-1.0, 1.0));
                }
            }
        }
    }
}
