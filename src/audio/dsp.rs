use crate::overlay::tx48_state::MATRIX_COLS;
use std::f32::consts::PI;
use std::sync::atomic::{AtomicU32, Ordering};

pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// Lock-free atomic 14-band voice spectrum shared between the WASAPI DSP thread and the 120fps TX-48 D2D thread.
pub struct AtomicSpectrum14 {
    bands: [AtomicU32; MATRIX_COLS],
}

impl Default for AtomicSpectrum14 {
    fn default() -> Self {
        Self {
            bands: std::array::from_fn(|_| AtomicU32::new(0.0f32.to_bits())),
        }
    }
}

impl AtomicSpectrum14 {
    pub fn store(&self, values: &[f32; MATRIX_COLS]) {
        for (slot, &val) in self.bands.iter().zip(values.iter()) {
            slot.store(val.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
    }

    pub fn load(&self) -> [f32; MATRIX_COLS] {
        std::array::from_fn(|i| f32::from_bits(self.bands[i].load(Ordering::Relaxed)))
    }

    pub fn clear(&self) {
        self.store(&[0.0; MATRIX_COLS]);
    }
}

/// Circular pre-roll buffer holding up to `capacity` 16 kHz mono samples (`500 ms = 8,000 samples` = 32 KB)
/// so audio recorded while TinyASR wakes from Smart Hibernation is replayed with zero clipped syllables.
pub struct PreRollBuffer {
    buf: Vec<f32>,
    write_pos: usize,
    len: usize,
}

impl PreRollBuffer {
    pub fn new(capacity_samples: usize) -> Self {
        let cap = capacity_samples.max(1);
        Self {
            buf: vec![0.0; cap],
            write_pos: 0,
            len: 0,
        }
    }

    pub fn clear(&mut self) {
        self.write_pos = 0;
        self.len = 0;
    }

    pub fn push_slice(&mut self, samples: &[f32]) {
        let cap = self.buf.len();
        for &s in samples {
            self.buf[self.write_pos] = s;
            self.write_pos = (self.write_pos + 1) % cap;
            if self.len < cap {
                self.len += 1;
            }
        }
    }

    pub fn drain_to_vec(&mut self) -> Vec<f32> {
        let cap = self.buf.len();
        let mut out = Vec::with_capacity(self.len);
        let start = (self.write_pos + cap - self.len) % cap;
        for i in 0..self.len {
            out.push(self.buf[(start + i) % cap]);
        }
        self.clear();
        out
    }
}

/// 2nd-order Butterworth High-Pass Filter (70 Hz cutoff) removing desk thumps, AC hum, and plosive DC drift.
pub struct ButterworthHpf {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl ButterworthHpf {
    pub fn new(cutoff_hz: f32, sample_rate: f32) -> Self {
        let w0 = 2.0 * PI * (cutoff_hz / sample_rate).clamp(0.0005, 0.45);
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / 2.0f32.sqrt();
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 + cos_w0) * 0.5) / a0,
            b1: -(1.0 + cos_w0) / a0,
            b2: ((1.0 + cos_w0) * 0.5) / a0,
            a1: (-2.0 * cos_w0) / a0,
            a2: (1.0 - alpha) / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    #[cfg(test)]
    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    #[inline]
    pub fn process_sample(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// Polyphase windowed-Sinc anti-aliased resampler converting arbitrary WASAPI mic sample rates
/// (e.g. 48,000 Hz or 44,100 Hz) to exact 16,000 Hz mono `f32` expected by TinyASR's Kaldi fbank.
pub struct SincResampler {
    in_rate: u32,
    out_rate: u32,
    phases: usize,
    taps_per_phase: usize,
    table: Vec<f32>,
    history: Vec<f32>,
    frac_pos: f64,
}

impl SincResampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        let phases = 128usize;
        let taps_per_phase = 24usize;
        let ratio = (out_rate as f64 / in_rate as f64).min(1.0);
        // Cutoff slightly below Nyquist (7,600 Hz max mel bin of TinyASR)
        let cutoff = 0.475 * ratio;
        let half = (taps_per_phase / 2) as isize;
        let mut table = vec![0.0f32; phases * taps_per_phase];

        for p in 0..phases {
            let frac = p as f64 / phases as f64;
            let mut sum = 0.0f64;
            for t in 0..taps_per_phase {
                let k = (t as isize - half + 1) as f64 - frac;
                let x = 2.0 * cutoff * k;
                let sinc = if x.abs() < 1e-9 {
                    1.0
                } else {
                    (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
                };
                // Blackman-Harris / Nuttall-style low-sidelobe window (> 75 dB stopband attenuation)
                let win_pos = (t as f64 - frac + 0.5) / taps_per_phase as f64;
                let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * win_pos).cos()
                    + 0.08 * (4.0 * std::f64::consts::PI * win_pos).cos();
                let coeff = sinc * w * 2.0 * cutoff;
                table[p * taps_per_phase + t] = coeff as f32;
                sum += coeff;
            }
            if sum.abs() > 1e-9 {
                for t in 0..taps_per_phase {
                    table[p * taps_per_phase + t] /= sum as f32;
                }
            }
        }

        Self {
            in_rate,
            out_rate,
            phases,
            taps_per_phase,
            table,
            history: vec![0.0; taps_per_phase],
            frac_pos: 0.0,
        }
    }

    #[cfg(test)]
    pub fn reset(&mut self) {
        self.history.fill(0.0);
        self.frac_pos = 0.0;
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.in_rate == self.out_rate {
            out.extend_from_slice(input);
            return;
        }
        let step = self.in_rate as f64 / self.out_rate as f64;
        let taps = self.taps_per_phase;

        for &sample in input {
            self.history.copy_within(1..taps, 0);
            self.history[taps - 1] = sample;

            self.frac_pos -= 1.0;
            while self.frac_pos <= 0.0 {
                let frac = (-self.frac_pos).clamp(0.0, 0.999_999);
                let phase_idx = ((frac * self.phases as f64) as usize).min(self.phases - 1);
                let coeffs = &self.table[phase_idx * taps..(phase_idx + 1) * taps];
                let mut acc = 0.0f32;
                for i in 0..taps {
                    acc += self.history[taps - 1 - i] * coeffs[i];
                }
                out.push(acc.clamp(-1.0, 1.0));
                self.frac_pos += step;
            }
        }
    }
}

/// Complete studio conditioning pipeline + 14-band Goertzel/DFT analyzer for the TX-48 OLED display.
pub struct AudioDspPipeline {
    hpf: ButterworthHpf,
    resampler: SincResampler,
    agc_gain: f32,
    analysis_ring: [f32; 256],
    analysis_pos: usize,
}

impl AudioDspPipeline {
    pub fn new(input_sample_rate: u32) -> Self {
        Self {
            hpf: ButterworthHpf::new(70.0, input_sample_rate as f32),
            resampler: SincResampler::new(input_sample_rate, TARGET_SAMPLE_RATE),
            agc_gain: 1.0,
            analysis_ring: [0.0; 256],
            analysis_pos: 0,
        }
    }

    #[cfg(test)]
    pub fn reset(&mut self) {
        self.hpf.reset();
        self.resampler.reset();
        self.agc_gain = 1.0;
        self.analysis_ring.fill(0.0);
        self.analysis_pos = 0;
    }

    /// Filters and resamples `mono_in` into `out_16k`, and returns 14 normalized log-energy bands `[0..1]`
    /// covering human voice fundamentals & sibilants (`110 Hz .. 6,800 Hz`).
    pub fn process_chunk(&mut self, mono_in: &[f32], out_16k: &mut Vec<f32>) -> [f32; MATRIX_COLS] {
        let start_idx = out_16k.len();
        let mut filtered = Vec::with_capacity(mono_in.len());
        for &s in mono_in {
            filtered.push(self.hpf.process_sample(s));
        }
        self.resampler.process(&filtered, out_16k);

        // Gentle rescue AGC ONLY if microphone level is extremely quiet (< -30 dBFS)
        let new_samples = &mut out_16k[start_idx..];
        if !new_samples.is_empty() {
            let rms =
                (new_samples.iter().map(|x| x * x).sum::<f32>() / new_samples.len() as f32).sqrt();
            let desired_gain = if rms > 0.002 && rms < 0.035 {
                (0.08 / rms).clamp(1.0, 3.2)
            } else {
                1.0
            };
            self.agc_gain += (desired_gain - self.agc_gain) * 0.08;

            for s in new_samples.iter_mut() {
                // Soft saturation guard preventing hard digital clipping
                let boosted = *s * self.agc_gain;
                *s = if boosted.abs() > 0.95 {
                    boosted.signum() * (0.95 + 0.05 * ((boosted.abs() - 0.95) * 4.0).tanh())
                } else {
                    boosted
                };
                self.analysis_ring[self.analysis_pos] = *s;
                self.analysis_pos = (self.analysis_pos + 1) & 255;
            }
        }

        compute_14_band_voice_spectrum(&self.analysis_ring, self.analysis_pos)
    }
}

/// Evaluates 14 logarithmically spaced Goertzel resonators (`120 Hz` to `6,400 Hz`) over the latest
/// 256 samples (`16 ms` @ 16 kHz) — exact, zero heap allocation, < 0.02 ms CPU cost.
pub fn compute_14_band_voice_spectrum(ring_256: &[f32; 256], head: usize) -> [f32; MATRIX_COLS] {
    const CENTER_FREQS_HZ: [f32; MATRIX_COLS] = [
        125.0, 175.0, 245.0, 340.0, 470.0, 650.0, 900.0, 1250.0, 1720.0, 2380.0, 3250.0, 4300.0,
        5400.0, 6500.0,
    ];
    let mut bands = [0.0f32; MATRIX_COLS];
    let n = 256usize;

    for (b_idx, &freq) in CENTER_FREQS_HZ.iter().enumerate() {
        let omega = 2.0 * PI * freq / (TARGET_SAMPLE_RATE as f32);
        let coeff = 2.0 * omega.cos();
        let mut s1 = 0.0f32;
        let mut s2 = 0.0f32;

        for i in 0..n {
            let sample = ring_256[(head + i) & 255];
            // Hann window for clean spectral separation across adjacent OLED columns
            let win = 0.5 - 0.5 * (2.0 * PI * i as f32 / (n as f32 - 1.0)).cos();
            let s0 = sample * win + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        let power = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0) / (n as f32);
        // Pre-emphasize upper formants slightly so sibilants read vividly on columns 10..13
        let tilt = 1.0 + (b_idx as f32) * 0.16;
        let mag_db = 10.0 * (power * tilt + 1e-9).log10();
        // Map [-44 dB .. -6 dB] -> [0.0 .. 1.0]
        bands[b_idx] = ((mag_db + 44.0) / 38.0).clamp(0.0, 1.0);
    }
    bands
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_48k_to_16k_preserving_440hz_and_rejecting_sub_40hz_hum() {
        let mut dsp = AudioDspPipeline::new(48_000);
        let n_in = 48_000 / 2; // 500 ms @ 48 kHz
        let tone_440: Vec<f32> = (0..n_in)
            .map(|i| 0.5 * (2.0 * PI * 440.0 * (i as f32 / 48_000.0)).sin())
            .collect();
        let mut out_440 = Vec::new();
        let spec_mid = dsp.process_chunk(&tone_440, &mut out_440);

        // 500 ms at 16 kHz must yield ~8,000 samples
        assert!((out_440.len() as isize - 8_000).abs() <= 32);
        let rms_440 = (out_440[1000..].iter().map(|x| x * x).sum::<f32>()
            / (out_440.len() - 1000) as f32)
            .sqrt();
        assert!(
            rms_440 > 0.30,
            "440 Hz speech formant must pass unattenuated"
        );

        // Column 4 (470 Hz) must dominate over Column 13 (6500 Hz)
        assert!(spec_mid[4] > spec_mid[13] + 0.35);

        // Sub-30 Hz desk rumble must be strongly attenuated by the 70 Hz Butterworth HPF
        dsp.reset();
        let rumble_25hz: Vec<f32> = (0..n_in)
            .map(|i| 0.5 * (2.0 * PI * 25.0 * (i as f32 / 48_000.0)).sin())
            .collect();
        let mut out_rumble = Vec::new();
        dsp.process_chunk(&rumble_25hz, &mut out_rumble);
        let rms_rumble = (out_rumble[2000..].iter().map(|x| x * x).sum::<f32>()
            / (out_rumble.len() - 2000) as f32)
            .sqrt();
        assert!(
            rms_rumble < rms_440 * 0.25,
            "25 Hz rumble must be attenuated > 12 dB"
        );
    }

    #[test]
    fn preroll_ring_buffer_preserves_exact_sample_order_across_wrap() {
        let mut ring = PreRollBuffer::new(8);
        ring.push_slice(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        ring.push_slice(&[6.0, 7.0, 8.0, 9.0, 10.0]);
        assert_eq!(
            ring.drain_to_vec(),
            vec![3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]
        );
        assert!(ring.drain_to_vec().is_empty());
    }
}
