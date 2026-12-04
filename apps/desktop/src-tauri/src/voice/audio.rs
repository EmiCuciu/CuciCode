pub const WHISPER_SAMPLE_RATE: u32 = 16_000;

/// Converts interleaved samples at any rate and channel count to the mono 16 kHz
/// signal whisper expects, averaging channels and resampling by linear interpolation.
pub fn to_mono_16k(samples: &[f32], channels: u16, sample_rate: u32) -> Vec<f32> {
    let channels = usize::from(channels.max(1));
    let mono: Vec<f32> = samples
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect();
    if sample_rate == WHISPER_SAMPLE_RATE || mono.is_empty() || sample_rate == 0 {
        return mono;
    }
    let ratio = f64::from(sample_rate) / f64::from(WHISPER_SAMPLE_RATE);
    let output_len = (mono.len() as f64 / ratio).floor() as usize;
    (0..output_len)
        .map(|index| {
            let position = index as f64 * ratio;
            let left = position.floor() as usize;
            let right = (left + 1).min(mono.len() - 1);
            let fraction = (position - left as f64) as f32;
            mono[left] * (1.0 - fraction) + mono[right] * fraction
        })
        .collect()
}

#[cfg(test)]
#[path = "../../tests/unit/voice/audio.rs"]
mod tests;
