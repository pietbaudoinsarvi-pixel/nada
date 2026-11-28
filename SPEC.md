# Nada: spec

Status: 28 November 2026. Decided in an interview; the first version was built the same night. The README says what works and what has not been checked.

## What it is

- An all-round studio with a focus on music and room for experiment.
- It does not generate whole songs. It generates single instrument lines ("a guitar riff", "a sitar drone") and sounds that do not exist yet: unique colors and textures.
- The music is built from those samples and MIDI, the way a person builds a track.
- Person and AI both build, per track. Everything the AI does stays editable by hand.
- One prompt must be able to change many settings deeply at once.
- The assistant also advises. Ask it for ideas on song development, key changes, arrangement or sound, and it answers from what is in the piece without changing anything. Say which idea you want and it carries it out.

## How it is built

- Our own framework, open and permissive (MIT).
- A native engine, on Windows and Linux at least.
- MIDI and audio recording.
- No plugin hosting. A small fixed set of built-in instruments and effects, hardwired, because too much choice paralyses.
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
| Assistant | Claude through the Messages API, each maker's own key |


## Providers

Read in the official API docs on 28 November 2026.

| Provider | Use in Nada | Notes |
|---|---|---|
| Stability, Stable Audio 3 | Instrument lines, textures, transform a sound, variations | Text to audio up to 380 s, audio to audio with a strength knob, inpaint, seed. Stereo WAV. About $0.08 a generation |
| ElevenLabs, Sound Effects v3 | One-shots, short loops, textures | 0.5 to 30 s, has a loop setting, no seed. WAV only on the higher plans, MP3 otherwise |
| Google, Lyria RealTime | Later: live lines with tempo and key | The only one with real tempo and key settings. Experimental, streams over a websocket |
| fal.ai | Later: one key for many models | Hosts Stable Audio, ElevenLabs and others |
| Suno, Udio | None | No official public API |

How the five ways of shaping map onto this:

- **Text prompt:** Stability or ElevenLabs.
- **Transform a sound:** Stability audio to audio.
- **Blend two sounds:** no API does this. Nada mixes the two sounds and sends the mix through audio to audio with a prompt.
- **Voice as sketch:** record the hum, send it through audio to audio with the instrument as prompt. Not yet tried.
- **Variations and families:** the same prompt with other seeds, or audio to audio at low strength.

## Open

- **Listening.** Everything was proven by measuring rendered audio. Nobody has heard it yet, so the reverb, the stretch and the instruments still need ears.
- **Real hardware.** Sound card, MIDI keyboard, recording and latency are untested. So is opening the window on Windows.
- **Vocals.** Left out of the first version.
- **Later, from reading the mature DAWs:** tempo and time signature changes within a piece, sends before the fader, true peak metering, latency compensation, takes when recording a loop.
- **The mark.** Four directions are in `artwork/`. Number 1 is in use until one is chosen.
