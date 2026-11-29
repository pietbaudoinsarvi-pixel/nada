# Nada Shesha

*Sounds from another universe.*

![Sound appearing out of stillness](artwork/hero.png)

Nada Shesha is an AI-native experimental studio for making music from sounds that did not exist before you asked for them.

You describe a sound: a guitar riff, a sitar drone, a texture nobody has heard. Nada generates it through the best cloud audio models and hands it to you as a clip or a playable instrument. Then you build the track, by hand, by prompt, or both. One prompt can change any setting in the project, as deeply as you ask.

The name is Sanskrit: nāda, the primordial sound.

![The studio with the example piece](docs/screens/02-studio.png)

## Status

Nada is built around a simple paradox: **minimalist in options, radically freer and more unique in outcome.**

What works:

- **Free & Pulse Studio.** Open in *Free* mode (pure seconds, no `4/4` or key cages, clips and loops drift and overlap organically) or switch with one click to *Pulse* (subtle beat lines, BPM, Tap, optional Snap & Metronome).
- **Arrangement, Mixer & Free Pitch Canvas.** Dedicated **Mixer** view (`M`) with vertical faders, pan, sends, and peak-hold/RMS/clip-latch meters; inline draggable gain/pan controls; direct clip fade handles & Clip Inspector; multi-lane automation; Free Pitch Canvas with `Alt`-drag continuous pitch detune in cents (`D4+35c`), soft keyboard guide, and named drum rows.
- **Visual Device Rack.** Four built-in instruments (sampler with live waveform trim/loop handles, 4×4 clickable drum pad grid, granular texture with grain-window overlay & freeze, expressive synth with exponential envelopes, 24 dB/oct filter, PWM & stateful LFO) and nine studio effects (interactive EQ curve, compressor with sidechain & live GR meter, 4× oversampled saturation with DC blocker, delay with freeze, 8-line FDN reverb with shimmer & freeze, modulation with Hilbert frequency shifter & ring mod, 3 ms lookahead true-peak limiter with engine PDC, phase-matched width, filter). No plugin hosting, by choice.
- **Multi-Provider Sound Alchemy & Staging Tray.** Generate via **Stability** (Stable Audio 3), **ElevenLabs** (Sound Effects v3), **Google Lyria RealTime** (48 kHz stereo WebSocket with multi-prompt morphing, density & brightness), or **fal.ai**. Transform 1 clip or blend 2 clips directly from the canvas, hum/beatbox a Voice Sketch with live input metering, or generate parallel variations — all landing in a **Staging Tray** to audition before keeping.
- **Agent Nada.** The right-hand drawer is available in Start, Guide, Kweek, Studio and Stillness. Use Ctrl+L to close it or open it with keyboard focus. Choose AGY, Claude, Gemini or OpenAI in Settings. Follow the live answer, click a musical option or DAW action, and use **Voor**, **Na**, **Bewaar** and **Weggooien** to audition a draft. The Start conversation goes with your new piece and opens again from its `chat.json`.
- **Recording, Native Dialogs & Export.** Live input monitoring with stereo input meter, MIDI notes + sustain (CC64) + pitch bend, external WAV drag-and-drop, native OS file dialogs, in-app API key configuration, and 16/24-bit TPDF-dithered or 32-bit float export at 44.1/48/96 kHz with auto-tail, peak normalization, and full stem export.

What still needs real-world ears & hardware sessions:

- Live listening sessions on studio monitors (DSP is proven mathematically and by rendered audio measurements, including zero-allocation realtime callback tests).
- Real hardware recording latency, live monitoring, MIDI sustain/pitch-bend, and native dialogs across Linux and Windows.
- Live end-to-end API calls against Google Lyria RealTime, fal.ai, Gemini, OpenAI, and ElevenLabs (all verified against local HTTP/WebSocket mock servers).

## Start

You need a current stable Rust toolchain. On Linux also the ALSA development headers (`libasound2-dev`) and pkg-config.

```sh
cargo run --release --bin nada      # opens the studio
```

Choose "Open First Light" to start from the example piece.

## Keys

Nada calls cloud services with your own keys. Paste and save them directly in **Studio Settings**, put them in `keys.toml` in Nada's config folder (`~/.config/nada/` on Linux, `%APPDATA%\nada\` on Windows), or set them in the environment:

```toml
# Assistant (pick any)
ANTHROPIC_API_KEY = "..."    # Claude
GEMINI_API_KEY = "..."       # Gemini assistant + Google Lyria RealTime audio
OPENAI_API_KEY = "..."       # OpenAI

# Sound generation (pick any)
STABILITY_API_KEY = "..."    # Stable Audio 3 (text, transform, blend, sketch, variations)
ELEVENLABS_API_KEY = "..."   # Sound Effects v3 (one-shots, loops, textures)
FAL_KEY = "..."              # fal.ai queue audio models
```

## The piece is a text file

A project is a folder with one `project.toml` and its sounds. Every track, clip, note, instrument, effect and knob is in that file by name. The engine only plays the file; the screen and the assistant both work by changing it, and every change is checked as a whole before it is accepted. That is why one prompt can change many things at once and still be one undo.

This is part of a real change the assistant made:

```toml
[tracks.glass.automation]
"fx.echo.mix" = [[0, 0.16], [8, 0.18], [12, 0.26], [15.5, 0.4]]

# The answer: off-beat replies an octave above, softer than the call.
[[tracks.glass.clips]]
kind = "notes"
start_beats = 0
length_beats = 16
notes = """
0.5   D5  0.25  0.44
3.5   A5  0.30  0.38
"""
```

`nada describe` prints the complete reference of the file: every device and knob with its range and what it does to the sound. It is generated from the same tables that check the file and draw the knobs, and it is the manual the assistant works from.

## Command line

Everything the studio does to a project can also be done from a terminal. `nada` here is the built program (`target/release/nada`, or `cargo run --release --bin nada --` in its place):

```sh
nada new my-piece
nada check examples/first
nada render examples/first -o first.wav --tail auto
nada play examples/first --device null
nada devices
nada measure examples/first
nada sound my-piece text drone "a slow sitar drone in D" --seconds 12
nada ask my-piece "make the chorus hit harder"
nada undo my-piece
```

`play` picks up changes to the file while it plays, so any editor or agent that writes the file is heard at once.

## How it is put together

| Crate | What it is |
|---|---|
| `nada-core` | The project file, checking, revisions, the engine, the devices, live playback |
| `nada-fit` | Time-stretch that keeps pitch and pitch-shift that keeps length |
| `nada-gen` | Making sounds through cloud models, analysis, fitting |
| `nada-agent` | The assistant; its instructions are in `crates/nada-agent/assistant.md` |
| `nada-app` | The studio window |
| `nada-cli` | The `nada` program |

Nada is original code. We read how Ardour, Tracktion Engine, Zrythm, LMMS, Helio, openDAW and MAGDA solve the same problems and took ideas, never code.

## Project documents

- [SPEC.md](SPEC.md): what Nada is and the choices behind it
- [PROMPTS.md](PROMPTS.md): every prompt that shaped the project, word for word

## License

MIT. See [LICENSE](LICENSE).
