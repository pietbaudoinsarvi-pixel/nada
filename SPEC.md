# Nada Shesha: spec

*Sounds from another universe.*

Status: 28 November 2026. Decided in interviews; built the same day. The README says what works and what still needs ears and hardware.

## What it is

- An all-round studio with a focus on music, sound invention and room for experiment.
- Experimental and free by design: **minimalist in options, paradoxically freer and more unique in outcome.** Elegance means the exact right balance between simplicity and depth: every surface exposes only the 4–6 expressive controls that move the music (zero choice paralysis), while deeper parameters stay one quiet disclosure (`Deep`) or one assistant prompt away. Let go of rigid timing and pitch theory frameworks — no time-signature clutter, no academic tuning/scale menus, no mandatory grids.
- Pitch and time are continuous, tactile spaces: place notes and sounds anywhere in time, bend/drift/nudge pitch continuously by ear (`cents` on notes, free pitch-warping, unquantized sound generation), and bend timbre with tactile experimental DSP (frequency shifting, ring modulation, granular/delay/reverb freeze, reverb shimmer, sound blending, Lyria multi-prompt morphing). Keep `project.toml` backwards-compatible with existing pieces, while keeping the studio calm, uncluttered, and free.
- It does not generate whole songs. It generates single instrument lines ("a guitar riff", "a sitar drone") and sounds that do not exist yet: unique colors and textures.
- The music is built from those samples and MIDI, the way a person builds a track.
- Person and AI both build, per track. Everything the AI does stays editable by hand.
- One prompt must be able to change many settings deeply at once, with live A/B preview (Before vs After audition, human diff, Keep or Discard) before committing.
- Generated sounds land in a staging tray first so you can audition and compare takes before keeping what belongs in the piece.
- The assistant also advises. Ask it for ideas on song development, key changes, arrangement or sound, and it answers from what is in the piece without changing anything. Say which idea you want and it carries it out.

## How it is built

- Our own framework, open and permissive (MIT).
- A native engine, on Windows and Linux at least.
- MIDI and audio recording.
- **No plugin hosting.** A small fixed set of built-in instruments and effects, hardwired, because too much choice paralyses — including **Chimera** (NSynth Super × DDSP 4-corner harmonic/formant/noise cross-hybridizer with autonomous Lissajous orbit and inharmonic body warping), **Kala** (rhythm-without-rhythm living modal percussion spanning five laws of time — `Cycle` Sam/Khali/Tihai, `Weave` African cross-rhythm interlock, `Drop` bouncing gravity across the 20 Hz rhythm-to-pitch veil, `Swarm` Kuramoto/Reich phasing, and `Mycelium` living network with acoustic time-dilation — striking six trans-material physical bodies with a live interactive Ripple Pool), **NeuralAmp** (native MIT `.nam` WaveNet/LSTM engine with dual-amp morphing, sag, circuit mutation, and resonant feedback), and five original experimental effects (**Memory**, **Gravity**, **Erosion**, **Mirror**, **Symbiosis**).
- Generation through API keys of cloud platforms, nothing local.
- For a few makers, each with their own keys. No accounts or billing.

## Shaping sound

- Text prompt.
- Transform a sound ("this riff, but made of glass").
- Blend two sounds.
- Voice as sketch: hum or beatbox a line and it becomes the instrument.
- Variations and families, so a track keeps one palette.

## First version

Generate, play, arrange: prompt a sound, it lands as a clip or a playable instrument, with piano roll, mixer and built-in effects that the AI can change.

## How it works

- **The project is one readable file.** A project is a folder with one text file (TOML) and the audio it uses. Every track, clip, note, instrument, effect and knob is in that file by name, with the unit in the field name (`gain_db`, `cutoff_hz`). The engine only plays the file.
- **A change is whole or not at all.** A person changes the file through the screen, a model by rewriting text. The whole file is checked before it reaches the engine, and every problem comes back with its exact place and what is allowed. One prompt is one step you can undo. We looked at MAGDA, where the AI writes a script of commands that can half apply, and chose the opposite.
- **One table per device.** Each instrument and effect is one table of knobs (name, unit, range, default, what it does to the sound) and one processing function. The same table checks the file, writes the manual the assistant reads, draws the knobs on the screen and says what automation can reach.
- **A piece has named sections.** Intro, verse, chorus and so on are ranges on the timeline with a name and, where it differs, their own key. They give the musician and the assistant the same words for the shape of the song, and they are where a key change is written down.
- **Nada fits samples to the project itself.** No API takes tempo or key as a setting for a short sample, only as words in the prompt. So Nada measures tempo and key and stretches or tunes the result.

## Stack

All permissive, checked on 28 November 2026.

| Need | Choice |
|---|---|
| Language | Rust |
| Audio out and in | cpal: ALSA or PipeWire on Linux, WASAPI on Windows. No ASIO, its kit is GPL or proprietary |
| MIDI in | midir |
| Screen | egui with our own theme, one language and one program |
| Resampling | rubato |
| Stretch and tune | The pure Rust `timestretch` crate. Signalsmith Stretch needs a C++ toolchain and libclang to build |
| Tempo and key | Our own analysis. stratum-dsp pulls in an MPL dependency |
| Assistant | Multi-provider (Anthropic Claude, Google Gemini, OpenAI) via native streaming REST, each maker's own key |


## Providers

Read in the official API docs on 28 November 2026.

| Provider | Use in Nada | Notes |
|---|---|---|
| Stability, Stable Audio 3 | Instrument lines, textures, transform a sound, variations | Text to audio up to 380 s, audio to audio with a strength knob, inpaint, seed. Stereo WAV. About $0.08 a generation |
| ElevenLabs, Sound Effects v3 | One-shots, short loops, textures | 0.5 to 30 s, has a loop setting, no seed. WAV only on the higher plans, MP3 otherwise |
| Google, Lyria RealTime | Live/experimental instrumental lines with real tempo, scale, density & brightness steering | Streams 48 kHz stereo 16-bit PCM over WebSocket (`lyria-realtime-exp`, uses `GEMINI_API_KEY`) |
| fal.ai | One key for many models (Stable Audio 2.5, ElevenLabs, experimental audio models) | Queue REST API (`queue.fal.run`, uses `FAL_KEY`) |
| Suno, Udio | None | No official public API |

How the five ways of shaping map onto this:

- **Text prompt:** Stability, ElevenLabs, Google Lyria RealTime, or fal.ai.
- **Transform a sound:** Stability audio to audio (or fal.ai audio-to-audio).
- **Blend two sounds:** no API does this. Nada mixes the two sounds (with adjustable A/B balance) and sends the mix through audio to audio with a prompt.
- **Voice as sketch:** record the hum with live level feedback, send it through audio to audio with the instrument as prompt.
- **Variations and families:** parallel generations with distinct seeds, or audio to audio at controllable strength, auditioned in the staging tray before keeping.

## Studio & Visuals

- **Free vs Pulse (`Free` default):** one toggle switches between *Free* (time in seconds, no grid, clips and loops drift and overlap organically) and *Pulse* (subtle beat lines + BPM/Tap). No `4/4` meter or mandatory key clutter in the transport bar.
- **Free Pitch Canvas:** notes sit in continuous pitch and time with a soft optional keyboard guide behind them — drag vertically on pitch or micro-bend/detune freely by ear (`cents` per note), while chords and melodies stay effortless.
- **Sound Alchemy on the Canvas:** select 1 clip to transform its sound, select 2 clips to blend them, 1 click for variations/families, and 1-click Voice Sketch with live input metering — all landing in the **Sound Staging Tray** to audition before keeping.
- **Stillness / Listen Mode (`Tab`):** dissolves all studio chrome into pure obsidian stillness with only the breathing golden Shesha wave (and direct sculpture when playing Chimera or Kala) so continuous attention returns to listening.
- **Living Loops (`alive`):** an optional project-level presence (`0..1`) where every loop repetition shifts micro-organically in timing, velocity, stereo space, and cents so no loop ever puts the listener on autopilot.
- **Creative Director Assistant:** one simple boldness control (**Subtle / Bold / Strange**), selection-aware, streaming its thinking, multi-provider (Anthropic, Gemini, OpenAI), fluent in threshold/awakening moments (Mirror antimatter, Frost stillness, Gravity orbits, Kala, Chimera), and always safe through a live **Before / After A-B preview** bar.
- **Dedicated Mixer tab** alongside Arrangement (vertical faders, pan, sends, M/S/R, peak-hold + clip-latch + RMS/LUFS meters, returns & master) plus draggable inline faders/pan in track headers.
- **Visual Devices** in the rack: interactive EQ frequency curve, compressor gain-reduction meter + sidechain selector, sampler/texture waveform with start/end/loop handles, 4×4 clickable Drum Pad grid.
- **Clip Inspector & Handles:** direct fade-in/out handles and inspector for clip gain, reverse, transpose, tempo-fit, and loop.
- **Spectral Paint & Image-to-Sound Canvas (`Paint` tab):** paint, carve, smear, harmonic-bloom, and pitch-warp directly inside a logarithmic spectrogram (or drop any image to translate luminance, hue, warmth, and saturation into lush, wide-stereo emotional sound over time via phase-preserving iSTFT, coherent sinusoidal synthesis, and Fast Griffin-Lim), audition live with a sweeping playhead, commit to the project, or feed straight into AI Transform ("Re-imagine with AI").

## Open

- **Listening.** Core DSP upgraded (lookahead true-peak limiting, oversampled saturation, musical envelopes, antialiased resampling), still benefits from real-ear studio sessions.
- **Real hardware.** Sound card, MIDI keyboard, live monitoring and latency calibration need hands-on sessions across Linux and Windows.
- **Vocals.** Left out of the first version.
- **Later:** sends before the fader, multi-take loop comping, latency calibration.
- **The mark.** Four directions are in `artwork/`. Number 1 is in use until one is chosen.
