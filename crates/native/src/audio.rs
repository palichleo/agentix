use serde_json::{Value, json};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};

// Only inspect the mono PCM16 replies written by our adapters. Decoding the user's
// recordings (other sample rates, float, stereo...) stays with the audio runtimes.
pub fn inspect(mut wav: impl Read + Seek, tail_ms: Option<u32>) -> io::Result<Value> {
    let invalid = || io::Error::new(ErrorKind::InvalidData, "Réponse WAV invalide");
    let mut riff = [0; 12];
    wav.read_exact(&mut riff)?;
    if &riff[..4] != b"RIFF" || &riff[8..] != b"WAVE" {
        return Err(invalid());
    }
    let mut rate = 0;
    let mut header = [0; 8];
    loop {
        wav.read_exact(&mut header)?;
        let len = u32::from_le_bytes(header[4..].try_into().unwrap());
        let next = wav.stream_position()? + u64::from(len) + u64::from(len % 2);
        match &header[..4] {
            b"fmt " if len >= 16 => {
                let mut fmt = [0; 16];
                wav.read_exact(&mut fmt)?;
                if fmt[..4] != [1, 0, 1, 0] || fmt[14..] != [16, 0] {
                    return Err(invalid());
                }
                rate = u32::from_le_bytes(fmt[4..8].try_into().unwrap());
            }
            b"data" if rate > 0 && len > 0 && len % 2 == 0 => {
                let mut buffer = [0; 8192];
                let mut remaining = len as usize;
                let mut peak = 0;
                let mut active = 0_u32;
                let samples = len / 2;
                let tail = tail_ms.map(|ms| (u64::from(rate) * u64::from(ms)).div_ceil(1000));
                let mut tail_active = 0_u32;
                let mut full_scale = 0_u32;
                let mut run = 0_u32;
                let mut longest = 0;
                let mut position = 0_u32;
                while remaining > 0 {
                    let size = remaining.min(buffer.len());
                    wav.read_exact(&mut buffer[..size])?;
                    for &pair in buffer[..size].as_chunks::<2>().0 {
                        let sample = i16::from_le_bytes(pair);
                        let level = sample.unsigned_abs();
                        peak = peak.max(level);
                        if matches!(sample, i16::MIN | i16::MAX) {
                            full_scale += 1;
                            run += 1;
                            longest = longest.max(run);
                        } else {
                            run = 0;
                        }
                        if level >= 328 {
                            // -40 dBFS
                            active += 1;
                            if tail.is_some_and(|n| u64::from(samples - position) <= n) {
                                tail_active += 1;
                            }
                        }
                        position += 1;
                    }
                    remaining -= size;
                }
                return Ok(json!({
                    "sampleRate": rate,
                    "durationMs": u64::from(len) * 500 / u64::from(rate),
                    "peak": peak,
                    "audible": active >= rate.div_ceil(100),
                    "fullScaleSamples": full_scale,
                    "longestFullScaleRun": longest,
                    "sustainedClipping": longest >= rate.div_ceil(1000),
                    "tailAudible": tail.map(|n| n <= u64::from(samples) && tail_active >= rate.div_ceil(10)),
                }));
            }
            b"data" | b"fmt " => return Err(invalid()),
            _ => {}
        }
        wav.seek(SeekFrom::Start(next))?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn sample() -> Vec<u8> {
        let mut data = b"RIFF\x5e\0\0\0WAVEJUNK\x01\0\0\0x\0fmt \x10\0\0\0\x01\0\x01\0".to_vec();
        data.extend_from_slice(b"\xe8\x03\0\0\xd0\x07\0\0\x02\0\x10\0data\x30\0\0\0");
        data.extend([0; 48]);
        data
    }

    #[test]
    fn distinguishes_audio_from_silence_and_a_single_click() {
        let mut wav = sample();
        assert_eq!(inspect(Cursor::new(&wav), None).unwrap()["audible"], false);
        wav[55] = 128;
        assert_eq!(inspect(Cursor::new(&wav), None).unwrap()["audible"], false);
        wav[56..].fill(40);
        let report = inspect(Cursor::new(wav), None).unwrap();
        assert_eq!(report["audible"], true);
        assert_eq!(report["peak"], 32768);
        assert_eq!(report["durationMs"], 24);
    }

    #[test]
    fn rejects_truncated_data_and_wrong_channel_count() {
        let mut wav = sample();
        assert!(inspect(Cursor::new(&wav[..wav.len() - 1]), None).is_err());
        wav[32] = 2;
        assert!(inspect(Cursor::new(wav), None).is_err());
    }

    fn pcm(samples: &[i16]) -> Vec<u8> {
        let mut wav = sample();
        let size = (samples.len() * 2) as u32;
        wav.truncate(54);
        wav[4..8].copy_from_slice(&(size + 46).to_le_bytes());
        wav[34..38].copy_from_slice(&24000_u32.to_le_bytes());
        wav[38..42].copy_from_slice(&48000_u32.to_le_bytes());
        wav[50..54].copy_from_slice(&size.to_le_bytes());
        wav.extend(samples.iter().flat_map(|x| x.to_le_bytes()));
        wav
    }

    #[test]
    fn greeting_and_brief_noise_do_not_count_as_a_reply() {
        let mut samples = vec![0; 24_000];
        samples[..3200].fill(4000);
        samples[12_000..14_399].fill(900);
        let check = |data: &[i16]| inspect(Cursor::new(pcm(data)), Some(500)).unwrap();
        let greeting = check(&samples);
        assert_eq!(greeting["audible"], true);
        assert_eq!(greeting["tailAudible"], false);
        samples[14_399] = 900;
        assert_eq!(check(&samples)["tailAudible"], true);
        assert_eq!(check(&samples[..3200])["tailAudible"], false);
    }

    #[test]
    fn counts_both_rails_and_tracks_clipping_across_read_boundaries() {
        let mut samples = vec![0; 4800];
        samples[0] = i16::MIN;
        samples[4090..4113].fill(i16::MAX);
        let report = |data: &[i16]| inspect(Cursor::new(pcm(data)), None).unwrap();
        assert_eq!(report(&samples)["sustainedClipping"], false);
        samples[4113] = i16::MAX;
        let clipped = report(&samples);
        assert_eq!(clipped["fullScaleSamples"], 25);
        assert_eq!(clipped["longestFullScaleRun"], 24);
        assert_eq!(clipped["sustainedClipping"], true);
    }
}
