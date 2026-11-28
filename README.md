# Nada

![Sound appearing out of stillness](artwork/hero.png)

Nada is an AI-native studio for making music from sounds that did not exist before you asked for them.

You describe a sound: a guitar riff, a sitar drone, a texture nobody has heard. Nada generates it through the best cloud audio models and hands it to you as a clip or a playable instrument. Then you build the track, by hand, by prompt, or both. One prompt can change any setting in the project, as deeply as you ask.

The name is Sanskrit: nāda, the primordial sound.

![The studio with the example piece](docs/screens/02-studio.png)

## Status

This is the first version: generate, play, arrange. It was built in one night and has been heard by nobody yet, so expect rough edges in the sound.

What works:

- **The studio.** A window with a transport, an arrangement with clips and named sections, a piano roll, automation lanes, and the devices of the selected track with every knob on screen.
- **Sounds from prompts.** Five ways to make a sound: from text, by transforming a sound, by blending two, from a hummed or beatboxed sketch, and as variations of one sound. A new sound is trimmed, analysed for tempo, key and root note, and fitted to the piece.
- **The assistant.** Type what should change and it changes the piece, as deeply as you ask, in one step you can undo. Ask it for ideas (where the song could go, a key change) and it answers from your actual notes without changing anything.
- **Built-in devices only.** Four instruments (sampler, drums, texture, synth) and nine effects (EQ, filter, compressor with side-chain, saturation, delay, reverb, modulation, limiter, width). No plugin hosting, by choice.
- **Recording.** Notes from a MIDI keyboard or the computer keyboard, and audio from an input.

What has not been checked:

- Sound through a real sound card, MIDI hardware and audio recording. Everything was tested on a null device and by measuring rendered audio.
- Running on Windows. It builds and passes its tests on Windows in CI, but nobody has opened the window there.
- ElevenLabs, transforming a sound, and the assistant's error paths against the real services. Stability text to sound and the assistant are proven with real calls.
- Frame rate on a real graphics card. With software rendering and 32 tracks it reaches about 41 frames a second at 1440x900.

## Start

You need a current stable Rust toolchain. On Linux also the ALSA development headers (`libasound2-dev`) and pkg-config.

```sh
cargo run --release --bin nada      # opens the studio
```

Choose "Open First Light" to start from the example piece.

## Keys

Nada calls cloud services with your own keys. Put them in `keys.toml` in Nada's config folder (`~/.config/nada/` on Linux, `%APPDATA%\nada\` on Windows), or set them in the environment:

```toml
STABILITY_API_KEY = "..."    # instrument lines, textures, transforming a sound
ANTHROPIC_API_KEY = "..."    # the assistant
ELEVENLABS_API_KEY = "..."   # one-shots and short loops, optional
```

A sound from Stability costs about $0.08. A prompt to the assistant costs roughly $0.10 to $0.30.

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
