# Nada — Agent Rules

Read [CLAUDE.md](CLAUDE.md), [SPEC.md](SPEC.md), [USER_JOURNEY.md](USER_JOURNEY.md), and [UX_10_MENSEN.md](UX_10_MENSEN.md) first and follow every rule in them without exception.

In particular:
- **Two-Halves Law**:
  - **Backend (`nada-core`, `nada-agent`, `nada-cli`) = 100% machine-readable & manipulable** (clean structured specs, deterministic transforms, full programmatic control for Agent Nada and agents).
  - **Frontend (`nada-app`) = 100% Human-focused** (never mirror internal structs or LLM forms to the user; translate all that power into tactile, emotional, intuitive human craft).
- **Design for a human with mood, body, and real-life context — NEVER for an LLM**: LLMs love taxonomies, forms, and neatly labeled parameter grids; humans scan in 0.4s, don't read walls of labels, feel sound before words, and lose flow the moment UI pulls them into admin-brain. Walk through 10 radically different human users (how they feel right now, what feels illogical/ineffective/soulless) BEFORE writing a single line of code.
- **Both rich graphics AND real musical substance**: never ship hollow eye-candy with generic filler options ("Calm / Busy") and never ship strong options in flat HTML-like boxes. Every visible option, sparring question, plan step, chord suggestion, and preset must carry genuine, specific musical craft AND rich custom-rendered/procedural 3D neon hardware graphics (depth, specular lighting, animated press-travel, neon-violet halos, LEDs, live scopes, tactile dials).
- Keep ONE consistent design system across every button and screen via `theme.rs` and `glyphs.rs`.
- NEVER create duplicate/fake local prompt text boxes: ALL prompt inputs route through the ONE persistent **Agent Nada**.
- Always inspect real rendered `1280×760` screenshots before calling any UI work finished.
