# Nada: spec

Status: 28 November 2026. Decided in an interview, nothing built yet.

## What it is

- An all-round studio with a focus on music and room for experiment.
- It does not generate whole songs. It generates single instrument lines ("a guitar riff", "a sitar drone") and sounds that do not exist yet: unique colors and textures.
- The music is built from those samples and MIDI, the way a person builds a track.
- Person and AI both build, per track. Everything the AI does stays editable by hand.
- One prompt must be able to change many settings deeply at once.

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

## What follows from these choices

- **The project is one readable file.** Every track, note and knob has a name a model can read and rewrite, and the engine only plays it. That is what lets one prompt change everything, with a single undo.
- **Permissive rules out the usual DAW toolkits.** JUCE and Tracktion are AGPL/GPL or paid, so the engine is most likely Rust. The building blocks are not checked yet.
- **Nada fits samples to the project itself.** None of the APIs found so far takes tempo or key as a setting, only as words in the prompt. So Nada measures tempo and key and stretches or tunes the result.

## Providers so far

From web searches on 28 November 2026, not yet checked against the official docs.

| Provider | Use in Nada | Status |
|---|---|---|
| ElevenLabs Sound Effects v3 | One-shots, textures, loops up to 30 s | Official API, has a loop setting |
| ElevenLabs Music | Longer instrumental parts | Official API, paid plans |
| Stability Stable Audio 2.5 | Longer clips, up to 190 s | Official API |
| Google Lyria 3.5 and Lyria RealTime | Instrumental parts, live generation | Official, through the Gemini API |
| Suno, Udio | None for now | No official public API |

Not confirmed: whether any API can do transform, blend or voice as sketch. That decides whether those three make the first version.

## Open

- **The built-in set.** Starting proposal: four instruments (sampler, texture/granular instrument, one synth, drum rack) and eight effects (EQ, compressor, filter, saturation, delay, reverb, modulation, limiter).
- **Vocals.** Left out of the first version.
