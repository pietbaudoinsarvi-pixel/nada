# Nada Shesha

*Klanken uit een ander heelal.*

![Geluid dat uit de stilte opkomt](artwork/hero.png)

**Nada Shesha** is een open-source, experimentele muziekstudio in Rust — ontworpen voor mensen die muziek willen maken uit klanken die nog niet bestonden, én voor producers die moderne ritmes, diepe bas, echte klankschalen, microtonale stemming en AI-samenwerking in één rustig instrument willen samenbrengen.

Alles draait **100% offline op je eigen computer** (zonder plugins, zonder terminal en zonder AI-sleutel). Wil je later wel samenwerken met **Agent Nada** of nieuwe cloud-klanken genereren, dan plak je in *Instellingen* gewoon je eigen sleutel.

---

## Makkelijk installeren (zonder terminal, code of AI-sleutel)

Wil je Nada Shesha gewoon downloaden en direct spelen op Windows, Mac of Linux?
Lees **[INSTALLEREN.md](INSTALLEREN.md)** of download het kant-en-klare pakket op de [Releases-pagina](https://github.com/pietbaudoinsarvi-pixel/nada/releases/latest):

- **Windows:** pak `Nada-Shesha-Windows-x64.zip` uit → dubbelklik op **Nada Shesha.exe**.
- **macOS:** pak de Apple Silicon- of Intel-zip uit → sleep **Nada Shesha.app** naar *Programma's* → eerste keer rechtsklik → **Open**.
- **Linux:** pak `Nada-Shesha-Linux-x64.tar.gz` uit → draai `./installeer.sh` (zet Nada Shesha met icoon direct in je menu en op je bureaublad).

---

## Overzicht van de belangrijkste functies

### 1. Startscherm met levende grondtonen & speelbare voorbeelden

Zodra je Nada Shesha opent hoor je geen lege werktafel, maar kun je met één klik de grondtoon aanraken (**Voel de grondtoon**) of kiezen uit vier levende sferen (*Stil en geaard*, *Zacht ontwaken*, *Warme beweging*, *Heldere focus*). Onderaan kies je direct uit speelbare **Voorbeelden** (*Nachtbrons*, *Mond in de Zak*, *First Light*, *Kruisklank*, *Adem-reis*, *Discipline*, *Avondtrio*), open je de **Bibliotheek**, of stap je meteen in **Leer Nada**.

![Startscherm met voorbeeldenmenu](docs/screens/start-voorbeelden.png)

---

### 2. Leer Nada · 14 interactieve reizen (7 kralen × Basis & Diepte)

Geen droge handleiding, maar **14 korte, speelbare lessen** verdeeld over zeven kralen (*Aarde, Water, Vuur, Lucht, Stem, Licht, Stilte*), elk met een **Basis (A)** en **Diepte (B)**-reis. Een slimme gids wijst telkens exact de knop aan die je nodig hebt, luistert mee naar wat je speelt, en sluit in reis **7B** (*Na je hand*) de cirkel door jouw eigen eerste klankschaalslag uit **1A** weer terug te laten keren in de stilte.

![Leer Nada 7 kralen en 14 reizen](docs/screens/leer-nada-14-reizen.png)

![Einde van reis 7B in Luisterstilte](docs/screens/stilte-eerste-slag.png)

---

### 3. Vier nieuwe klankschaal- en resonantiemotoren + 240-sterren E8-ruimte

Gebouwd op echt gemeten **CC0-klankschalen** (*BigSoundBank / La Sonothèque*) en een **240-wortel E8-klankruimte** waarin elke klank een exacte tegenpool (*antipode*) heeft:

- **Kielwater** — gehamerde bronzen klankschaal met bewegende waterlijn, deining, klopsnelheid en aanraakbare 5-laags bronzen schaal in **Klanklab**.
- **Kantelglas** — dubbele glasrand gekoppeld aan de 240-sterren E8-sterrenkaart (*Naar de buurster*, *Spiegel de klank*, *Volg de ring*).
- **Mondzijde** — zingende stem-snaar die van *oe* naar *aa* opent en zacht op een *m* wegsterft.
- **Na je hand** — zwevende boventonen waarvan de grondtoon wegvalt zodra je loslaat, zodat je oor zelf de toon blijft aanvullen.

![Klanklab met de gehamerde bronzen schaal van Kielwater](docs/screens/klanklab-kielwater.png)

![Kantelglas en de 240-sterren E8-sterrenkaart in reis 6A](docs/screens/licht-6a-sterrenkaart.png)

---

### 4. Moderne Hip-Hop × Nada Shesha: `Sub-808`, 3 droge kits, `Raster`/`Zak` & `Rol`

Volledig zero-allocation op de audiothread, ontworpen voor maximale droge punch zonder brij:

- **`Sub-808`** — monofone sub-bas met vaste startfase (`0.0`), pitch-klap, continue-fase legato-glide (`0–400 ms`), asymmetrische verzadiging met DC-blocker, erft de projectstemming (*Reine klank*) en heeft vier directe knoppen: **`Glijden · Klap · Korrel · Lengte`**.
- **Drie droge moderne drumkits** — **`Nacht-808`** (*donkere trap*), **`Fluister-Groove`** (*alt-rap / swing*) en **`Metaal & Glas`** (*drill-hybride*), met ingebouwde drum-bus clipper (**`Druk`**) en automatische kick-ducks-808.
- **Tempo-relatieve pocket (`Raster` & `Zak`)** — kick en bas strak op de tel, snare erachter en hi-hats in de swing (automatisch schalend met elk BPM).
- **Bewerkbare Hi-Hat Rolls (`Rol`)** — schrijft echte noten (`1/24`, `1/32`, `1/48`) met oplopende aanslag, optionele toonhoogtedaling (`-2` tot `-5 st`) en desgewenst één apart **Rolaccent**-spoor voor ruimtelijke accenten.
- **Twee direct speelbare showcases onder *Voorbeelden*:** **`Nachtbrons`** (`142 BPM` donkere trap met in maat 8 totale stilte → één bronsslag op `Kielwater` → 808-drop) en **`Mond in de Zak`** (`100 BPM` alt-rap met `Fluister-Groove`, `Mondzijde`-hook en tempo-gelockte `Kala`-klei).

![Nachtbrons in de Studio met Sub-808, Nacht-808 en Rol](docs/screens/nachtbrons-hiphop.png)

![Klanklab voor de Sub-808](docs/screens/klanklab-sub808.png)

---

### 5. Levend ritme (`Kala`), 3D-ruimte (`Richting`), `Reine klank` & Live Info-lens

- **`Kala` (*Levend ritme*)** — vijf manieren om tijd te ordenen (*Kringloop*, *Vlechtwerk*, *Stuiterstenen*, *Zwerm*, *Wortelnet*) over acht fysieke materialen (*Vel, Hout, Brons, Obsidiaan, Water, IJs, Tabla, Klei*), nu met tempo-gelockte **`Tegenstem`** (`Vrij · 1 op 4 · 3 op 8 · 3 op 2`) die precies in de gaten van kick en snare antwoordt.
- **Reine klank (`22-Shruti`) & Levende toetsen** — hoor direct het verschil tussen gelijke zwevende stemming en zuivere verhoudingen, met begeleide toetsen en microtonale cent-offset per noot.
- **Richting (3D binauraal) & Kamerband** — plaats elk spoor om je hoofd heen of in een gedeelde akoestische ruimte.
- **Live Info-lens (`i`)** — beweeg over elke knop of elk instrument en zie direct een levende visuele uitleg in helder Nederlands, met één klik **Hoor het verschil**.

![Mond in de Zak met Kala Tegenstem 3 op 8 en de live Info-lens](docs/screens/mond-in-de-zak-kala.png)

---

### 6. Drie werkmanieren: `Guide`, `Kweek` & `Studio` (+ `Luisterstilte`)

- **`Start` → `Guide`** — bouw stap voor stap een compleet stuk op in dialoog, met vormbogen (*Vormgever*) en direct hoorbare keuzes.
- **`Kweek`** — zaai één klank, akkoord of eigen stemopname en laat levende variaties uit elkaar groeien (ritme-splitsingen, spiegelingen, *Tijdskristal* en kruisingen).
- **`Studio`** — volledige tijdlijn in **Vrij** (pure seconden) of **Puls** (BPM/raster), **Noten**, **Paint**, **Mixer**, **Klankveld**, **Klanklab**, **Momenten (A/B/C/D)** en **AI Master**.
- **`Luisterstilte` (`Tab`)** — laat het hele scherm verdwijnen tot enkel ademend geluid; druk op **`R`** (*Vang het restant*) om de laatste vier seconden nagalm direct als zaadje in je stuk te bewaren.

---

### 7. Optionele `Agent Nada` met omkeerbaar `PROEF` & lokale privacy

Met **`Ctrl+L`** open je op elk scherm (ook op *Start*) de zijbalk van **Agent Nada**. Elke voorgestelde bewerking landt eerst als omkeerbaar **`PROEF`** (*Voor / Na / Behoud / Verwerp*), zodat je eerst hoort wat er verandert voordat je iets bewaart. Eigen microfoonopnamen blijven standaard **altijd lokaal op jouw computer** en gaan nooit zonder jouw expliciete keuze naar een clouddienst.

![Agent Nada direct vanaf Start met Ctrl+L](docs/screens/start-agent-nada.png)

![Reis 5B met Agent Nada en omkeerbaar PROEF](docs/screens/stem-proef-agent.png)

---

## Eigen AI-sleutels (optioneel)

Nada Shesha werkt volledig zonder sleutels. Wil je **Agent Nada** of cloud-klankgeneratie aanzetten, plak je eigen sleutels dan in **Instellingen** (opgeslagen in `~/.config/nada/keys.toml` op Linux, `%APPDATA%\nada\keys.toml` op Windows of `~/Library/Application Support/nada/keys.toml` op macOS):

```toml
# Assistent (kies er een)
ANTHROPIC_API_KEY = "..."    # Claude
GEMINI_API_KEY = "..."       # Gemini + Google Lyria RealTime
OPENAI_API_KEY = "..."       # OpenAI

# Klankgeneratie (optioneel)
STABILITY_API_KEY = "..."    # Stable Audio 3
ELEVENLABS_API_KEY = "..."   # Sound Effects v3
FAL_KEY = "..."              # fal.ai audiomodellen
```

---

## Het stuk is een tekstbestand (`project.toml`)

Elk Nada-project is een gewone map met één leesbaar `project.toml`-bestand en zijn geluiden. De motor speelt alleen dat bestand af; het scherm, de commandoregel en Agent Nada werken allemaal door dezelfde gecontroleerde wijziging. Eén keer **Ongedaan** draait dus ook een hele reeks wijzigingen in één klap terug.

## Bouwen uit broncode (voor ontwikkelaars)

Je hebt een recente stabiele Rust-toolchain nodig (op Linux ook `libasound2-dev`, `libudev-dev` en `pkg-config`):

```sh
cargo run --release --bin nada-shesha   # opent de studio (GUI)
cargo run --release --bin nada -- --help # volledige CLI
```

Belangrijkste CLI-commando's:

```sh
nada new mijn-stuk
nada journey mijn-reismap 1a
nada check examples/first
nada render examples/first -o first.wav --tail auto
nada play examples/first --device null
nada describe
nada measure examples/first
nada undo mijn-stuk
```

## Licentie

MIT — zie [LICENSE](LICENSE).
