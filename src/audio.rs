//! WAV reading/writing, pitch-preserving speed change (WSOLA) and text
//! splitting for the model's ~30 s per-call limit.

use std::path::Path;

/// Read a WAV file as mono f32 samples in [-1, 1]. Returns (samples, rate).
pub fn read_wav_mono(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let mut reader =
        hound::WavReader::open(path).map_err(|e| format!("could not open the WAV file: {e}"))?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<Result<_, _>>()
            .map_err(|e| format!("could not read the WAV samples: {e}"))?,
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample.saturating_sub(1))) as f32;
            reader
                .samples::<i32>()
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("could not read the WAV samples: {e}"))?
                .into_iter()
                .map(|s| s as f32 / max)
                .collect()
        }
    };
    if interleaved.is_empty() {
        return Err("the WAV file has no audio".to_string());
    }
    let mono = interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
        .collect();
    Ok((mono, spec.sample_rate))
}

/// Write mono f32 samples as a 16-bit PCM WAV file.
pub fn write_wav(path: &Path, samples: &[f32], sample_rate: u32) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer =
        hound::WavWriter::create(path, spec).map_err(|e| format!("could not create the file: {e}"))?;
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
        writer
            .write_sample(v)
            .map_err(|e| format!("could not write the file: {e}"))?;
    }
    writer
        .finalize()
        .map_err(|e| format!("could not finish the file: {e}"))
}

/// Change speaking speed without changing pitch (WSOLA time-stretch).
/// `speed` 2.0 = twice as fast (half the samples), 0.5 = half speed.
pub fn time_stretch(samples: &[f32], speed: f32) -> Vec<f32> {
    if samples.is_empty() || (speed - 1.0).abs() < 0.001 {
        return samples.to_vec();
    }
    let speed = speed.clamp(0.5, 2.0);
    // Frame ~32 ms at 24 kHz, synthesis hop = frame/4.
    let frame = 768usize;
    let syn_hop = frame / 4;
    let ana_hop = (syn_hop as f32 * speed).max(1.0);
    let search = frame / 2;

    let window: Vec<f32> = (0..frame)
        .map(|i| {
            let x = std::f32::consts::PI * i as f32 / frame as f32;
            x.sin() * x.sin()
        })
        .collect();

    let expected = (samples.len() as f32 / speed) as usize + frame;
    let mut out = vec![0.0f32; expected];
    let mut norm = vec![0.0f32; expected];

    let mut out_pos = 0usize;
    let mut in_pos = 0.0f32;
    let mut first = true;
    while (in_pos as usize) + frame <= samples.len() && out_pos + frame <= out.len() {
        let mut start = in_pos as usize;
        if !first && out_pos > 0 {
            // Find the offset near `start` whose beginning best continues
            // what is already in the output overlap region.
            let overlap = frame - syn_hop;
            let lo = start.saturating_sub(search);
            let hi = (start + search).min(samples.len().saturating_sub(frame));
            let mut best = start;
            let mut best_score = f32::NEG_INFINITY;
            let mut cand = lo;
            while cand <= hi {
                let mut score = 0.0f32;
                let mut energy = 0.0f32;
                for i in 0..overlap {
                    let a = out[out_pos + i];
                    let b = samples[cand + i];
                    score += a * b;
                    energy += b * b;
                }
                let score = score / (energy.sqrt() + 1e-6);
                if score > best_score {
                    best_score = score;
                    best = cand;
                }
                cand += 8; // coarse search is plenty for speech
            }
            start = best;
        }
        for i in 0..frame {
            out[out_pos + i] += samples[start + i] * window[i];
            norm[out_pos + i] += window[i];
        }
        first = false;
        out_pos += syn_hop;
        in_pos += ana_hop;
    }
    let end = (out_pos + frame).min(out.len());
    out.truncate(end);
    for (o, n) in out.iter_mut().zip(norm.iter()) {
        if *n > 1e-4 {
            *o /= n;
        }
    }
    // Trim trailing near-silence left by the final window.
    while out.len() > 1 && out[out.len() - 1].abs() < 1e-4 {
        out.pop();
    }
    out
}

/// Split text into chunks the model can speak in one call (~30 s max).
/// Splits on sentence ends first, then on commas/spaces if still too long.
pub fn split_text(text: &str, max_chars: usize) -> Vec<String> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    let mut sentences: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        current.push(c);
        if matches!(c, '.' | '!' | '?' | '\n') {
            match chars.peek() {
                None => {}
                Some(next) if next.is_whitespace() => {}
                _ => continue,
            }
            let s = current.trim().to_string();
            if !s.is_empty() {
                sentences.push(s);
            }
            current = String::new();
        }
    }
    let tail = current.trim().to_string();
    if !tail.is_empty() {
        sentences.push(tail);
    }

    let mut chunks: Vec<String> = Vec::new();
    let mut chunk = String::new();
    for sentence in sentences {
        for piece in split_long(&sentence, max_chars) {
            if chunk.is_empty() {
                chunk = piece;
            } else if chunk.len() + 1 + piece.len() <= max_chars {
                chunk.push(' ');
                chunk.push_str(&piece);
            } else {
                chunks.push(std::mem::take(&mut chunk));
                chunk = piece;
            }
        }
    }
    if !chunk.is_empty() {
        chunks.push(chunk);
    }
    chunks
}

fn split_long(s: &str, max_chars: usize) -> Vec<String> {
    if s.len() <= max_chars {
        return vec![s.to_string()];
    }
    let mut parts = Vec::new();
    let mut rest = s;
    while rest.len() > max_chars {
        let window = &rest[..max_chars];
        let cut = window
            .rfind(", ")
            .map(|i| i + 1)
            .or_else(|| window.rfind(' '))
            .unwrap_or(max_chars);
        let (head, tail) = rest.split_at(cut);
        parts.push(head.trim().to_string());
        rest = tail.trim_start();
    }
    if !rest.is_empty() {
        parts.push(rest.to_string());
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * 220.0 * i as f32 / 24_000.0).sin() * 0.5)
            .collect()
    }

    #[test]
    fn stretch_speeds_up_and_slows_down() {
        let input = tone(48_000); // 2 s
        let fast = time_stretch(&input, 2.0);
        let slow = time_stretch(&input, 0.5);
        let same = time_stretch(&input, 1.0);
        assert_eq!(same.len(), input.len());
        assert!(fast.len() < 30_000, "fast len {}", fast.len());
        assert!(slow.len() > 80_000, "slow len {}", slow.len());
        assert!(fast.iter().all(|s| s.is_finite() && s.abs() <= 1.5));
        assert!(slow.iter().all(|s| s.is_finite() && s.abs() <= 1.5));
    }

    #[test]
    fn split_keeps_sentences_and_limits_length() {
        let text = "Hello there. This is a test! Does it work? Yes it does";
        let chunks = split_text(text, 40);
        assert!(chunks.iter().all(|c| c.len() <= 40));
        assert_eq!(chunks.join(" "), text);
        assert!(split_text("   ", 40).is_empty());
        let long = "word ".repeat(200);
        assert!(split_text(&long, 100).iter().all(|c| c.len() <= 100));
    }

    #[test]
    fn wav_round_trip() {
        let dir = std::env::temp_dir().join("rashad-voice-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("roundtrip.wav");
        let samples = tone(2_400);
        write_wav(&path, &samples, 24_000).unwrap();
        let (back, rate) = read_wav_mono(&path).unwrap();
        assert_eq!(rate, 24_000);
        assert_eq!(back.len(), samples.len());
        assert!((back[100] - samples[100]).abs() < 0.001);
    }
}
