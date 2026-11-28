# Nada

![Sound appearing out of stillness](artwork/hero.png)

Nada is an AI-native studio for making music from sounds that did not exist before you asked for them.

You describe a sound: a guitar riff, a sitar drone, a texture nobody has heard. Nada generates it through the best cloud audio models and hands it to you as a clip or a playable instrument. Then you build the track, by hand, by prompt, or both. One prompt can change any setting in the project, as deeply as you ask.

The name is Sanskrit: nāda, the primordial sound.

## Status

The core provides the Rust project format, revision history, 48 kHz stereo engine, four instruments, nine effects and the `nada` command line. Cloud generation, the assistant, recording and the graphical editor are planned for later builds.

## Try the example

Use a current stable Rust toolchain. On Linux, building CPAL requires the ALSA development headers and pkg-config. The default Windows backend is WASAPI.

```sh
cargo run -- check examples/first
cargo run -- render examples/first -o first.wav
cargo run -- measure examples/first
cargo run -- play examples/first
```

`play` loops the arrangement and picks up edits to `project.toml`. Choose an output with `--device <name>` or use `--device null` for silent playback. Stop it with Ctrl+C. To export part of the arrangement, add `--start 4 --end 8`. Add `--track glass` for that track, including its returns and the master chain. Times are quarter-note beats. The default export continues for two seconds after the last clip. Use an explicit end to capture a longer tail.

## Edit a project

`cargo run -- new my-session` creates a folder containing `project.toml`. WAV paths are relative to the folder. Run `cargo run -- describe` for the complete editing reference, including a working example, automation target syntax and all knob ranges and defaults. `cargo run -- check my-session` checks the document and its audio files together.

For an editor or assistant, `nada_core::commit(dir, text)` validates and publishes one complete candidate. `undo` and `redo` restore exact text snapshots from `.nada/`. The core also recognizes a valid direct edit when you next commit or use history. Consecutive writes by an external text editor become separate undo steps only if they are submitted individually to the revision store.

For playback, open a `nada_core::Session` and call `session.engine(None)`. Its `render` method fills a caller-provided stereo buffer. Multiple engines from one session share the decoded samples. For a screen edit, clone `session.project`, change its fields, and call `session.preview(&candidate)` during the drag. Call `nada_core::commit_model(dir, &candidate)` once on release. Waveform extrema are available through `session.assets().waveform(name)` over any range of 48 kHz frames. Use `Session::with_fitter` to supply a clip transform. Its duration ratio is source BPM divided by project BPM, and its pitch argument is in semitones.

`nada_core::live::Live` opens a named output or the default. It supports transport, ranged looping, track keyboard input, stereo peak meters and crossfaded engine swaps. `swap` gives an immediate preview. `swap_with_history` also pre-renders the arrangement on the caller’s thread to reconstruct voices and effect tails. Seeks chase held arrangement notes, and live keys continue across project swaps. `live::devices()` lists inputs and outputs.

The device tables are public through `nada_core::devices::specs()`. The generated sounds in the example can be rebuilt with `cargo run -p nada-core --example make_sounds`.

## Project documents

- [SPEC.md](SPEC.md): what Nada is and the choices behind it
- [PROMPTS.md](PROMPTS.md): every prompt that shaped the project, word for word

## License

MIT. See [LICENSE](LICENSE).
