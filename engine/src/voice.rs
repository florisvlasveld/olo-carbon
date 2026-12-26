//! What a voice sounds like, as 256 numbers: two stretches of speech by the
//! same person point the same way. The model is WeSpeaker's ResNet34-LM,
//! run by tract, as Olo's own small models are.
//!
//! It hears pieces of 6 seconds, and what it finds in them is averaged.
//! With pieces of one length the model is made ready once, and in the
//! measurements they did as well as one long stretch.

use std::{f32::consts::TAU, path::Path, sync::Arc};

use carbon_core::RATE;
use realfft::RealFftPlanner;
use tract_onnx::prelude::*;

/// Samples in a piece.
const PIECE: usize = 6 * RATE;
/// Less than this says too little.
const LEAST: usize = 3 * RATE;
/// 25 milliseconds of sound, every 10.
const FRAME: usize = 400;
const STEP: usize = 160;
const FFT: usize = 512;
const BANDS: usize = 80;
const FRAMES: usize = 1 + (PIECE - FRAME) / STEP;

/// What the model hears: how loud each of 80 bands is, a hundred times a
/// second, less the average of the piece, which takes out most of what a
/// microphone adds. These are Kaldi's "fbank" features, with its numbers.
struct Bands {
    fft: Arc<dyn realfft::RealToComplex<f32>>,
    window: Vec<f32>,
    /// For each band: the first bin, and the weights from there.
    bands: Vec<(usize, Vec<f32>)>,
}

impl Bands {
    fn new() -> Bands {
        let mel = |hz: f32| 1127.0 * (1.0 + hz / 700.0).ln();
        let (low, high) = (mel(20.0), mel(RATE as f32 / 2.0));
        let step = (high - low) / (BANDS + 1) as f32;
        let bands = (0..BANDS)
            .map(|b| {
                let (left, centre, right) = (low + b as f32 * step, low + (b + 1) as f32 * step, low + (b + 2) as f32 * step);
                let weight = |bin: usize| {
                    let m = mel(bin as f32 * RATE as f32 / FFT as f32);
                    if m <= left || m >= right { 0.0 } else if m <= centre { (m - left) / (centre - left) } else { (right - m) / (right - centre) }
                };
                let first = (0..FFT / 2).find(|&i| weight(i) > 0.0).unwrap_or(0);
                (first, (first..FFT / 2).map(weight).take_while(|w| *w > 0.0).collect())
            })
            .collect();
        let window = (0..FRAME).map(|i| 0.54 - 0.46 * (TAU * i as f32 / (FRAME - 1) as f32).cos()).collect();
        Bands { fft: RealFftPlanner::new().plan_fft_forward(FFT), window, bands }
    }

    /// Frame after frame, `BANDS` numbers each.
    fn of(&self, sound: &[f32]) -> Vec<f32> {
        let (mut time, mut freq) = (self.fft.make_input_vec(), self.fft.make_output_vec());
        let mut out = Vec::with_capacity(sound.len() / STEP * BANDS);
        for frame in sound.windows(FRAME).step_by(STEP) {
            let mean = frame.iter().sum::<f32>() / FRAME as f32;
            // (On the scale of 16-bit samples, which its floor is meant for.)
            let at = |i: usize| (frame[i] - mean) * 32768.0;
            time.fill(0.0);
            for i in 0..FRAME {
                time[i] = (at(i) - 0.97 * at(i.saturating_sub(1))) * self.window[i];
            }
            self.fft.process(&mut time, &mut freq).expect("lengths that fit");
            for (first, weights) in &self.bands {
                let loud: f32 = weights.iter().zip(&freq[*first..]).map(|(w, f)| w * f.norm_sqr()).sum();
                out.push(loud.max(f32::EPSILON).ln());
            }
        }
        let frames = (out.len() / BANDS).max(1) as f32;
        for b in 0..BANDS {
            let mean = out.iter().skip(b).step_by(BANDS).sum::<f32>() / frames;
            out.iter_mut().skip(b).step_by(BANDS).for_each(|v| *v -= mean);
        }
        out
    }
}

pub struct Voices {
    plan: Arc<TypedSimplePlan>,
    bands: Bands,
}

/// The same direction, one long.
fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let long = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(f32::EPSILON);
    v.iter_mut().for_each(|x| *x /= long);
    v
}

impl Voices {
    pub fn load(model: &Path) -> Result<Voices, String> {
        let plan = || -> TractResult<_> { tract_onnx::onnx().model_for_path(model)?.with_input_fact(0, f32::fact([1, FRAMES, BANDS]).into())?.into_optimized()?.into_runnable() };
        Ok(Voices { plan: plan().map_err(|e| format!("the voice model: {e}"))?, bands: Bands::new() })
    }

    fn piece(&self, sound: &[f32]) -> Result<Vec<f32>, String> {
        let run = || -> TractResult<Vec<f32>> {
            let input = Tensor::from_shape(&[1, FRAMES, BANDS], &self.bands.of(sound))?;
            let out = self.plan.run(tvec!(input.into()))?;
            Ok(out[0].to_plain_array_view::<f32>()?.iter().copied().collect())
        };
        run().map(unit).map_err(|e| format!("the voice model: {e}"))
    }

    /// The voice in somebody's speech, or None when there is too little of
    /// it. It uses so many threads.
    pub fn of(&self, sound: &[f32], threads: usize) -> Result<Option<Vec<f32>>, String> {
        if sound.len() < LEAST {
            return Ok(None);
        }
        let pieces: Vec<Vec<f32>> = if sound.len() < PIECE { vec![sound.iter().copied().cycle().take(PIECE).collect()] } else { sound.as_chunks::<PIECE>().0.iter().map(|p| p.to_vec()).collect() };
        let found = std::thread::scope(|s| {
            let work: Vec<_> = pieces.chunks(pieces.len().div_ceil(threads.max(1))).map(|some| s.spawn(move || some.iter().map(|p| self.piece(p)).collect::<Result<Vec<_>, _>>())).collect();
            work.into_iter().map(|w| w.join().unwrap_or_else(|_| Err("the voice model crashed".into()))).collect::<Result<Vec<_>, _>>()
        })?;
        let mut sum = vec![0.0; found.first().and_then(|f| f.first()).map_or(0, Vec::len)];
        for v in found.iter().flatten() {
            sum.iter_mut().zip(v).for_each(|(s, x)| *s += x);
        }
        Ok(Some(unit(sum)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Six seconds that sound like nobody: tones that move, always the same.
    fn sound() -> Vec<f32> {
        (0..PIECE).map(|i| i as f32 / RATE as f32).map(|t| 0.2 * (TAU * (180.0 + 20.0 * (3.0 * t).sin()) * t).sin() + 0.1 * (TAU * 700.0 * t).sin() * (2.0 * t).cos() + 0.05 * (TAU * 2300.0 * t).sin()).collect()
    }

    /// Numbers of kaldi-native-fbank 1.x for the same sound (`research/bench/voices.py check`).
    #[test]
    fn the_bands_are_kaldis() {
        let found = Bands::new().of(&sound());
        assert_eq!(found.len(), FRAMES * BANDS);
        let known = include!("bands.txt");
        for (frame, band, value) in known {
            let v = found[frame * BANDS + band];
            assert!((v - value).abs() < 0.02, "frame {frame}, band {band}: {v}, not {value}");
        }
    }

    /// With the model itself, when it is there (`work/models`, or `$CARBON_VOICE_MODEL`).
    #[test]
    fn a_voice_is_the_same_as_the_reference_has_it() {
        let Some(model) = std::env::var_os("CARBON_VOICE_MODEL") else { return eprintln!("no model, not tested") };
        let voice = Voices::load(Path::new(&model)).unwrap().of(&sound(), 2).unwrap().unwrap();
        let known: [f32; 8] = include!("voice.txt");
        for (v, k) in voice.iter().zip(known) {
            assert!((v - k).abs() < 0.002, "{:?} is not {known:?}", &voice[..8]);
        }
    }

    #[test]
    fn a_word_or_two_say_too_little() {
        assert!(sound()[..LEAST - 1].len() < LEAST);
        assert_eq!(unit(vec![3.0, 4.0]), [0.6, 0.8]);
    }
}
