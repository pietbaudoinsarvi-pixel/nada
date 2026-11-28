use nada_gen::{Audio, SAMPLE_RATE};
use std::io::Cursor;

#[test]
fn normalizes_mono_pcm_and_round_trips_float_wav() {
    let mut bytes = Vec::new();
    let mut writer = hound::WavWriter::new(
        Cursor::new(&mut bytes),
        hound::WavSpec {
            channels: 1,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for i in 0..44_100 {
        let phase = std::f32::consts::TAU * 440.0 * i as f32 / 44_100.0;
        writer
            .write_sample((16_384.0 * phase.sin()) as i16)
            .unwrap();
    }
    writer.finalize().unwrap();

    let audio = Audio::decode(&bytes).unwrap();
    assert_eq!(audio.frames().len(), SAMPLE_RATE as usize);
    assert!(audio.frames().iter().all(|[l, r]| l == r));
    let encoded = audio.to_wav().unwrap();
    let wav = hound::WavReader::new(Cursor::new(&encoded)).unwrap();
    assert_eq!(wav.spec().sample_format, hound::SampleFormat::Float);
    assert_eq!(wav.spec().bits_per_sample, 32);
    assert_eq!(wav.spec().channels, 2);
    assert_eq!(wav.spec().sample_rate, SAMPLE_RATE);
    assert_eq!(Audio::decode(&encoded).unwrap().frames(), audio.frames());
}

#[test]
fn rejects_empty_corrupt_and_non_finite_audio() {
    assert!(Audio::decode(b"not audio").is_err());
    assert!(Audio::from_stereo(vec![]).is_err());
    assert!(Audio::from_stereo(vec![[f32::NAN, 0.0]]).is_err());
}
