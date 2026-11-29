# Nada

Read [SPEC.md](SPEC.md) first. It holds the choices already made; do not reopen them.

## Save every prompt

Before you answer a prompt about Nada, append it to [PROMPTS.md](PROMPTS.md), word for word, typos included, under the date. Answers to interview questions count as prompts: write the question in bold and the answer as a quote. Commit it with the work of that turn.

## Multi-Model Estafette (vaste regel)

Grote ontwerp-, UX- en architectuurkeuzes (én belangrijke bouwstappen en reviews) doen we altijd **multi-model**, in estafette tussen **Neon**, **Sol**, **Astra**, **Opus** en **Fable** (waarbij Fable spaarzaam wordt ingezet als scherpste einddenker/keurmeester). Elk model leest het werk van de vorige lopers en scherpt het vanuit zijn eigen kracht aan.

## Twee-Helften Wet: Machine-Backend × Mens-Frontend (vaste regel)

- **Backend (`nada-core`, `nada-agent`, `nada-cli`, project-TOML, specs, acties): 100% machine-readable & manipuleerbaar.**
  Alles in de motor en projectstaat moet zuiver gestructureerd, expliciet getypeerd, deterministisch en zonder UI-bijwerkingen lees- en aanstuurbaar zijn — zodat zowel **Agent Nada** als wij elk spoor, elke klank, elke Ziel, elke E8-wortel, elke FX-parameter en elke akkoordenprogressie foutloos kunnen inspecteren en manipuleren.
- **Frontend (`nada-app`): 100% Human-focused.**
  De hele interface is gebouwd voor een mens met gevoel, stemming en zintuigen — nooit een spiegel van de interne backend-datastructuur en nooit een LLM-formulier. De frontend vertaalt de rijke machine-backend naar fysieke, intuïtieve, prachtige muziekbeleving.

## Vakmanschap & rijke graphics — geen afraffeling (vaste regel)

`cargo test` en `cargo clippy` zijn de ondergrens, nooit het eindpunt.
Elk onderdeel van Nada — ook het kleinste knopje, balkje of tekstje — moet op maximaal niveau worden afgewerkt en aanvoelen als een echt instrument waar je trots op bent.

1. **Rijke graphics ÉN sterke, echte muzikale inhoud — nooit lege schil of HTML-achtige afraffeling.**
   Mooie 3D-knoppen zonder sterke inhoud zijn leeg; sterke opties in een platte HTML-doos voelen dood. Beide moeten kloppen:
   - **Inhoud:** Elke optie, vraag, stap en preset op het scherm moet muzikaal echt ergens over gaan (echte akkoorden, toonsoort voor je stem, tempo, concrete cover-/arrangementkeuzes, herkenbare instrumentkarakters, zinvolle producer-vragen van Agent Nada — nooit vage vulling zoals "Optie A: rustig / Optie B: druk").
   - **Vorm & graphics:** Bouw geen platte rechthoeken met een lijntje en een label. Geef elke zichtbare bediening en elk oppervlak echte gelaagde, procedurale of gerenderde hardware- en instrument-graphics: fysieke 3D-diepte, afgeschuinde keycaps met echte press-travel, subtiele lichtreflecties (specular highlights), gelaagde neon-paarse lichthalo's, hardware-LED's, live oscilloscopen, 2D-radarvelden, sterrenkaarten en audio-reactieve beweging. Je moet de interface *voelen*.
2. **Gebruik altijd het echte, volledige systeem — nooit een nep-versie.**
   Geen tweede of lokale promptvakken: elk prompt-/invoerveld praat met dezelfde **Agent Nada**. Geen uitgeklede voorproefjes: laat de volle capabiliteiten van Nada zien (alle 15 Main Zielen, E8-resonantie, levende FX, Stem-DNA).
3. **Verbeter bij de bron voor consistentie door de hele app.**
   Als een knop, draaiknop, kleur, glow of animatie beter wordt op één scherm, bouw hem in het gedeelde systeem (`theme.rs`, `glyphs.rs`) zodat álle schermen en knoppen direct meegroeien. Geen eilandjes.
4. **Ruim oud werk en rafelranden direct op.**
   Laat nooit dode restanten, dubbele velden, aan elkaar geplakte woorden of ontbrekende glyphs achter nadat een flow is veranderd.
5. **Bouw voor een mens met gevoel en context, nooit voor een LLM — en dan pas coderen.**
   LLM's denken in taxonomieën, keurige vakjes, jargon en formulieren. Mensen werken anders: ze zitten in een stemming (moe, geïnspireerd, onrustig, gehaast, geraakt door een nummer), ze lezen niet alles, ze herkennen geluid sneller dan woorden, en ze raken hun flow kwijt zodra je ze uit hun *voel-brein* naar een *administratie-brein* trekt.
   Lees [USER_JOURNEY.md](USER_JOURNEY.md) en [UX_10_MENSEN.md](UX_10_MENSEN.md) mee als kompas. Loop vóór elke functie of schermwijziging door het hoofd én het gevoel van 10 totaal verschillende mensen: *"Hoe zit hij nu in zijn vel? Wat wil hij op dit moment echt? Wat is onlogisch, oneffectief of gevoelloos? Wat gebeurt er binnen 1 seconde als hij iets aanraakt?"* **Pas daarna** ga je ontwerpen en coderen.
6. **Verplichte Eigen-Ogen-Toets & Screenshot-Scrutiny vóór elke oplevering en commit.**
   Render bij elke UI/UX-wijziging echte 1280×760 screenshots van **élk geraakt scherm**, toets zowel het ontwerp als UX-inlevingsstukken keihard tegen die echte beelden (nooit op aannames of tekstsamenvattingen), en stel één eerlijke vraag:
   *"Zou ik dit zelf openen en denken: wauw, wat een instrument — of ziet iets er nog plat, haastig of HTML-achtig uit?"*
   Bij enige twijfel: eerst zelf verbeteren, dan pas opleveren.
