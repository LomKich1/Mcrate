//! Фоновый замер громкости файла: декодирование, проверка формата и отмена.

use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub use mcrate_core::loudness::Loudness;
use mcrate_core::loudness::LoudnessMeter;
use rodio::{Decoder, Source};

use crate::AudioError;

/// Чем кончился замер файла.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Measured {
    Done(Loudness),
    /// Измерить нечего: тишина (всё ниже -70 LUFS), трек короче 400 мс или в файле
    /// посреди трека поменялся формат звука.
    Unmeasurable,
    /// Замер прервали флагом отмены.
    Cancelled,
}

/// Как часто (в отсчётах) замер файла смотрит на флаг отмены и на смену формата звука.
const CHECK_EVERY: usize = 1 << 16;

/// Декодирует файл целиком и измеряет громкость. Работает долго (весь трек), поэтому зовите
/// из фонового потока; флаг `cancel` позволяет прервать замер.
pub fn measure_file(path: &Path, cancel: &AtomicBool) -> Result<Measured, AudioError> {
    let file = File::open(path)?;
    let mut decoder = Decoder::try_from(file)?;
    let channels = decoder.channels().get();
    let sample_rate = decoder.sample_rate().get();
    let mut meter = LoudnessMeter::new(channels, sample_rate);

    let mut buffer = Vec::with_capacity(CHECK_EVERY);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Measured::Cancelled);
        }
        if decoder.channels().get() != channels || decoder.sample_rate().get() != sample_rate {
            return Ok(Measured::Unmeasurable); // формат поменялся на ходу: честно считать нечем
        }
        buffer.clear();
        buffer.extend(decoder.by_ref().take(CHECK_EVERY));
        if buffer.is_empty() {
            break; // файл кончился
        }
        meter.push(&buffer);
    }
    Ok(match meter.finish() {
        Some(loudness) => Measured::Done(loudness),
        None => Measured::Unmeasurable,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    /// Пишет 16-битный WAV с синусом: `channels` каналов, `rate` Гц.
    fn write_wav(path: &Path, samples_f32: &[f32], channels: u16, rate: u32) {
        let data: Vec<u8> = samples_f32.iter().flat_map(|s| ((s * 32767.0) as i16).to_le_bytes()).collect();
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
        wav.extend_from_slice(&(channels * 2).to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);
        std::fs::write(path, wav).unwrap();
    }

    fn temp_wav(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mcrate-loudness-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn measures_a_real_wav_file() {
        let path = temp_wav("tone.wav");
        let samples: Vec<_> = (0..44_100 * 3).flat_map(|n| [0.5 * (TAU * 997.0 * n as f32 / 44_100.0).sin(); 2]).collect();
        write_wav(&path, &samples, 2, 44_100);
        let cancel = AtomicBool::new(false);
        let Measured::Done(l) = measure_file(&path, &cancel).unwrap() else { panic!("ждали Done") };
        // Амплитуда 0,5 в двух каналах: 0 - 6,02 = -6,02 LUFS (допуск на 16-битное округление)
        assert!((l.lufs + 6.02).abs() < 0.1, "{} LUFS", l.lufs);
        assert!((l.peak - 0.5).abs() < 0.01, "пик {}", l.peak);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn silent_file_is_unmeasurable_and_cancel_is_respected() {
        let path = temp_wav("silent.wav");
        write_wav(&path, &vec![0.0; 44_100 * 2 * 2], 2, 44_100);
        assert_eq!(measure_file(&path, &AtomicBool::new(false)).unwrap(), Measured::Unmeasurable);
        assert_eq!(measure_file(&path, &AtomicBool::new(true)).unwrap(), Measured::Cancelled);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_file_is_an_error() {
        let result = measure_file(Path::new("/нет/такого/файла.wav"), &AtomicBool::new(false));
        assert!(result.is_err());
    }
}
