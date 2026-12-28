//! Потоковая нормализация одного трека. Время считаем по кадрам PCM, а не по вызовам из Kotlin.

use std::sync::{Arc, Mutex};

use mcrate_core::loudness::{DEFAULT_TARGET_LUFS, LoudnessMeter, gain_for};

/// Один замер и один плавный переход за 400 мс звука.
const INTERVAL_MS: u64 = 400;
/// У PCM16 отрицательная граница шкалы равна -32768.
const FULL_SCALE: f32 = 32768.0;

/// Для нового трека или формата нужен новый экземпляр: замер охватывает весь поток с его начала.
#[derive(uniffi::Object)]
pub struct PcmNormalizer {
    channels: usize,
    state: Mutex<Stream>,
}

struct Stream {
    meter: LoudnessMeter,
    interval_frames: u32,
    frames_left: u32,
    gain: f64,
    gain_step: f64,
}

#[uniffi::export]
impl PcmNormalizer {
    #[uniffi::constructor]
    pub fn new(channels: u16, sample_rate: u32) -> Arc<Self> {
        let interval_frames = (u64::from(sample_rate) * INTERVAL_MS).div_ceil(1000) as u32;
        let state = Stream {
            meter: LoudnessMeter::new(channels, sample_rate),
            interval_frames,
            frames_left: interval_frames,
            gain: 1.0,
            gain_step: 1.0,
        };
        Arc::new(Self { channels: usize::from(channels), state: Mutex::new(state) })
    }

    /// Вход и выход — PCM16LE с чередующимися каналами. Передавайте целые кадры:
    /// неполный хвост остаётся без изменений, длина буфера сохраняется.
    pub fn process(&self, mut pcm: Vec<u8>) -> Vec<u8> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if self.channels == 0 || state.interval_frames == 0 {
            return pcm;
        }
        let (samples, _) = pcm.as_chunks_mut::<2>();
        for frame in samples.chunks_exact_mut(self.channels) {
            state.process_frame(frame);
        }
        pcm
    }
}

impl Stream {
    fn process_frame(&mut self, frame: &mut [[u8; 2]]) {
        for &bytes in frame.iter() {
            self.meter.push_one(f32::from(i16::from_le_bytes(bytes)) / FULL_SCALE);
        }

        // Новый пик может прийти посреди подъёма. Сразу ограничиваем усиление всех каналов
        // по нему, не дожидаясь очередного расчёта LUFS и не меняя баланс каналов.
        self.gain *= self.gain_step;
        let mut gain = self.gain as f32;
        if gain * self.meter.peak() > 1.0 {
            gain = self.meter.peak().recip();
        }
        if gain != 1.0 {
            for bytes in frame {
                let scaled = f32::from(i16::from_le_bytes(*bytes)) * gain;
                // Приведение к i16 с насыщением учитывает, что положительный максимум — 32767.
                *bytes = (scaled.round() as i16).to_le_bytes();
            }
        }

        self.frames_left -= 1;
        if self.frames_left == 0 {
            self.frames_left = self.interval_frames;
            let target = self.meter.finish().map_or(1.0, |l| gain_for(l, DEFAULT_TARGET_LUFS));
            // Постоянный множитель на кадр даёт линейный переход в дБ без powf на каждом кадре.
            self.gain_step = (f64::from(target) / self.gain).powf(1.0 / f64::from(self.interval_frames));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATE: u32 = 48_000;
    const BLOCK: usize = 19_200; // 400 мс при 48 кГц

    fn tone(amplitude: f64, channels: usize, frames: usize) -> Vec<u8> {
        (0..frames)
            .flat_map(|n| {
                let sample = (amplitude * (TAU * 997.0 * n as f64 / f64::from(RATE)).cos()).round() as i16;
                std::iter::repeat_n(sample.to_le_bytes(), channels).flatten()
            })
            .collect()
    }

    fn peak(pcm: &[u8]) -> f32 {
        pcm.as_chunks::<2>().0.iter().map(|&b| f32::from(i16::from_le_bytes(b)).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn measures_original_pcm_and_ramps_to_minus_14_lufs_over_400_ms() {
        let target = FULL_SCALE * 10f32.powf(-14.0 / 20.0);
        for amplitude in [3000.0, 26000.0] {
            let normalizer = PcmNormalizer::new(1, RATE);
            let input = tone(amplitude, 1, BLOCK * 5);
            let output = normalizer.process(input.clone());
            assert_eq!(&output[..BLOCK * 2], &input[..BLOCK * 2]);
            // На середине перехода в дБ ожидаем среднее геометрическое амплитуд.
            let middle = peak(&output[BLOCK * 3..BLOCK * 3 + 96]);
            let expected = (amplitude as f32 * target).sqrt();
            assert!((middle / expected - 1.0).abs() < 0.02, "{middle} вместо {expected}");
            // Если измерять уже обработанный звук, усиление начнёт дрейфовать от цели.
            for block in output[BLOCK * 4..].chunks_exact(BLOCK * 2) {
                assert!((peak(block) / target - 1.0).abs() < 0.01);
            }
        }
    }

    #[test]
    fn a_change_in_loudness_does_not_retarget_the_ramp_before_the_next_400_ms() {
        let normalizer = PcmNormalizer::new(1, RATE);
        normalizer.process(tone(1000.0, 1, BLOCK));
        // Первый замер требует усиления в 4 раза. Даже если следующий блок громче,
        // первый переход должен завершиться без пересчётов по промежуточным блокам 100 мс.
        let louder = tone(8000.0, 1, BLOCK);
        let ramp = normalizer.process(louder.clone());
        assert!((peak(&ramp) - 32000.0).abs() < 100.0);
        let next = normalizer.process(louder);
        assert!(peak(&next[BLOCK..]) < 22000.0);
    }

    #[test]
    fn stereo_result_is_independent_of_buffer_size() {
        let input = tone(24000.0, 2, BLOCK * 3);
        let whole = PcmNormalizer::new(2, RATE).process(input.clone());
        let normalizer = PcmNormalizer::new(2, RATE);
        let split: Vec<_> = input.chunks(137 * 4).flat_map(|chunk| normalizer.process(chunk.to_vec())).collect();
        assert_eq!(whole.len(), input.len());
        assert!(whole == split);
        assert!(whole.chunks_exact(4).all(|frame| frame[..2] == frame[2..]));
        assert!(peak(&whole[BLOCK * 8..]) < 7000.0);
    }

    #[test]
    fn new_peak_limits_both_channels_immediately_and_preserves_polarity() {
        let normalizer = PcmNormalizer::new(2, RATE);
        normalizer.process(tone(1000.0, 2, BLOCK * 2));
        let boosted = normalizer.process(tone(1000.0, 2, 1));
        assert_eq!(peak(&boosted), 4000.0);
        let samples = [12000i16, -24000, i16::MAX, i16::MIN, 3000, -3000];
        let bytes = normalizer.process(samples.into_iter().flat_map(i16::to_le_bytes).collect());
        let result: Vec<_> = bytes.as_chunks::<2>().0.iter().copied().map(i16::from_le_bytes).collect();
        assert_eq!(result, [16384, i16::MIN, i16::MAX, i16::MIN, 3000, -3000]);
    }

    #[test]
    fn silence_empty_buffers_and_incomplete_frames_are_unchanged() {
        let normalizer = PcmNormalizer::new(2, RATE);
        assert!(normalizer.process(Vec::new()).is_empty());
        let silence = vec![0; BLOCK * 8];
        assert!(normalizer.process(silence.clone()) == silence);
        normalizer.process(tone(30000.0, 2, BLOCK * 3));
        let output = normalizer.process(vec![0, 64, 0, 64, 0, 64, 123]);
        assert_eq!(output.len(), 7);
        assert_ne!(output[..2], [0, 64]);
        assert_eq!(output[4..], [0, 64, 123]);
    }
}
