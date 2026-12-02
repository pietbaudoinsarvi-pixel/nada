use std::borrow::Cow;

pub(crate) const KRUISKLANK: &str = "Kruisklank";
pub(crate) const HERINNERING: &str = "Herinnering";
pub(crate) const VERWERING: &str = "Verwering";
pub(crate) const SPIEGELBEELD: &str = "Spiegelbeeld";
pub(crate) const ZWAARTEKRACHT: &str = "Zwaartekracht";
pub(crate) const SAMENLEVEN: &str = "Samenleven";
pub(crate) const HOUTEN_KAM: &str = "Houten kam";
pub(crate) const STERRENKAART: &str = "Sterrenkaart";
pub(crate) const VERSTERKER: &str = "Versterker";
pub(crate) const BAMBOEFLUIT: &str = "Bamboefluit";
pub(crate) const FLUITTYPES: [(&str, &str); 2] = [("bansuri", "Open"), ("shakuhachi", "Donker")];

pub(crate) const TEGENSTEM_CHOICES: [(&str, &str); 4] = [
    ("vrij", "Vrij"),
    ("1/4", "1 op 4"),
    ("3/8", "3 op 8"),
    ("3/2", "3 op 2"),
];
pub(crate) const TEGENSTEM_HELP: &str = "Kies slagen op tellen, of laat het ritme vrij lopen. Bij 3 op 8 verdeel je drie slagen over twee maten.";

pub(crate) const LETTERKLANKEN: [(&str, &str); 6] = [
    ("lam", "Zachte inzet"),
    ("vam", "Donker met adem"),
    ("ram", "Felle inzet"),
    ("yam", "Langzaam open"),
    ("ham", "Volle adem"),
    ("om", "Lage aanloop"),
];

pub(crate) const KIT_STYLES: [(&str, &str); 9] = [
    ("midwest_emo", "Droge band"),
    ("imagine_lovers", "Brede zaal"),
    ("naruto_taiko", "Lage trommen"),
    ("indian_sacred", "Vel en kruik"),
    ("neural_ritual", "Levende vellen"),
    ("psy_shpongle", "Kwik en kristal"),
    ("nacht_808", "Nacht-808"),
    ("fluister_groove", "Fluister-Groove"),
    ("metaal_en_glas", "Metaal & Glas"),
];

pub(crate) fn drum_voice(piece: nada_core::devices::kit::Piece) -> &'static str {
    use nada_core::devices::kit::Piece::*;
    match piece {
        Kick => "Kick",
        Rim => "Rand",
        Snare => "Snare",
        BrushSnare => "Borstel",
        Clap => "Klap",
        ClosedHat => "Hihat dicht",
        PedalHat => "Pedaal",
        OpenHat => "Hihat open",
        TomLow => "Lage tom",
        TomMid => "Middentom",
        TomHigh => "Hoge tom",
        Crash => "Crashbekken",
        Splash => "Spatbekken",
        Ride => "Rijbekken",
        RideBell => "Bekkenbel",
        Tambourine => "Tamboerijn",
        Cowbell => "Koebel",
        Shaker => "Schudei",
        TaikoDeep => "Diepe trom",
        TaikoHigh => "Spantrom",
        Hyoshigi => "Houtblok",
        TablaBayan => "Buigvel",
        TablaDayanNa => "Randvel",
        TablaDayanTun => "Zingend vel",
        Ghatam => "Kruik",
        Mridangam => "Dubbelvel",
        Dhol => "Bastrom",
        Kanjira => "Raamtrom",
        Ghungroo => "Enkelbellen",
        LiquidMercuryDrop => "Kwikdruppel",
        GlassImplosion => "Glasslag",
        NeuralCymbalFold => "Vouwbekken",
        SubQuakePulse => "Basbeving",
        QuantumRimFracture => "Randsplinter",
        BreathGongHalo => "Ademgong",
    }
}

pub(crate) fn material_name(material: nada_core::devices::chimera::Archetype) -> &'static str {
    match material {
        nada_core::devices::chimera::Archetype::BansuriFlute => BAMBOEFLUIT,
        _ => material.name(),
    }
}

pub(crate) fn plain_text(text: &str) -> Cow<'_, str> {
    if text.contains('\u{2014}') {
        Cow::Owned(text.replace('\u{2014}', " · "))
    } else {
        Cow::Borrowed(text)
    }
}

pub(crate) fn key_label_nl(key: &str) -> Cow<'_, str> {
    let Some((tonic, mode)) = key.trim().split_once(char::is_whitespace) else {
        return Cow::Borrowed(key);
    };
    let mode = match mode.trim().to_ascii_lowercase().as_str() {
        "major" => "majeur",
        "minor" => "mineur",
        "dorian" => "dorisch",
        "phrygian" => "frygisch",
        "mixolydian" => "mixolydisch",
        "lydian" => "lydisch",
        "locrian" => "locrisch",
        "aeolian" => "eolisch",
        "ionian" => "ionisch",
        _ => return Cow::Borrowed(key),
    };
    Cow::Owned(format!("{tonic} {mode}"))
}

pub(crate) fn moment_label_nl(entry: &nada_core::moments::MomentEntry) -> String {
    entry.summary_nl().replacen(
        &format!(" · {} · ", entry.key),
        &format!(" · {} · ", key_label_nl(&entry.key)),
        1,
    )
}

/// Keep the user's track key intact; translate the instrument words in generated names.
pub(crate) fn track_words_nl(text: &str) -> Cow<'_, str> {
    for (slug, label) in [
        ("sam_tihai", "Drie keer thuiskomen"),
        ("sam_bamboe", "Antwoord op fluit"),
    ] {
        if let Some(suffix) = text.strip_prefix(slug)
            && (suffix.is_empty() || suffix.starts_with(['-', '_']))
        {
            return Cow::Owned(format!("{label}{}", suffix.replace('_', " ")));
        }
    }
    let mut words = Cow::Borrowed(text);
    let mut offset = 0;
    for part in text.split_inclusive(['_', '-']) {
        let word = part.trim_end_matches(['_', '-']);
        let label = match word {
            "bansuri" | "Bansuri" => "bamboefluit",
            "scanned" => "Vloeibare snaar",
            "prism" => "Klankprisma",
            "kala" | "Kala" => "levend ritme",
            "tanpura" | "Tanpura" => "grondtoon",
            "tabla" | "Tabla" => "handtrom",
            "sitar" | "Sitar" => "rinkelende snaren",
            "Chimera" | "chimera" => KRUISKLANK,
            _ => {
                offset += part.len();
                continue;
            }
        };
        words
            .to_mut()
            .replace_range(offset..offset + word.len(), label);
        offset += label.len() + (part.len() - word.len());
    }
    words
}

pub(crate) fn human_label(text: &str) -> String {
    let clean = plain_text(text);
    let clean = track_words_nl(&clean).replace('_', " ");
    let mut chars = clean.chars();
    chars.next().map_or_else(String::new, |first| {
        format!("{}{}", first.to_uppercase(), chars.as_str())
    })
}

pub(crate) fn instrument_badge(track: &nada_core::project::Track) -> &'static str {
    match track.instrument.as_ref().map(|device| device.kind.as_str()) {
        Some("kielwater") => "Schaal",
        Some("kantelglas") => "Glas",
        Some("mondzijde") => "Stem-snaar",
        Some("na_je_hand") => "Nabeeld",
        Some("scanned") => "Snaar",
        Some("bansuri") => "Fluit",
        Some("guitar") => "Gitaar",
        Some("tanpura") => "4 snaren",
        Some("chimera") => KRUISKLANK,
        Some("kala") => "Levend ritme",
        Some("kit" | "drums") => "Slagwerk",
        Some("sub808") => "Sub-808",
        Some("synth") => "Synth",
        Some("sampler") => "Sampler",
        Some("texture") => "Textuur",
        _ => "Audio",
    }
}

pub(crate) fn knob_label_nl(device_kind: &str, knob: &str) -> String {
    let known = match (device_kind, knob) {
        ("kielwater", "waterline") => Some("Waterlijn"),
        ("kielwater", "slosh_hz") => Some("Deining"),
        ("kielwater", "beat_scale") => Some("Klopsnelheid"),
        ("kielwater", "release_ms") => Some("Uitklank"),
        ("kantelglas", "tilt_deg") => Some("Kantelen"),
        ("kantelglas", "double_edge") => Some("Dubbele rand"),
        ("kantelglas", "pickup") => Some("Kijkhoek"),
        ("kantelglas", "release_ms") => Some("Naglans"),
        ("mondzijde", "mouth") => Some("Mond"),
        ("mondzijde", "bow_point") => Some("Streek"),
        ("mondzijde", "lips_ms") => Some("Lippen"),
        ("mondzijde", "breath") => Some("Lucht mee"),
        ("na_je_hand", "transfer_s") => Some("Weggeven"),
        ("na_je_hand", "lift_ms") => Some("Hand lichten"),
        ("na_je_hand", "release_ms") => Some("Nablijven"),
        ("na_je_hand", "silk") => Some("Zijde"),
        ("kielwater", "profile") => Some("Klankschaal-profiel"),
        ("mondzijde", "articulation") => Some("Letterklank"),
        ("kielwater" | "kantelglas" | "mondzijde" | "na_je_hand", "root") => Some("E8-ster"),
        ("kielwater" | "kantelglas" | "mondzijde" | "na_je_hand", "tuning") => Some("Stemming"),
        ("kielwater" | "kantelglas" | "mondzijde" | "na_je_hand", "mirror") => Some("Spiegel"),
        (_, "target_root") => Some("Doelster"),
        (_, "rub_drive") => Some("Wrijving"),
        (_, "strike_position") => Some("Raakpunt"),
        (_, "natural_beat_scale") => Some("Zweving volgt toonhoogte"),
        (_, "damp") => Some("Handdemping"),
        (_, "side") => Some("Slagzijde"),
        ("guitar", "style") => Some("Gitaar-karakter"),
        ("guitar", "voicing") => Some("Akkoordligging"),
        ("guitar", "strum_ms") => Some("Strijksnelheid"),
        ("guitar", "grit") => Some("Rauwheid"),
        ("guitar", "twang") => Some("Snijkracht"),
        ("guitar", "ring") => Some("Meeklinken"),
        ("guitar", "damping") => Some("Demping"),
        ("guitar", "body_res") => Some("Klankkast"),
        ("scanned", "tension") => Some("Spanning"),
        ("scanned", "damping") => Some("Demping"),
        ("scanned", "excite") => Some("Strijk"),
        ("scanned", "gravity") => Some("Zwaarte"),
        ("prism", "sieve") => Some("Filter"),
        ("prism", "smear") => Some("Waas"),
        ("prism", "warp") => Some("Spreiding"),
        ("prism", "mix") => Some("Mix"),
        ("bansuri", "style") => Some("Fluittype"),
        ("bansuri", "breath") => Some("Ademlucht"),
        ("bansuri", "chiff") => Some("Luchtaanzet"),
        ("bansuri", "overblow") => Some("Overblazen"),
        ("bansuri", "meend_ms") => Some("Glijtijd"),
        ("bansuri", "vibrato_depth") => Some("Vibratodiepte"),
        ("bansuri", "warmth") => Some("Warmte"),
        ("chimera", "faces") => Some("Spreekmond"),
        ("chimera", "attack_graft") => Some("Geleende aanslag"),
        ("kit", "neural_morph") => Some("Klank-evolutie"),
        ("neural_amp", "feedback") => Some("Meeklinken"),
        ("e8", "drift") => Some("Sterrenreis"),
        ("memory", "span_ms") => Some("Geheugenduur"),
        ("memory", "vividness") => Some("Helder spoor"),
        ("erosion", "exposure") => Some("Blootstelling"),
        ("erosion", "heal") => Some("Herstel"),
        ("mirror", "sensitivity") => Some("Gevoeligheid"),
        ("mirror", "glide") => Some("Glijden"),
        ("gravity", "orbit") => Some("Omloop"),
        ("gravity", "doppler") => Some("Toonbuiging"),
        ("symbiosis", "appetite") => Some("Honger"),
        ("symbiosis", "metabolism") => Some("Leefritme"),
        ("chimera", "morph_x") => Some("Klankkleur links/rechts"),
        ("chimera", "morph_y") => Some("Klankkleur hoog/laag"),
        ("chimera", "body_warp") => Some("Boventonen"),
        ("chimera", "orbit_depth") => Some("Eigen beweging"),
        ("chimera", "mutate") => Some("Klankvariatie"),
        ("chimera", "breath") => Some("Adem"),
        ("kala", "law") => Some("Tijdswet"),
        ("kala", "matter") => Some("Materiaal"),
        ("kala", "cohesion") => Some("Samenhang"),
        ("kala", "tension") => Some("Ritmespanning"),
        ("kala", "alive") => Some("Levendigheid"),
        ("tanpura", "tuning") => Some("Meeklinkende snaar"),
        ("tanpura", "jawari") => Some("Snaarglans"),
        ("tanpura", "cycle_s") => Some("Tijd tussen rondes"),
        ("tanpura", "breath") => Some("Adembeweging"),
        ("tanpura", "warmth") => Some("Houtwarmte"),
        ("sub808", "glide_ms") => Some("Glijden"),
        ("sub808", "punch") => Some("Klap"),
        ("sub808", "grit") => Some("Korrel"),
        ("sub808", "release_ms") => Some("Lengte"),
        ("kala", "tegenstem") => Some("Tegenstem"),
        ("kit" | "drum_clip", "clip") => Some("Druk"),
        ("kit", "snare_wire") => Some("Snarenmat"),
        ("kit", "style") => Some("Slagwerkstijl"),
        ("kit", "punch") => Some("Slagkracht"),
        ("kit", "tone") => Some("Klankkleur"),
        ("kit", "room") => Some("Ruimte"),
        ("kit", "taiko_depth") => Some("Lage slagen"),
        ("synth", "cutoff_hz") => Some("Helderheid"),
        ("synth", "resonance") => Some("Resonantie"),
        ("synth", "detune_cents") => Some("Ontstemming"),
        ("synth", "sub") => Some("Onderbas"),
        ("synth", "unison") => Some("Dubbelstemmen"),
        ("neural_amp", "morph") => Some("Meng klank A/B"),
        ("neural_amp", "input_db") => Some("Ingangsniveau"),
        ("neural_amp", "mutate") => Some("Vervorming"),
        ("neural_amp", "cabinet") => Some("Speakerkast"),
        ("neural_amp", "route") => Some("Signaalpad"),
        ("neural_amp", "sag") => Some("Buizendruk"),
        ("memory", "forgetting") => Some("Vervaging"),
        ("memory", "drift_cents") => Some("Toonverloop"),
        ("erosion", "material") => Some("Verwering"),
        ("erosion", "age") => Some("Ouderdom"),
        ("mirror", "antimatter") => Some("Klankschaduw"),
        ("mirror", "fold_ms") => Some("Spiegelduur"),
        ("gravity", "mass") => Some("Zwaarte"),
        ("symbiosis", "bond") => Some("Wisselwerking"),
        ("reverb", "shimmer") => Some("Nagalmglans"),
        ("reverb", "decay_s") => Some("Nagalmduur"),
        ("filter", "cutoff_hz") => Some("Helderheid"),
        ("compressor", "threshold_db") => Some("Drempel"),
        ("saturation", "drive_db") => Some("Verzadiging"),
        ("modulation", "mode") => Some("Bewegingstype"),
        ("width", "width") => Some("Stereobreedte"),
        (_, "mix") => Some("Effectmix"),
        (_, "output_db") => Some("Uitgangsniveau"),
        (_, "cutoff_hz") => Some("Helderheid"),
        (_, "attack_ms") => Some("Aanzet"),
        (_, "release_ms" | "release_s") => Some("Uitklank"),
        (_, "decay_ms" | "decay_s") => Some("Vervaltijd"),
        (_, "sustain") => Some("Aanhoudniveau"),
        (_, "style") => Some("Klanktype"),
        (_, "mode") => Some("Werking"),
        (_, "time_ms" | "time_beats" | "delay_ms") => Some("Wachttijd"),
        (_, "feedback") => Some("Herhaling"),
        (_, "sync") => Some("Volg tempo"),
        (_, "ping_pong") => Some("Echo links/rechts"),
        (_, "freeze") => Some("Bevries"),
        (_, "density_hz") => Some("Dichtheid"),
        (_, "grain_ms") => Some("Korrelgrootte"),
        (_, "randomness") => Some("Spreiding"),
        ("texture", "position") => Some("Beginpunt"),
        (_, "position") => Some("Positie"),
        (_, "size") => Some("Ruimtegrootte"),
        (_, "damping") => Some("Demping"),
        (_, "pre_ms") => Some("Voorvertraging"),
        (_, "tune_semitones" | "pitch_semitones") => Some("Toonhoogte"),
        (_, "loop_on") => Some("Herhaal"),
        (_, "reverse") => Some("Achteruit"),
        (_, "wave_a") => Some("Golfvorm A"),
        (_, "wave_b") => Some("Golfvorm B"),
        (_, "osc_mix") => Some("Golfmix A/B"),
        (_, "contact") => Some("Brugdruk"),
        (_, "felt_release") => Some("Viltdemping"),
        (_, "wear") => Some("Slijtage"),
        (_, "saturate_2to1") => Some("Afronding"),
        (_, "root") => Some("Wortel"),
        (_, "morph") => Some("Overvloeiing"),
        (_, "turing") => Some("Patroonvariatie"),
        (_, "chimera") => Some("Klankmenging"),
        (_, "formant_shift") => Some("Klankvorm"),
        (_, "orbit_rate_hz") => Some("Baansnelheid"),
        (_, "body") => Some("Klanklichaam"),
        (_, "snare_wire") => Some("Snaarmat"),
        (_, "jiva_gap") => Some("Afstand tot snaar"),
        ("tanpura", "sympathy") => Some("Meetrillen"),
        (_, "low_db") => Some("Laag"),
        (_, "high_db") => Some("Hoog"),
        (_, "mid_db") => Some("Midden A"),
        (_, "bell2_db") => Some("Midden B"),
        (_, "low_cut_hz") => Some("Laagfilter"),
        (_, "high_cut_hz") => Some("Hoogfilter"),
        (_, "ratio") => Some("Verhouding"),
        (_, "makeup_db") => Some("Niveauherstel"),
        (_, "ceiling_db") => Some("Piekgrens"),
        (_, "gain_db" | "level_db") => Some("Niveau"),
        (_, "pan") => Some("Links/rechts"),
        (_, "depth") => Some("Diepte"),
        (_, "rate_hz") => Some("Snelheid"),
        (_, "knee_db") => Some("Overgang"),
        _ => None,
    };
    if let Some(lbl) = known {
        return lbl.to_owned();
    }
    let stem = [
        "_semitones",
        "_octaves",
        "_cents",
        "_beats",
        "_hz",
        "_db",
        "_ms",
        "_s",
    ]
    .into_iter()
    .find_map(|suffix| knob.strip_suffix(suffix))
    .unwrap_or(knob);
    human_label(stem)
}

pub(crate) fn knob_help_nl(device_kind: &str, knob: &str) -> &'static str {
    if let Some(kind) = nada_core::devices::sacred::SacredKind::from_id(device_kind)
        && let Some(p) = nada_core::devices::spec(kind.id())
            .and_then(|s| s.params.iter().find(|p| p.name == knob))
    {
        return p.description;
    }
    match (device_kind, knob) {
        ("scanned", "tension") => {
            "Trek de ring strakker zodat een plooi sneller langs de snaar trekt."
        }
        ("scanned", "damping") => "Rem het natrillen van de snaar af.",
        ("scanned", "excite") => {
            "Strijk steviger langs het raakpunt terwijl je de toets vasthoudt."
        }
        ("scanned", "gravity") => "Trek de snaar sneller terug naar haar ruststand.",
        ("prism", "sieve") => {
            "Laat de zwakkere deeltonen wijken tot alleen de helderste naalden overblijven."
        }
        ("prism", "smear") => "Laat de uitklank van de deeltonen langer hangen.",
        ("prism", "warp") => "Buig de deeltonen omlaag of omhoog rond de oorspronkelijke klank.",
        ("prism", "mix") => "Meng de oorspronkelijke aanslag met het geslepen geluid.",
        ("bansuri", "chiff") => "Voegt een zacht luchtstootje toe aan het begin van de toon.",
        ("bansuri", "overblow") => "Laat sterk aangeblazen tonen hoger en helderder meeklinken.",
        ("guitar", "style") => {
            "Kies een open, rinkelende gitaar, een ruige aanslag, strakke snaren of een warme bas."
        }
        ("guitar", "voicing") => {
            "Laat elke noot uitwaaieren in een open akkoord of dicht op elkaar liggende tonen."
        }
        ("guitar", "strum_ms") => {
            "Snelheid waarmee het plectrum fysiek over de snaren raakt (afwisselend neer- en opslag)."
        }
        ("guitar", "grit") => "Draai verder voor een ruigere klank bij elke aanslag.",
        ("guitar", "twang") => {
            "Geeft het plectrum een scherper randje zodat de aanslag door de band heen klinkt."
        }
        ("guitar", "ring") => "Laat de open snaren zacht meeklinken.",
        ("bansuri", "style") => "Kies een warme open fluit of een donkere fluit met meer ademruis.",
        ("bansuri", "breath") => "Hoeveel houtige ademlucht door de fluittoon heen ruist.",
        ("bansuri", "meend_ms") => "Lengte van vloeiende glijtonen bij overlappende noten.",
        ("bansuri", "vibrato_depth") => "Hoe diep de aangehouden toon organisch wiegt.",
        ("tanpura", "tuning") => "Kies welke toon naast de grondtoon meeklinkt.",
        ("tanpura", "jawari") => "Laat de boventonen hoger oplichten na een aanslag.",
        ("tanpura", "jiva_gap") => "Laat na de pluk een zilveren rand uit de snaar groeien.",
        ("tanpura", "sympathy") => "Laat boventonen van de andere snaren mee trillen.",
        ("tanpura", "cycle_s") => "Bepaal hoe lang de vier snaren over één plukronde doen.",
        ("tanpura", "breath") => "Laat de snaren in tien seconden aanzwellen en weer zakken.",
        ("tanpura", "warmth") => "Breng de lage gloed van de klankkast naar voren.",
        ("sub808", "glide_ms") => {
            "Schuif naar de volgende bastoon door twee noten te laten overlappen."
        }
        ("sub808", "punch") => "Geef de bas een korte val in toonhoogte aan het begin van de slag.",
        ("sub808", "grit") => "Voeg boventonen toe om de bas ook uit kleine luidsprekers te horen.",
        ("sub808", "release_ms") => {
            "Bepaal hoe lang de bastoon doorzingt nadat je de toets loslaat."
        }
        ("kit" | "drum_clip", "clip") => {
            "Rond de hardste slagtoppen af. Zachte tikken houden hun aanslag."
        }
        ("kala", "tegenstem") => TEGENSTEM_HELP,
        ("kit", "neural_morph") => {
            "Laat iedere slag een beetje van de vorige meenemen. Zo verandert ook een vaste slagzin."
        }
        ("chimera", "faces") => {
            "Kies hoe duidelijk de mond van de ene stem door het hout van de andere klinkt."
        }
        ("chimera", "attack_graft") => {
            "Leen de aanslag van één hoek en laat je mengklank daarna uitklinken."
        }
        ("neural_amp", "feedback") => {
            "Laat de luidspreker de snaar opnieuw aanstoten terwijl je haar laat zingen."
        }
        ("e8", "drift") => "Laat een aangehouden toon langs naburige boventonen dwalen.",
        ("chimera", "morph_x") => "Schuif naar rechts om de twee rechterklanken sterker te horen.",
        ("chimera", "morph_y") => {
            "Schuif naar de bovenste of onderste klanken en hoor welke naar voren komen."
        }
        ("chimera", "body_warp") => {
            "Draai naar links voor een gong of naar rechts voor het rinkelen van glas."
        }
        ("chimera", "orbit_depth") => {
            "Hoe ver het klankpunt zelfstandig ronddwaalt over de vier hoeken."
        }
        ("chimera", "mutate") => {
            "Laat elke boventoon subtiel eigen leven leiden zodat geen twee noten identiek klinken."
        }
        ("chimera", "breath") => "Meng ademlucht door de klank, alsof iemand hem aanblaast.",
        ("kala", "law") => {
            "Kies een ronde of verweven ritme, stuiterende stenen, een zwerm of een vertakkend netwerk."
        }
        ("kala", "matter") => {
            "Hoor hoe een slag verandert op vel, hout, brons, steen, water, ijs of klei."
        }
        ("kala", "cohesion") => {
            "Hoe strak de zes ritmeknopen samen op één puls blijven (laag = zwevende zwerm)."
        }
        ("kala", "tension") => {
            "Verhoogt de ritmische spanning: drievoudige landingen of fellere ritmes door elkaar."
        }
        ("kala", "alive") => {
            "Laat elke aanslag organisch verschuiven in timing, plek en materiaal."
        }
        ("neural_amp", "morph") => {
            "Meng de twee versterkers tot de snaar precies genoeg rand krijgt."
        }
        ("neural_amp", "input_db") => {
            "Laat de snaren harder tegen de versterker duwen voor een ruiger randje."
        }
        ("neural_amp", "mutate") => {
            "Buigt het virtuele versterkercircuit voor gebroken, levende randjes."
        }
        ("neural_amp", "cabinet") => {
            "Kies waar de klank uit komt, van een open kast tot een holle hoorn."
        }
        ("memory", "forgetting") => {
            "Laat herhaalde frasen wegzakken in warme mist, terwijl nieuwe noten helder oplichten."
        }
        ("memory", "drift_cents") => "Laat herinneringen langzaam in toonhoogte wegdrijven.",
        ("erosion", "material") => {
            "Roest knettert, vorst laat stilte glinsteren, wind holt uit en mos verzacht."
        }
        ("erosion", "age") => "Hoeveel verwering het geluid standaard meedraagt.",
        ("mirror", "antimatter") => {
            "Legt een verschoven schaduw tegen de toon. Aangehouden noten worden holler."
        }
        ("mirror", "fold_ms") => "Rek de omgekeerde aanslag uit tot hij naar je toe zwelt.",
        ("gravity", "mass") => "Laat een lage noot de zes klanklagen verder uit hun baan trekken.",
        ("symbiosis", "bond") => {
            "Kies hoe beide sporen elkaar volgen. De jager wijkt uit, de meezinger trilt mee, de meelifter pakt elke inzet."
        }
        ("reverb", "shimmer") => "Mengt een octaaf-hoge glinsterende laag in de nagalmstaart.",
        ("reverb", "decay_s") => "Hoe lang de ruimte doorklinkt.",
        ("filter", "cutoff_hz") => "Draai de klank langzaam open naar het refrein.",
        ("compressor", "threshold_db") => "Verlaag de drempel om ook zachtere pieken op te vangen.",
        ("saturation", "drive_db") => {
            "Laat harde aanslagen korrelig worden, van een zachte rand tot een scherpe breuk."
        }
        ("modulation", "mode") => {
            "Kies hoe de toon beweegt, van zacht wiegen tot metaalachtig rinkelen."
        }
        ("width", "width") => "Schuif de hoge klanken uit elkaar. De bas blijft in het midden.",
        ("compressor", "attack_ms") => {
            "Draai langer open om het tikje van de aanslag door te laten."
        }
        ("compressor" | "limiter", "release_ms") => {
            "Geef de mix na een piek meer tijd om weer op adem te komen."
        }
        ("compressor", "ratio") => "Draai hoger om uitschieters steviger terug te drukken.",
        (_, "attack_ms") => "Rek de aanzet van een korte tik tot een aanzwellende toon.",
        (_, "release_ms" | "release_s") => "Laat de toon langer hangen nadat je loslaat.",
        ("e8", "root") => "Kies welke boventoon het sterkst oplicht.",
        ("e8", "morph") => "Schuif naar een naburige boventoonkleur.",
        ("e8", "turing") => "Laat de volgorde van de boventonen geleidelijk veranderen.",
        ("e8", "chimera") => "Laat verschillende klankkleuren elkaar in de boventonen raken.",
        ("delay", "time_ms" | "time_beats") => {
            "Schuif de echo’s dichter op elkaar of verder uit elkaar."
        }
        ("delay", "feedback") => "Voer meer klank terug om de echo nog een ronde te laten maken.",
        ("delay", "ping_pong") => "Laat de echo afwisselend links en rechts klinken.",
        ("delay", "sync") => "Laat de echo met de tellen van het stuk meelopen.",
        (_, "freeze") => "Houdt de klank die nu doorklinkt vast.",
        ("reverb", "size") => "Laat de klank in een kleine kamer of grote ruimte weerkaatsen.",
        ("reverb", "damping") => "Laat in de nagalm de hoge tonen sneller uitdoven.",
        (_, "mix") => "Mengt de oorspronkelijke klank met het effect.",
        (_, "cutoff_hz") => "Bepaalt vanaf welke toonhoogte het filter de klank doffer maakt.",
        (_, "gain_db" | "output_db") => "Verhoogt of verlaagt het geluidsniveau.",
        _ => "Stel op gehoor af terwijl je speelt.",
    }
}
