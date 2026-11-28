# nada-gen

Standalone Rust library and CLI for generating and fitting individual sounds. Generation returns the WAV path, provenance and analysis. Files are stereo 48 kHz 32-bit float WAV, and existing files are preserved. `GenerationRequest` accepts Serde input with a tagged `shape`, such as `{"kind":"text"}`.

## Try it

```sh
cargo run -- text "a sitar drone in D" --seconds 12 --name drone --out ./sounds
cargo run -- transform riff.wav "the same riff played on glass" --strength 0.4 --name glass --out ./sounds
cargo run -- blend shakers.wav bells.mp3 "metallic hand percussion" --name metal --out ./sounds
cargo run -- sketch hum.wav "a dry bass clarinet" --name reed --out ./sounds
cargo run -- variations "a ceramic pluck" --count 3 --name ceramic --out ./sounds
cargo run -- variations "a ceramic pluck" --source pluck.wav --count 3 --name family --out ./sounds
cargo run -- analyse file.wav --hint-bpm 96 --hint-key "D minor"
cargo run -- fit file.wav --from-bpm 104 --to-bpm 96 --semitones -2
cargo run -- fit take.wav --from-bpm 96 --bars 2 --beats-per-bar 4 --out loop.wav
```

Use `--trim` on `fit` to remove quiet edges. A loop cut keeps the exact bar length and crossfades when the seam needs it. Linux builds use system OpenSSL through native TLS. Windows builds use Schannel.

Set `STABILITY_API_KEY` or `ELEVENLABS_API_KEY` in the environment, or put the same names in `keys.toml` as TOML strings. Nada looks under `$XDG_CONFIG_HOME/nada` (normally `~/.config/nada`) on Linux and `%APPDATA%\nada` on Windows. [Stability keys](https://platform.stability.ai/account/keys) · [ElevenLabs keys](https://elevenlabs.io/app/settings/api-keys)

Auto prefers Stability for general text when its key is available. Edits and seeded variations require Stability, while the loop flag and text durations below one second require ElevenLabs. Blends align the first audible frames and match RMS levels. Sketches use strength 0.35, and variations from a source use 0.2.

## Verification report

- **Stability.** The references confirm bearer auth, both Stable Audio 3 multipart paths, the model, 1 to 380 second output duration, steps 4 to 8, guidance 1 to 25, seed range and WAV selection. Audio edits accept WAV or MP3 inputs from 6 to 380 seconds and strength from 0 to 1. Both submit with 202 and an ID. The result endpoint returns 202 while pending and 200 with raw stereo 44.1 kHz audio and seed and finish headers when requested with `Accept: audio/*`. [Text-to-audio](https://docs.stability.ai/api-reference/stable-audio/text-to-audio) · [Audio-to-audio](https://docs.stability.ai/api-reference/stable-audio/audio-to-audio) · [Fetch audio result](https://docs.stability.ai/api-reference/audio-results/fetch-audio-result)
- **ElevenLabs.** The reference confirms `POST /v1/sound-generation`, `xi-api-key`, the JSON fields and limits, and audio bytes in the requested format. The documented default model is v2, so the crate explicitly sends v3. It defaults to `mp3_44100_128` and requests `wav_44100` only with `--wav`. WAV and PCM at 44.1 kHz require Pro or above. Quota errors can use the current `detail.code` or legacy `detail.status`. [Sound Effects reference](https://elevenlabs.io/docs/api-reference/text-to-sound-effects/convert) · [API errors](https://elevenlabs.io/docs/eleven-api/resources/errors) · [Legacy quota errors](https://elevenlabs.io/docs/help-center/technical/api-error-code-400-or-401)
- **DSP.** Pure Rust `timestretch` 0.17.0 reached 96.00 BPM from a measured 104.19 BPM. Across six interior drum hits, the span above 20% of the local peak sample difference averaged 3.35 ms before and 4.10 ms after stretching. The largest increase was 1.67 ms. The stretch put a 440 Hz tone at 439.47 Hz, about 2.1 cents flat. A two-semitone downward shift measured 391.87 Hz against 392.00 Hz expected and kept all 96,000 frames. A tuned harmonic drone measured 293.50 Hz with 0.07 dB of interior RMS spread and a second harmonic at 0.48 times the fundamental, versus 0.49 before.
- **Choices and limits.** Signalsmith Stretch 0.1.3 compiled its C++ shim and then failed because bindgen could not find libclang. The chosen renderer builds as pure Rust. Stratum DSP was omitted because it pulls in MPL-licensed Symphonia. Analysis uses onset timing and pitch-class profiles with optional project hints, plus an EBU R128 meter. Tempo, key and root can be absent when the clip supplies too little evidence. Audio input supports mono and stereo WAV or MP3. The fitting and analysis measurements are from synthetic audio.
- **Checks.** 22 tests passed, including fake HTTP requests, MP3 decoding, padding, blending, trimming and DSP. `cargo clippy --all-targets`, `cargo fmt --check` and `cargo check --target x86_64-pc-windows-msvc` passed. CLI smoke checks covered MP3 analysis, combined fitting and the missing-key message. No paid API requests were made. Live response behavior, plan enforcement, sketch fidelity, listening quality and a run on Windows remain unverified.

### Dependency licences

From `cargo metadata --locked --format-version 1`. There are 64 dependency packages for Linux and 52 for Windows MSVC. The table includes other platforms in the lockfile. Where an expression offers a choice, MIT or Apache-2.0 applies. The UEFI-only `r-efi` crate is absent from both supported targets. `unicode-ident` is locked to 1.0.1, whose metadata uses only those two alternatives.

| License expression | Packages |
| --- | --- |
| Apache-2.0 | `hound 3.5.1`, `openssl 0.10.82` |
| Apache-2.0 OR MIT | `autocfg 1.5.1`, `fastrand 2.5.0` |
| Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | `linux-raw-sys 0.12.1`, `rustix 1.1.6` |
| ISC | `minreq 3.0.0` |
| MIT | `ebur128 0.1.11`, `openssl-sys 0.9.118`, `realfft 3.5.1`, `rubato 0.16.2`, `schannel 0.1.30`, `timestretch 0.17.0`, `timestretch-core 0.17.0`, `winnow 0.7.15`, `winnow 1.0.5`, `zmij 1.0.23` |
| MIT OR Apache-2.0 | `anstyle 1.0.14`, `bitflags 2.13.2`, `cc 1.12.0`, `cfg-if 1.0.5`, `chrono 0.4.45`, `clap 4.6.10`, `clap_builder 4.6.10`, `clap_derive 4.6.9`, `clap_lex 1.1.2`, `core-foundation 0.10.1`, `core-foundation-sys 0.8.7`, `dasp_frame 0.11.0`, `dasp_sample 0.11.0`, `errno 0.3.15`, `etcetera 0.11.0`, `find-msvc-tools 0.1.16`, `getrandom 0.4.3`, `heck 0.5.0`, `itoa 1.0.19`, `libc 0.2.191`, `log 0.4.35`, `nanomp3 0.2.0`, `nanomp3-core 0.2.0`, `native-tls 0.2.18`, `num-complex 0.4.6`, `num-integer 0.1.47`, `num-traits 0.2.19`, `once_cell 1.21.4`, `openssl-probe 0.2.2`, `pkg-config 0.3.34`, `primal-check 0.3.4`, `proc-macro2 1.0.107`, `quote 1.0.47`, `rustfft 6.4.1`, `security-framework 3.7.0`, `security-framework-sys 2.17.0`, `serde 1.0.229`, `serde_core 1.0.229`, `serde_derive 1.0.229`, `serde_json 1.0.154`, `serde_spanned 1.1.3`, `shlex 2.0.1`, `smallvec 1.16.6`, `strength_reduce 0.2.4`, `syn 2.0.119`, `syn 3.0.10`, `tempfile 3.27.0`, `toml 0.9.12+spec-1.1.0`, `toml_datetime 0.7.5+spec-1.1.0`, `toml_parser 1.1.7+spec-1.1.0`, `transpose 0.2.3`, `unicode-ident 1.0.1`, `windows-link 0.2.1`, `windows-sys 0.61.2` |
| MIT OR Apache-2.0 OR LGPL-2.1-or-later | `r-efi 6.0.0` |
| MIT/Apache-2.0 | `bitflags 1.3.2`, `foreign-types 0.3.2`, `foreign-types-shared 0.1.1`, `openssl-macros 0.1.1`, `vcpkg 0.2.15` |
| Unlicense OR MIT | `memchr 2.8.3` |
