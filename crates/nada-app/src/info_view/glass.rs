//! The same causal drawing lives on the rack face and under the listening lens.
//! The etched contour is the reference. Only a tagged audio snapshot moves the ink.
use super::*;
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, StrokeKind, pos2};

pub(crate) struct Reading<'a> {
    pub name: &'static str,
    pub beats: [&'static str; 3],
    pub detail: &'static str,
    pub significance: Option<&'a str>,
}

pub(crate) fn reading(kind: &str) -> Option<Reading<'static>> {
    let (name, beats, detail) = match kind {
        "kielwater" => (
            "Kielwater",
            [
                "Je slag zet het water in gang",
                "De golf keert terug",
                "Sla mee of tegen de golf in",
            ],
            "De gouden stip volgt het water. Raak de rand opnieuw als de golf terugkeert en hoor de hoge tonen buigen.",
        ),
        "kantelglas" => (
            "Kantelglas",
            [
                "Eén toon blijft op zijn plek",
                "De rand klinkt dubbel",
                "Kantel het glas in stereo",
            ],
            "Houd een akkoord vast. Als je het glas draait, verhuizen de hoge deeltonen van de ene kant naar de andere.",
        ),
        "mondzijde" => (
            "Mondzijde",
            [
                "Je strijkt de snaar aan",
                "De mond kleurt de toon",
                "Je lippen sluiten op de staart",
            ],
            "Open je mond tijdens de streek. Laat los en luister hoe de klinker sluit tot een zachte m.",
        ),
        "na_je_hand" => (
            "Na je hand",
            [
                "De grondtoon draagt",
                "De boventonen groeien",
                "Licht je hand en luister verder",
            ],
            "Hoe langer je vasthoudt, hoe meer klank de hoge tonen overnemen. Je oor kan de verdwenen grondtoon blijven horen.",
        ),
        "scanned" => (
            "Vloeibare snaar",
            [
                "De strijk zet de ring in beweging",
                "De kraal leest de snaar",
                "Onder een lange toon",
            ],
            "De gouden kraal leest een ring van 64 gekoppelde massa’s. Een hogere spanning trekt iedere plooi sneller naar haar buren.",
        ),
        "prism" => (
            "Klankprisma",
            [
                "De aanslag schiet rechtdoor",
                "De boventonen waaieren uit",
                "In de staart van een akkoord",
            ],
            "De gouden naalden volgen de sterkste deeltonen. Spreiding buigt ze en Waas houdt hun glans vast na de aanslag.",
        ),
        "orbit_rhythm" => (
            "Tijdskristal",
            [
                "Elke kring tikt zijn eigen ritme",
                "De slagen schuiven naar elkaar",
                "Goud klinkt samen",
            ],
            "Iedere rij rolt één omloop uit. Een gedeelde kolom klinkt als één sterkere aanslag met een octaaf erboven.",
        ),
        "space" => (
            "Richting",
            [
                "Eén oor hoort het eerst",
                "Je andere oor ligt in de schaduw",
                "De klank krijgt een plek",
            ],
            "De afstand tussen de golven toont het tijdverschil bij je oren. De bronzen boog volgt de hoofdschaduw. Op speakers komen beide golven tegelijk aan.",
        ),
        "memory" => (
            crate::display_nl::HERINNERING,
            [
                "Herhaling vervaagt",
                "Een nieuwe noot licht op",
                "Bij de terugkeer van je refrein",
            ],
            "Vier vertraagde stemmen wegen herhalingen met spectrale novelty. Span bepaalt hun geheugen in milliseconden.",
        ),
        "gravity" => (
            crate::display_nl::ZWAARTEKRACHT,
            [
                "De bas trekt",
                "Zes klanklagen wijken uit",
                "Op de eerste lage slag",
            ],
            "Zes frequentiebanden volgen hun eigen baan. Hun snelheid verschuift de toonhoogte door Dopplerwerking.",
        ),
        "erosion" => (
            crate::display_nl::VERWERING,
            [
                "Harde slagen slijten",
                "Stilte laat kristallen groeien",
                "Na de laatste aanslag",
            ],
            "De energiesom voedt wear. In Frost opent de crystal gate na een terugval in niveau.",
        ),
        "mirror" => (
            crate::display_nl::SPIEGELBEELD,
            [
                "De aanzet keert terug",
                "Zijn staart vouwt om",
                "Tussen twee korte slagen",
            ],
            "Elke onset opent een palindroom. Fold bepaalt de lengte, antimatter mengt een frequentieverschoven schaduw.",
        ),
        "symbiosis" => (
            crate::display_nl::SAMENLEVEN,
            [
                "Sporen antwoorden",
                "De ene slag voedt de andere",
                "Tussen bas en trom",
            ],
            "De sidechain stuurt gekoppelde prooi- en roofdierpopulaties. Bond kiest predator, mutual of parasite.",
        ),
        "bridge" => (
            crate::display_nl::HOUTEN_KAM,
            [
                "Hout zingt mee",
                "Vilt vangt de uitklank",
                "Als je de snaar loslaat",
            ],
            "Twee trillende lichamen koppelen via de brug. De viltwig dempt één lichaam, slijtage tempert hoge modi.",
        ),
        "e8" => (
            crate::display_nl::STERRENKAART,
            [
                "Boventonen verschuiven",
                "Verwante tonen lichten samen op",
                "Onder een aangehouden akkoord",
            ],
            "240 E8-wortels sturen resonantie en fasekoppeling. Drift volgt naburige wortels op de Coxeter-klok.",
        ),
        "chimera" => (
            crate::display_nl::KRUISKLANK,
            [
                "Vier klanken vloeien samen",
                "Beweging verschuift het mengpunt",
                "Tijdens een lange noot",
            ],
            "Active XY volgt de Lissajous-, Tide- of chaosbaan. Faces kruist spectrale envelop en fijnstructuur.",
        ),
        "kala" => (
            "Levend ritme",
            [
                "Slagen trekken samen",
                "Elke kring raakt een andere",
                "Waar je ritme kantelt",
            ],
            "Cycle, Weave, Drop, Swarm en Mycelium sturen zes modale slaglichamen vanuit hun eigen tijdswet.",
        ),
        "tanpura" => (
            "Grondtoon",
            [
                "Vier snaren antwoorden",
                "De kam kleurt hun uitklank",
                "Onder de eerste zangnoot",
            ],
            "De plukcyclus trekt vier snaren aan. Jawari-contact wekt boventonen, de ademfase loopt op 0,1 Hz.",
        ),
        "kit" => (
            "Slagwerk",
            [
                "Slagen kleuren elkaar",
                "Elke aanslag laat iets achter",
                "Bij een terugkerend ritme",
            ],
            "Zes gekoppelde reservoirneuronen kleuren nieuwe slagen met hun voorgaande toestand. Neural morph regelt de bijdrage.",
        ),
        "eq" => (
            "Klankkleur",
            [
                "Licht een toongebied uit",
                "Andere tonen maken plaats",
                "Waar de zang wegvalt",
            ],
            "De curve combineert de twee shelves, twee bellfilters en laag- en hoogafsnijding op de werkelijke samplefrequentie.",
        ),
        "compressor" | "limiter" => (
            "Slagdruk",
            [
                "De piek buigt",
                "Zachte details blijven hoorbaar",
                "Op een plotselinge harde slag",
            ],
            "De reductiemeter toont actuele gain reduction in dB. De curve verbindt ingangsniveau met uitgangsniveau.",
        ),
        "neural_amp" => (
            crate::display_nl::VERSTERKER,
            [
                "De aanslag bijt",
                "Harde toppen ronden af",
                "Bij een open gitaarakkoord",
            ],
            "De geselecteerde NAM-modellen bepalen de transfercurve. Sag reageert op niveau, feedback laat het circuit naklinken.",
        ),
        "field" => (
            "Klankveld",
            [
                "Sporen kleuren elkaar",
                "Een slag beweegt het buurspoor",
                "Waar partijen elkaar vinden",
            ],
            "Een gerichte Field-link draagt timbre of ritme over. De attractor volgt flux, voorspelbaarheid en pauzediepte.",
        ),
        "tuning" => (
            "Reine klank",
            [
                "Tonen sluiten aan",
                "De zweving valt stil",
                "Wanneer je terts landt",
            ],
            "Reine klank kiest verhoudingen rond de grondtoon. Cents meten de afwijking ten opzichte van 12-TET.",
        ),
        "samaveda" => (
            "Stemvormen",
            [
                "De lijn ademt",
                "Eén toon draagt de beweging",
                "Aan het einde van een zangzin",
            ],
            "Zes Sāmavikāra-bewerkingen vormen de melodie. Mātrā draagt duur, de toonboog bewaart het verloop binnen de noot.",
        ),
        "motif" => (
            "Vorm lijn",
            [
                "Een lijn antwoordt",
                "Dezelfde stappen draaien om",
                "In de tweede frase",
            ],
            "MotifMirror spiegelt rond de begintoon, keert de inzetvolgorde om of schaalt de duur met behoud van cents.",
        ),
        "room" => (
            "Kamerband",
            [
                "Spelers schuiven samen",
                "Dezelfde ruimte bindt hun klank",
                "Als het ensemble inzet",
            ],
            "Kamerband legt een gedeelde return aan. Spoorrol en gekozen afstand bepalen het sendniveau van elke hoorbare partij.",
        ),
        "bass_body" => (
            "Lichaam van de bas",
            [
                "De hartslag komt naar voren",
                "Het laag maakt ruimte",
                "Als de schaal inzet",
            ],
            "In de tweede frase klinkt dezelfde bas vier decibel zachter. Alle andere sporen houden hun niveau.",
        ),
        "balance" => (
            "Klankbalans",
            [
                "Een partij komt vrij",
                "Naburige klanken maken plaats",
                "Wanneer de melodie verdwijnt",
            ],
            "Klankbalans meet pieken, luidheid en bandenergie per spoor. Rol en laagmiddenaandeel bepalen de EQ-correctie.",
        ),
        "shape" => (
            "Vormgever",
            [
                "Je stuk krijgt richting",
                "Partijen vallen om beurten in",
                "Onderweg naar het hoogtepunt",
            ],
            "Vormgever verdeelt clips per spoorrol over secties en schrijft de bijbehorende getijdepunten. PROEF bewaart het origineel.",
        ),
        _ => return None,
    };
    Some(Reading {
        name,
        beats,
        detail,
        significance: match kind {
            "scanned" => {
                Some("Een snaar smelt onder je strijk. Hij buigt traag terug. Zo klinkt geduld.")
            }
            "prism" => Some(
                "Eén klank valt uiteen in kleuren. Ze waaieren open. Je hoort wat er altijd al in zat.",
            ),
            "orbit_rhythm" => Some(
                "Ritmes lopen langs elkaar. Soms vallen ze samen. Dat moment voelt als thuiskomen.",
            ),
            "space" => Some(
                "Een klank stapt uit je hoofd. Hij draait om je heen. Je voelt weer waar je staat.",
            ),
            "samaveda" => {
                Some("Eén adem, drie tonen omlaag. Je stem buigt mee. Eeuwenoud, en toch van jou.")
            }
            "tuning" => Some(
                "De terts houdt op met zweven. De klank staat stil. Twee tonen worden één adem.",
            ),
            _ => None,
        },
    })
}

pub(crate) fn for_control<'a>(
    kind: &str,
    title: &str,
    help: &'a str,
    pure_forest: bool,
) -> Option<Reading<'a>> {
    let mut r = reading(kind)?;
    r.significance = match (kind, title) {
        ("room", "Bij het haardvuur") => Some(
            "Stemmen schuiven dichterbij. Het hout kraakt zacht mee. Je zingt voor vrienden, niet voor een zaal.",
        ),
        ("room", "Open plek in het bos") if pure_forest => Some(
            "Op de open plek draagt de galm je grondtoon het langst. Daarom blijft die toon in elke stilte zacht naklinken.",
        ),
        ("room", "Open plek in het bos") => Some(
            "De stemmen wijken uiteen. Je klank reist tussen bomen. Waar je stopt, antwoordt het bos.",
        ),
        ("field", "Deel klankkleur") => {
            Some("Twee sporen raken elkaar. Het ene kleurt het andere. Je hoort ze samen ademen.")
        }
        ("field", "Deel ritme") => {
            Some("Het ene spoor tikt aan. Het andere loopt mee. Samen vallen ze in de pas.")
        }
        ("shape", "Samen naar één toon") => {
            Some("De laatste stemmen zakken samen. Je hoort ze thuiskomen in één toon.")
        }
        ("samaveda", control)
            if control != r.name
                && control != "Op één adem omlaag"
                && !ChantSchool::ALL
                    .iter()
                    .any(|school| school.label_nl() == control) =>
        {
            Some(help)
        }
        _ => r.significance,
    };
    r.beats = match (kind, title) {
        ("motif", "Spiegel toonhoogte") => [
            "Hoog wordt laag",
            "De eerste toon blijft staan",
            "Als antwoord op je melodie",
        ],
        ("motif", "Speel achterstevoren") => [
            "Het slot begint",
            "Elke inzet keert om",
            "Bij de terugkeer van je thema",
        ],
        ("motif", "Dubbele adem") => [
            "Je lijn vertraagt",
            "Elke stap duurt dubbel",
            "Voor een brede tegenstem",
        ],
        ("motif", "Dubbele vaart") => [
            "Je lijn versnelt",
            "De afstand tussen inzetten halveert",
            "Vlak voor de volgende tel",
        ],
        ("samaveda", "Kleur de klinker donkerder") => [
            "De zang kleurt donkerder",
            "Middentonen zakken iets",
            "In het hart van je zin",
        ],
        ("samaveda", "Open de lange toon") => [
            "Een toon opent",
            "Losse lettergrepen dragen hem",
            "Midden in je zanglijn",
        ],
        ("samaveda", "Zak langzaam weg") => [
            "De toon daalt",
            "Eén adem verbindt de treden",
            "Op een aangehouden klinker",
        ],
        ("samaveda", "Echo vlak voor het slot") => [
            "Een stukje keert terug",
            "De herhaling klinkt zachter",
            "Vlak voor je slotnoot",
        ],
        ("samaveda", "Houd de zin even in") => [
            "De zin houdt in",
            "Stilte scheidt twee gebaren",
            "Waar de zanger inademt",
        ],
        ("samaveda", "Zing door de pauze heen") => [
            "Een koor antwoordt",
            "Zachte stemmen vullen de opening",
            "Tussen twee zangzinnen",
        ],
        ("samaveda", "Tijd die ademt") => [
            "Elke zin ademt",
            "Tonen krijgen verschillende lengtes",
            "Als een vaste tel knelt",
        ],
        ("chimera", "Spreekmond") => [
            "Je klank spreekt",
            "De klinker gaat door het hout",
            "Op een lange toon",
        ],
        ("chimera", "Geleende aanslag") => [
            "De inzet verandert",
            "Een andere klank raakt eerst",
            "Voor een scherpe pluk",
        ],
        ("kit", "Klank-evolutie") => [
            "De slag verandert",
            "Elke tik kleurt de volgende",
            "Bij een herhaald patroon",
        ],
        ("neural_amp", "Meeklinken") => [
            "De snaar zingt door",
            "De luidspreker voedt haar trilling",
            "Na de eerste aanslag",
        ],
        _ => r.beats,
    };
    Some(r)
}

fn dashed(p: &Painter, a: Pos2, b: Pos2, stroke: Stroke, phase: &mut f32) {
    let delta = b - a;
    let length = delta.length();
    if length <= f32::EPSILON {
        return;
    }
    let dir = delta / length;
    let mut at = 0.;
    while at < length {
        let on = *phase < 3.;
        let end = (at + if on { 3. - *phase } else { 5.5 - *phase }).min(length);
        if end <= at {
            break;
        }
        if on {
            p.line_segment([a + at * dir, a + end * dir], stroke);
        }
        *phase = (*phase + end - at) % 5.5;
        at = end;
    }
}

fn line(p: &Painter, pts: impl IntoIterator<Item = Pos2>, ghost: bool, width: f32, intensity: f32) {
    let mut points = pts.into_iter();
    let Some(mut a) = points.next() else { return };
    let mut phase = 0.;
    for b in points {
        if ghost {
            dashed(
                p,
                a,
                b,
                Stroke::new(width, MUTED.gamma_multiply(intensity)),
                &mut phase,
            );
        } else {
            p.line_segment(
                [a, b],
                Stroke::new(width + 2.3, NEON.gamma_multiply(intensity * 0.16)),
            );
            p.line_segment([a, b], Stroke::new(width, NEON.gamma_multiply(intensity)));
        }
        a = b;
    }
}

use nada_core::devices::EqResponse;
use nada_core::samaveda::{ChantSchool, PitchOrnament, yama_contour};

#[derive(Clone, Copy, Default)]
pub(crate) struct Syllable {
    pub start: f32,
    pub duration: f32,
    pub cents: f32,
    pub ornament: PitchOrnament,
}

#[derive(Default)]
pub(crate) struct Ladder {
    pub school: ChantSchool,
    pub notes: [Syllable; 3],
    pub count: usize,
    /// Playback seconds relative to the beginning of the containing pattern.
    pub playhead: Option<f32>,
    pub preceding_loop: Option<f32>,
}

fn draw_ladder(p: &Painter, field: Rect, data: &Ladder) {
    let school = data.school;
    let sample = Syllable {
        start: 0.,
        duration: 1.,
        cents: school.yama_offsets()[2],
        ornament: school.ornaments()[0],
    };
    let notes = if data.count == 0 {
        std::slice::from_ref(&sample)
    } else {
        &data.notes[..data.count]
    };
    const SAMPLES: usize = 135;
    let mut contours = [[(0., 0.); SAMPLES]; 3];
    let rungs = school.yamas();
    let mut low = rungs.last().copied().unwrap_or_default() - 30.;
    let mut high = rungs[0] + 30.;
    let mut start = f32::INFINITY;
    let mut end = f32::NEG_INFINITY;
    for (n, values) in notes.iter().zip(&mut contours) {
        start = start.min(n.start);
        end = end.max(n.start + n.duration);
        for (i, point) in values.iter_mut().enumerate() {
            *point = yama_contour(
                school,
                n.ornament,
                n.cents,
                n.duration * i as f32 / (SAMPLES - 1) as f32,
                n.duration,
            );
            low = low.min(point.0);
            high = high.max(point.0);
        }
    }
    let y = |c: f32| {
        egui::lerp(
            field.bottom() - 2.5..=field.top() + 2.5,
            (c - low) / (high - low),
        )
    };
    let x = |t: f32| {
        egui::lerp(
            field.left() + 5.0..=field.right() - 7.,
            (t - start) / (end - start).max(0.00001),
        )
    };
    for (i, &rung) in rungs.iter().enumerate() {
        let wt = i as f32 / (rungs.len() - 1) as f32;
        let mut flare: f32 = 0.;
        if data.count > 0
            && let Some(now) = data.playhead
        {
            for (note, curve) in notes.iter().zip(&contours) {
                let mut elapsed = now - (note.start + note.duration);
                if elapsed < 0.
                    && let Some(period) = data.preceding_loop
                {
                    elapsed += period;
                }
                if (0.0..0.300).contains(&elapsed) && (curve[SAMPLES - 1].0 - rung).abs() <= 21.51 {
                    flare = flare.max(1. - elapsed / 0.300);
                }
            }
        }
        let base = if rung == 0. { 0.55 } else { 0.28 + 0.5 * wt };
        let ink = if rung == 0. || flare > 0. { GOLD } else { BONE };
        let stroke = Stroke::new(
            if rung == 0. { 1.4 } else { 0.8 + 0.4 * wt },
            ink.gamma_multiply(base + (1. - base) * flare),
        );
        let a = pos2(field.left(), y(rung));
        let b = pos2(field.right(), a.y);
        if rung < 0. {
            dashed(p, a, b, stroke, &mut 0.);
        } else {
            p.line_segment([a, b], stroke);
        }
        if rung == 0. {
            let at = a + vec2(2.5, 0.);
            p.line_segment(
                [pos2(at.x, field.top()), at],
                Stroke::new(0.8, GOLD.gamma_multiply(0.36)),
            );
            for dy in [-1., 1.] {
                for dx in [-1., 1.] {
                    p.line_segment(
                        [at + vec2(0., dy * 2.5), at + vec2(dx * 2.5, 0.)],
                        Stroke::new(1., GOLD),
                    );
                }
            }
        }
    }
    for (note, values) in notes.iter().zip(&contours) {
        let point = |i: usize| {
            pos2(
                x(note.start + note.duration * i as f32 / (SAMPLES - 1) as f32),
                y(values[i].0),
            )
        };
        let mut start = 0;
        for (i, &(_, bow)) in values.iter().enumerate().skip(1) {
            // egui snaps the ends of individual horizontal line segments to pixels.
            // Draw a held terrace in one stroke so sub-pixel samples never leave holes.
            let a = point(start);
            let b = point(i);
            if i + 1 < SAMPLES
                && a.y == b.y
                && b.y == point(i + 1).y
                && values[start].1 == bow
                && values[i + 1].1 == bow
            {
                continue;
            }
            p.line_segment([a, b], Stroke::new(1.4 * (1. - 0.4 * bow), NEON));
            start = i;
        }
    }
    // Draw the landing last. One full obsidian pixel separates its edge from both the curve and the rung.
    for (note, values) in notes.iter().zip(&contours) {
        let cents = values[SAMPLES - 1].0;
        let ppp = p.ctx().pixels_per_point();
        let center_pixel = |v: f32| ((v * ppp).floor() + 0.5) / ppp;
        let at = pos2(
            center_pixel(x(note.start + note.duration)),
            center_pixel(y(cents)),
        );
        p.circle_filled(at, 3.5, OBSIDIAN);
        if rungs.iter().any(|r| (r - cents).abs() <= 21.51) {
            p.circle_filled(at, 2.5, GOLD);
        } else {
            p.circle_stroke(at, 2., Stroke::new(1., MUTED));
        }
    }
}

#[derive(Default)]
pub(crate) struct Plot {
    pub(crate) before: Option<EqResponse>,
    pub(crate) after: Option<EqResponse>,
    pub(crate) bands: Option<[f64; 4]>,
    pub(crate) ladder: Ladder,
}

pub(crate) fn paint(
    p: &Painter,
    rect: Rect,
    kind: &str,
    probe: Option<&CausalProbe>,
    legends: bool,
) {
    paint_plot(p, rect, kind, probe, legends, &Plot::default());
}

/// The timing wavelets share one reference impulse. Only tagged motor measurements
/// displace either trace or light an ear. A stopped or absent source leaves the rails empty.
fn paint_spatial(p: &Painter, field: Rect, probe: Option<&CausalProbe>) {
    use crate::spatial_ui::{bearing, head, source};
    let p = p.with_clip_rect(field);
    let col = field.height().min(37.);
    let c = field.left_center() + vec2(col / 2., 0.);
    p.circle_stroke(c, 14., Stroke::new(1., SOFT_LINE));
    head(&p, c, 5.);
    let left = field.left() + col;
    let spatial = probe.map(|q| q.spatial).filter(|s| s.dist_m > 0.);
    if let Some(s) = spatial {
        let v = bearing(s.angle_rad);
        source(&p, c + v * 13.8, 2.8, v.y > 0., NEON);
        if s.shadow_db > 0.01 && s.ear_lead_dir != 0. {
            let far = -s.ear_lead_dir.signum() * std::f32::consts::FRAC_PI_2;
            let points = (0..=20)
                .map(|i| {
                    let t = (i as f32 / 20. - 0.5) * std::f32::consts::TAU / 3.;
                    c + bearing(far + t) * 9.3
                })
                .collect();
            p.add(egui::Shape::line(
                points,
                Stroke::new(0.7 + 2.2 * (s.shadow_db / 22.).clamp(0., 1.), BRONZE),
            ));
        }
    }
    p.vline(left, field.y_range(), Stroke::new(1., SOFT_LINE));
    let sounding =
        spatial.filter(|_| probe.is_some_and(|q| q.flags & nada_core::live::PROBE_SIGNAL != 0));
    for (i, label) in ["L", "R"].into_iter().enumerate() {
        let y = field.top() + field.height() * (0.25 + 0.5 * i as f32);
        p.text(
            pos2(left + 3., y),
            Align2::LEFT_CENTER,
            label,
            FontId::monospace(9.),
            MUTED,
        );
        let x = left + 14.;
        p.hline(x..=field.right() - 1., y, Stroke::new(0.7, SOFT_LINE));
        if let Some(s) = sounding {
            let ear = 2. * i as f32 - 1.;
            let leads = s.ear_lead_dir * ear > 0.;
            let lag = if s.ear_lead_dir * ear < 0. {
                12. * (s.itd_ms / 0.66).clamp(0., 1.)
            } else {
                0.
            };
            let color = if leads {
                GOLD
            } else if s.ear_lead_dir == 0. {
                MUTED
            } else {
                BRONZE
            };
            let points = (0..=72)
                .map(|j| {
                    let u = (j as f32 / 72.) * (field.right() - x - 1.).max(1.);
                    let time = (u - 21. - lag) * 0.28;
                    pos2(x + u, y - 6. * time.sin() * (-0.085 * time * time).exp())
                })
                .collect();
            p.add(egui::Shape::line(points, Stroke::new(1.35, color)));
        }
    }
}

fn invention_glass(p: &Painter, rect: Rect) {
    p.rect_filled(rect, 4., COOL_STUDIO_STEEL);
    theme::recessed_bevel(p, rect, 4.);
    let lip = rect.shrink(2.);
    let sheen = [
        lip.left_top(),
        lip.left_top() + vec2(lip.width() * 0.32, 0.),
        lip.left_top() + vec2(lip.width() * 0.17, lip.height() * 0.40),
        lip.left_top() + vec2(0., lip.height() * 0.52),
    ];
    p.add(egui::Shape::convex_polygon(
        sheen.to_vec(),
        Color32::from_white_alpha(6),
        Stroke::NONE,
    ));
    p.hline(
        lip.left() + 2. ..=lip.center().x,
        lip.top(),
        (0.7, STEEL_SPECULAR.gamma_multiply(0.25)),
    );
}

fn liquid_ring(p: &Painter, rect: Rect, probe: Option<&CausalProbe>) {
    invention_glass(p, rect);
    let field = rect.shrink(3.);
    let center = field.center();
    let rx = field.width() * 0.45;
    let ry = (field.height() * (13. / 31.)).min(rx * 0.75);
    let at = |phase: f32, live: bool| {
        let index = phase.rem_euclid(1.) * 14.;
        let u = index as usize % 14;
        let deflection = if live {
            probe.map_or(0., |p| {
                let x = egui::lerp(p.state[u]..=p.state[(u + 1) % 14], index.fract());
                (2. * x - 1.).clamp(-1., 1.) * 4.
            })
        } else {
            0.
        };
        let (sin, cos) = (phase * std::f32::consts::TAU).sin_cos();
        center + vec2((rx + deflection) * cos, (ry + deflection) * sin)
    };
    for (live, stroke) in [
        (false, Stroke::new(1.0, BRONZE.gamma_multiply(0.68))),
        (true, Stroke::new(3.2, NEON.gamma_multiply(0.16))),
        (true, Stroke::new(1.1, NEON.gamma_multiply(0.82))),
    ] {
        let contour = (0..=64).map(|i| at(i as f32 / 64., live)).collect();
        p.add(egui::Shape::line(contour, stroke));
    }
    let reflection = (0..=14)
        .map(|i| at(0.53 + 0.21 * i as f32 / 14., true))
        .collect();
    p.add(egui::Shape::line(
        reflection,
        Stroke::new(0.8, STEEL_SPECULAR.gamma_multiply(0.72)),
    ));
    let contact = at(0., true);
    p.line_segment(
        [contact - vec2(1., 4.), contact + vec2(2., 3.)],
        (1.3, NEON),
    );
    if let Some(q) = probe.filter(|q| q.flags & nada_core::live::PROBE_SIGNAL != 0) {
        let energy = q.state[15];
        p.circle_filled(contact, 3. + 3. * energy, GOLD.gamma_multiply(0.4 * energy));
        let bead = at(q.state[14], true);
        let tangent = (bead - at(q.state[14] - 0.002, true)).normalized();
        p.line_segment(
            [bead - 6. * tangent, bead],
            (1.6, GOLD.gamma_multiply(0.76)),
        );
        p.circle_filled(bead, 4., GOLD.gamma_multiply(0.2));
        p.circle_filled(bead, 2.1, GOLD);
    }
}

fn crystal(p: &Painter, rect: Rect, probe: Option<&CausalProbe>) {
    invention_glass(p, rect);
    let r = rect.shrink(4.);
    let at = |x, y| pos2(egui::lerp(r.x_range(), x), egui::lerp(r.y_range(), y));
    let pane = |pts: &[(f32, f32)], ink, edge| {
        p.add(egui::Shape::convex_polygon(
            pts.iter().map(|&(x, y)| at(x, y)).collect(),
            ink,
            Stroke::new(0.8, edge),
        ));
    };
    pane(
        &[(0., 0.36), (0.5, 0.12), (0.53, 0.86), (0., 0.64)],
        BRONZE.gamma_multiply(0.18),
        Color32::TRANSPARENT,
    );
    pane(
        &[(0.40, 0.76), (0.53, 0.05), (0.61, 0.83)],
        NEON.gamma_multiply(0.13),
        STEEL_SPECULAR.gamma_multiply(0.75),
    );
    pane(
        &[(0.53, 0.05), (0.64, 0.30), (0.61, 0.83)],
        STEEL_SPECULAR.gamma_multiply(0.18),
        STEEL_SPECULAR.gamma_multiply(0.55),
    );
    pane(
        &[(0.40, 0.76), (0.54, 0.59), (0.61, 0.83)],
        BRONZE.gamma_multiply(0.24),
        STEEL_SPECULAR.gamma_multiply(0.38),
    );
    p.line_segment(
        [at(0.53, 0.05), at(0.54, 0.59)],
        (0.9, STEEL_SPECULAR.gamma_multiply(0.83)),
    );
    p.line_segment(
        [at(0.53, 0.05), at(0.64, 0.30)],
        (1.25, STEEL_SPECULAR.gamma_multiply(0.94)),
    );
    let cut = probe.map_or(0.5, |p| p.state[14]);
    let y = 0.76 - 0.52 * cut;
    p.line_segment([at(0.01, y), at(0.55, y)], (1., NEON));
    if let Some(q) = probe {
        let warp = 2. * q.state[12] - 1.;
        for pair in q.state[..12]
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|v| v[1] > 0.)
        {
            let freq = pair[0];
            let spread = ((freq - 0.5) * (1.2 + 0.55 * warp) + 0.24 * warp).clamp(-0.49, 0.49);
            let start = at(0.57, 0.52 + (freq - 0.5) * 0.22);
            let end = at(0.77 + 0.21 * pair[1].sqrt(), 0.5 - spread);
            p.line_segment([start, end], (1., GOLD.gamma_multiply(0.6 + 0.4 * pair[1])));
        }
        if q.state[15] > 0. && q.flags & nada_core::live::PROBE_SIGNAL != 0 {
            p.line_segment([at(0.49, 0.50), at(0.78, 0.50)], (1.5, GOLD));
        }
    }
}

pub(crate) fn orbit(
    p: &Painter,
    rect: Rect,
    data: Option<(&nada_core::orbit_rhythm::OrbitReport, f64, Option<f64>)>,
) {
    invention_glass(p, rect);
    let radius = (rect.height() * 0.44).min(16.).min(rect.width() * 0.19);
    let center = pos2(rect.left() + radius + 5., rect.center().y);
    let strip = Rect::from_min_max(
        pos2(center.x + radius + 7., rect.top() + 4.),
        rect.right_bottom() - vec2(5., 4.),
    );
    let n = data.map_or(3, |(r, _, _)| r.lane_ticks.len());
    let first = data.map_or(0., |(report, bar, play)| {
        if report
            .lane_ticks
            .iter()
            .filter_map(|row| row.last())
            .any(|&b| b >= bar)
        {
            (play.unwrap_or(0.).max(0.) / bar).floor() * bar
        } else {
            0.
        }
    });
    if let Some((report, bar, _)) = data {
        let start = report.collision_beats.partition_point(|b| *b < first);
        for &beat in report.collision_beats[start..]
            .iter()
            .take_while(|&&b| b < first + bar)
        {
            let x = egui::lerp(strip.x_range(), ((beat - first) / bar) as f32);
            p.vline(x, strip.y_range(), (1., GOLD.gamma_multiply(0.48)));
        }
    }
    let landed = data.is_some_and(|(_, bar, beat)| beat.is_some_and(|b| b.rem_euclid(bar) < 0.14));
    let spoke_ink = if landed {
        GOLD
    } else {
        GOLD.gamma_multiply(0.45)
    };
    p.line_segment([center, center - vec2(0., radius + 1.)], (1.2, spoke_ink));
    for lane in 0..n {
        let r = radius * (0.375 + 0.625 * lane as f32 / (n - 1).max(1) as f32);
        p.circle_stroke(center, r, (1., NEON.gamma_multiply(0.70)));
        let y = egui::lerp(strip.y_range(), (lane as f32 + 0.5) / n as f32);
        p.hline(strip.x_range(), y, (0.6, MUTED.gamma_multiply(0.58)));
        if let Some((report, bar, _)) = data {
            let row = &report.lane_ticks[lane];
            let start = row.partition_point(|b| *b < first);
            for b in row[start..].iter().take_while(|b| **b < first + bar) {
                let phase = ((b - first) / bar) as f32;
                let x = egui::lerp(strip.x_range(), phase);
                let collision = report
                    .collision_beats
                    .binary_search_by(|v| v.total_cmp(b))
                    .is_ok();
                let color = if collision { GOLD } else { NEON };
                p.vline(x, y - 2.6..=y + 2.6, (1., color));
                let (s, c) = (phase * std::f32::consts::TAU).sin_cos();
                p.circle_filled(center + r * vec2(s, -c), 1.2, color);
            }
        }
    }
}
pub(crate) fn paint_plot(
    p: &Painter,
    rect: Rect,
    kind: &str,
    probe: Option<&CausalProbe>,
    legends: bool,
    plot: &Plot,
) {
    match kind {
        "scanned" => return liquid_ring(p, rect, probe),
        "prism" => return crystal(p, rect, probe),
        "orbit_rhythm" => return orbit(p, rect, None),
        _ => {}
    }
    let compact = rect.width() < 30.;
    let rim = if compact { 2. } else { 4. };
    p.rect(
        rect,
        rim,
        OBSIDIAN,
        Stroke::new(1., LINE),
        StrokeKind::Inside,
    );
    if !compact {
        theme::recessed_bevel(p, rect, rim);
    }
    let gutter = if compact { 1. } else { 6. };
    let mut field = rect.shrink(gutter);
    if legends {
        field.max.y -= 11.;
    }
    if kind == "space" {
        paint_spatial(p, field, probe);
        return;
    }
    let at = |x: f32, y: f32| {
        pos2(
            field.left() + field.width() * x,
            field.bottom() - field.height() * y,
        )
    };
    let q = probe.copied().unwrap_or_default();
    let s = q.state;
    let live = probe.is_some();
    let bright = if live { 1. } else { 0.53 };
    let axis = |pts: &[(f32, f32)], ghost| {
        let v = pts.iter().map(|&(x, y)| at(x, y));
        line(
            p,
            v,
            ghost,
            if compact { 0.8 } else { 1.4 },
            if ghost { 0.65 } else { bright },
        );
    };
    let dot = |x, y, r| {
        let center = at(x, y);
        let r = if compact { 1. } else { r };
        p.circle_filled(center, r + 2., NEON.gamma_multiply(bright * 0.18));
        p.circle_filled(center, r, NEON.gamma_multiply(bright));
    };
    let orbit = |cx, cy, rx: f32, ry: f32, ghost| {
        let pts = (0..=48).map(|i| {
            let (sn, cs) = (i as f32 * std::f32::consts::TAU / 48.).sin_cos();
            at(cx + rx * cs, cy + ry * sn)
        });
        line(p, pts, ghost, 1., if ghost { 0.48 } else { bright });
    };
    let trace = |col: usize, y: f32, height: f32, ghost: bool| {
        let pts = q
            .trace
            .iter()
            .enumerate()
            .map(|(i, f)| at(i as f32 / 15., y + height * f[col].max(0.).sqrt().min(1.)));
        line(p, pts, ghost, 1., if ghost { 0.75 } else { bright });
    };
    let mut moment = 0.52;
    match kind {
        "kielwater" | "kantelglas" | "mondzijde" | "na_je_hand" => {
            for (i, &energy) in s[4..12].iter().enumerate() {
                let x = (i as f32 + 0.5) / 8.;
                axis(&[(x, 0.16), (x, 0.82)], true);
                if live {
                    let top = 0.16 + 0.66 * energy.clamp(0., 1.).sqrt();
                    p.line_segment([at(x, 0.16), at(x, top)], (1.7, GOLD));
                    dot(x, top, 1.5);
                }
            }
            if kind == "kielwater" && live {
                p.circle_filled(at(0.5 + 0.43 * s[1], 0.5 + 0.35 * s[2]), 2.4, BONE);
            }
            moment = s[12].clamp(0., 1.);
        }
        "gravity" => {
            for i in 0..3 {
                orbit(
                    0.5,
                    0.5,
                    0.13 + 0.15 * i as f32,
                    0.11 + 0.15 * i as f32,
                    true,
                );
            }
            if live {
                for xy in s[..12].as_chunks::<2>().0 {
                    dot(xy[0], xy[1], 1.9);
                }
            }
            dot(0.5, 0.5, 1.8 + 3.5 * s[12]);
        }
        "bridge" => {
            axis(&[(0., 0.78), (0.24, 0.68), (0.53, 0.51), (1., 0.23)], true);
            let knee = 0.62 - 0.18 * s[0];
            moment = knee;
            axis(
                &[
                    (0., 0.83),
                    (0.27, 0.65 + 0.12 * s[2]),
                    (knee, 0.48 - 0.18 * s[1]),
                    (knee + 0.1, 0.2),
                    (1., 0.12 + 0.13 * s[3]),
                ],
                false,
            );
            axis(
                &[
                    (knee - 0.05, 0.95),
                    (knee + 0.05, 0.95),
                    (knee, 0.52 - 0.18 * s[0]),
                    (knee - 0.05, 0.95),
                ],
                false,
            );
        }
        "memory" => {
            for i in 0..4 {
                let x = 0.08 + 0.19 * i as f32;
                axis(&[(x - 0.055, 0.2), (x, 0.77), (x + 0.075, 0.2)], true);
                axis(
                    &[
                        (x - 0.05, 0.19),
                        (x, 0.22 + 0.44 * (1. - i as f32 / 4.) * (1. - 0.6 * s[1])),
                        (x + 0.075, 0.19),
                    ],
                    false,
                );
            }
            moment = 0.86;
            axis(
                &[(0.72, 0.19), (0.86, 0.67 + 0.27 * s[0]), (0.98, 0.19)],
                false,
            );
            dot(0.86, 0.67 + 0.27 * s[0], 1.6 + 1.6 * s[2]);
        }
        "erosion" => {
            axis(
                &[
                    (0., 0.2),
                    (0.12, 0.85),
                    (0.35, 0.72),
                    (0.52, 0.42),
                    (0.8, 0.25),
                    (1., 0.21),
                ],
                true,
            );
            let pts: [_; 23] = std::array::from_fn(|i| {
                let x = i as f32 / 22.;
                (
                    x,
                    0.15 + 0.62 * (1. - x) * (0.55 + 0.45 * (i % 2) as f32) * (1. - s[0] * 0.55),
                )
            });
            axis(&pts, false);
            for i in 0..3 {
                let x = 0.7 + i as f32 * 0.1;
                axis(
                    &[
                        (x - 0.055, 0.15),
                        (x, 0.36 + 0.45 * s[1]),
                        (x + 0.055, 0.15),
                    ],
                    false,
                );
            }
            moment = 0.76;
        }
        "mirror" | "motif" => {
            let staircase = kind == "motif";
            let seq: &[(f32, f32)] = if staircase {
                &[
                    (0., 0.22),
                    (0.12, 0.22),
                    (0.12, 0.52),
                    (0.27, 0.52),
                    (0.27, 0.78),
                    (0.46, 0.78),
                ]
            } else {
                &[
                    (0., 0.18),
                    (0.05, 0.85),
                    (0.16, 0.43),
                    (0.26, 0.63),
                    (0.37, 0.28),
                    (0.48, 0.18),
                ]
            };
            axis(seq, true);
            line(
                p,
                seq.iter()
                    .map(|&(x, y)| at(1. - x, if staircase { 1. - y } else { y })),
                false,
                1.4,
                bright,
            );
            if live && !staircase {
                for phase in s[1..5].iter().filter(|v| **v > 0.) {
                    dot(0.5 + 0.48 * phase, 0.52, 1.5);
                }
            }
        }
        "symbiosis" => {
            orbit(0.36, 0.5, 0.25, 0.38, true);
            orbit(0.42, 0.52, 0.16 + 0.1 * s[0], 0.25 + 0.17 * s[0], false);
            orbit(0.64, 0.46, 0.11 + 0.12 * s[1], 0.19 + 0.23 * s[1], false);
        }
        "e8" => {
            let stars = [
                (0.04, 0.22),
                (0.24, 0.75),
                (0.47, 0.33),
                (0.59, 0.9),
                (0.83, 0.58),
                (0.95, 0.2),
            ];
            axis(&stars, true);
            for (i, &(x, y)) in stars.iter().enumerate() {
                dot(x, y, 1.25 + 2.5 * s[4 + i * 2]);
                if i > 1 {
                    axis(&[stars[i - 2], (x, y)], false);
                }
            }
        }
        "chimera" => {
            axis(
                &[
                    (0.18, 0.14),
                    (0.18, 0.85),
                    (0.82, 0.85),
                    (0.82, 0.14),
                    (0.18, 0.14),
                ],
                true,
            );
            let (x, y) = if live { (s[0], 1. - s[1]) } else { (0.5, 0.5) };
            for a in [(0.18, 0.14), (0.82, 0.85)] {
                axis(&[a, (0.18 + x * 0.64, 0.14 + y * 0.71)], false);
            }
            dot(0.18 + x * 0.64, 0.14 + y * 0.71, 2.4);
        }
        "kala" => {
            for (i, x) in [0.14, 0.39, 0.72].into_iter().enumerate() {
                orbit(x, 0.5, 0.08, 0.24, true);
                orbit(
                    x + 0.05,
                    0.46,
                    0.06 + 0.07 * s[i],
                    0.19 + 0.21 * s[i],
                    false,
                );
            }
        }
        "tanpura" => {
            let active = (s[1] * 3.).round() as usize;
            for n in 0..4 {
                let y = 0.16 + n as f32 * 0.22;
                axis(&[(0., y), (1., y)], true);
                let pts: [_; 33] = std::array::from_fn(|i| {
                    let x = i as f32 / 32.;
                    (
                        x,
                        y + (x * std::f32::consts::PI).sin()
                            * (x * 12. + s[2] * 6.).sin()
                            * if n == active {
                                0.06 + 0.06 * s[3]
                            } else {
                                0.01
                            },
                    )
                });
                axis(&pts, false);
            }
        }
        "kit" => {
            for (i, v) in s[..6].iter().enumerate() {
                let x = 0.08 + 0.165 * i as f32;
                axis(&[(x, 0.12), (x, 0.82)], true);
                axis(
                    &[(x - 0.04, 0.18), (x, 0.28 + 0.57 * v), (x + 0.045, 0.18)],
                    false,
                );
            }
        }
        "eq" => {
            let curve = |response: &EqResponse, ghost| {
                line(
                    p,
                    (0..=96).map(|i| {
                        let t = f64::from(i) / 96.;
                        at(
                            t as f32,
                            (0.5 + response.db(40. * 400f64.powf(t)).clamp(-18., 18.) / 36.) as f32,
                        )
                    }),
                    ghost,
                    1.3,
                    1.,
                );
            };
            if let Some(eq) = &plot.before {
                curve(eq, true);
            }
            if let Some(eq) = &plot.after {
                curve(eq, false);
            } else {
                axis(&[(0., 0.5), (1., 0.5)], true);
            }
        }
        "neural_amp" | "compressor" | "limiter" if live => {
            // Distance from the unity diagonal shows how far the amp pushed
            // each measured input level. The most recent hop gets the halo.
            axis(&[(0., 0.), (1., 1.)], true);
            let levels = q.trace.map(|h| (h[0].sqrt().min(1.), h[1].sqrt().min(1.)));
            axis(&levels, false);
            let (input, output) = levels[15];
            dot(input, output, 2.);
        }
        "neural_amp" | "compressor" | "limiter" => {
            axis(&[(0., 0.), (1., 1.)], true);
        }
        "field" | "room" => {
            let nodes = if kind == "room" {
                [(0.1, 0.7), (0.3, 0.26), (0.84, 0.6)]
            } else {
                [(0.08, 0.3), (0.48, 0.74), (0.92, 0.47)]
            };
            axis(&nodes, true);
            for node in nodes {
                dot(node.0, node.1, 2.2);
                axis(
                    &[
                        node,
                        if kind == "room" {
                            (0.56, 0.7)
                        } else {
                            (0.72, 0.3)
                        },
                    ],
                    false,
                );
            }
        }
        "tuning" => {
            for ghost in [true, false] {
                line(
                    p,
                    (0..50).map(|i| {
                        let x = i as f32 / 49.;
                        at(
                            x,
                            0.5 + 0.34 * (x * 22. + if ghost { x * 2.7 } else { 0. }).sin(),
                        )
                    }),
                    ghost,
                    1.4,
                    bright,
                );
            }
        }
        "samaveda" => draw_ladder(p, field, &plot.ladder),
        "balance" => {
            axis(&[(0., 0.5), (1., 0.5)], true);
            if let Some(bands) = plot
                .bands
                .filter(|bands| bands.iter().all(|d| d.is_finite()))
            {
                for (i, delta) in bands.into_iter().enumerate() {
                    let x = (i as f32 + 0.5) / 4.;
                    axis(
                        &[(x, 0.5), (x, 0.5 + (delta / 24.).clamp(-0.49, 0.49) as f32)],
                        false,
                    );
                }
            }
        }
        "shape" => {
            axis(&[(0., 0.4), (1., 0.4)], true);
            axis(
                &[
                    (0., 0.22),
                    (0.3, 0.42),
                    (0.67, 0.84),
                    (0.82, 0.66),
                    (1., 0.25),
                ],
                false,
            );
            moment = 0.67;
        }
        _ => {
            trace(0, 0.24, 0.62, true);
            trace(1, 0.19, 0.62, false);
        }
    }
    if legends {
        let y = rect.bottom() - 7.;
        if matches!(kind, "eq" | "balance" | "samaveda")
            || (!live && matches!(kind, "neural_amp" | "compressor" | "limiter"))
        {
            let label = match kind {
                "eq" if plot.before.is_some() => "Voor  ·  Na       40 Hz tot 16 kHz",
                "eq" => "40 Hz tot 16 kHz",
                "balance" if plot.bands.is_some() => "Laag                         Hoog",
                "samaveda" => "Grondtoon",
                _ => "",
            };
            p.text(
                pos2(field.left() + 1., y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(9.),
                MUTED,
            );
            return;
        }
        if !live {
            // The etched mechanism is an illustration. A/B legends belong to a measured probe.
            p.text(
                pos2(field.left() + 1., y),
                Align2::LEFT_CENTER,
                "Werking",
                FontId::proportional(9.),
                MUTED,
            );
            return;
        }
        for (x, label, col) in [
            (field.left(), "Voor", MUTED),
            (field.left() + 43., "Na", NEON),
        ] {
            p.text(
                pos2(x + 11., y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(9.),
                col,
            );
            let pts = [pos2(x, y), pos2(x + 8., y)];
            line(p, pts, label == "Voor", 1., 1.);
        }
        // Both traces use the same local scale. Stereo RMS avoids cancellation; the
        // brightness contribution makes a change in timbre visible at constant level.
        if field.width() > 100. {
            let width = (field.width() - 80.).clamp(16., 75.);
            let scope = |after: usize| {
                q.trace.iter().enumerate().map(move |(i, f)| {
                    let level = f[after].clamp(0., 1.).sqrt();
                    let bright = f[2 + after].clamp(0., 2.) * 0.5;
                    pos2(
                        field.right() - width + width * i as f32 / 15.,
                        y + 3. - level * (2. + 6. * bright),
                    )
                })
            };
            line(p, scope(0), true, 1., 0.9);
            line(p, scope(1), false, 1., bright);
        }
        let x = at(moment, 0.).x;
        for i in 0..4 {
            let half = 2.8 * (1. - i as f32 / 4.);
            p.hline(
                x - half..=x + half,
                field.top() + i as f32,
                Stroke::new(1., GOLD),
            );
        }
        if q.ear_phase > 0. {
            p.vline(
                at(q.ear_phase, 0.).x,
                field.y_range(),
                Stroke::new(1.2, GOLD),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, epaint::Primitive};

    #[test]
    fn stemvormen_keeps_each_control_explanation_under_the_lens() {
        use nada_core::samaveda::SamavikaraOp;
        for op in SamavikaraOp::ALL {
            let r = for_control("samaveda", op.label_nl(), op.help_nl(), false).unwrap();
            assert_eq!(r.significance, Some(op.help_nl()));
        }
        let family = reading("samaveda").unwrap().significance;
        for title in ChantSchool::ALL
            .map(|s| s.label_nl())
            .into_iter()
            .chain(["Stemvormen", "Op één adem omlaag"])
        {
            assert_eq!(
                for_control("samaveda", title, "", false)
                    .unwrap()
                    .significance,
                family
            );
        }
    }

    #[test]
    fn yama_ladder_landing_dot_is_separable_from_ground_rung_at_widest_span() {
        let ctx = egui::Context::default();
        let field = Rect::from_min_size(pos2(20., 20.), vec2(134., 37.));
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let p = ui.painter();
            p.rect_filled(field, 0., OBSIDIAN);
            draw_ladder(
                p,
                field,
                &Ladder {
                    school: ChantSchool::KauthumaZuid,
                    ..Default::default()
                },
            );
        });
        let atlas = &out.textures_delta.set[&egui::TextureId::default()][0];
        let egui::ImageData::Color(atlas) = atlas.image.clone();
        let texture = |uv: egui::Vec2| {
            let tx = (uv.x * atlas.width() as f32 - 0.5).clamp(0., (atlas.width() - 1) as f32);
            let ty = (uv.y * atlas.height() as f32 - 0.5).clamp(0., (atlas.height() - 1) as f32);
            let texel =
                |i: usize, j: usize| atlas[(i.min(atlas.width() - 1), j.min(atlas.height() - 1))];
            let (x, y) = (tx as usize, ty as usize);
            let (fx, fy) = (tx.fract(), ty.fract());
            std::array::from_fn::<_, 4, _>(|k| {
                let row = |j| {
                    egui::lerp(
                        f32::from(texel(x, j)[k])..=f32::from(texel(x + 1, j)[k]),
                        fx,
                    )
                };
                egui::lerp(row(y)..=row(y + 1), fy) / 255.
            })
        };
        out.textures_delta.clear();
        let meshes = ctx.tessellate(out.shapes, out.pixels_per_point);
        // Rasterize the actual frame at the three pixel centers. The flat-color
        // engraving includes pre-rasterized atlas discs and premultiplied source-over blending.
        let pixel = |x: i32, y: i32| {
            let at = pos2(x as f32 + 0.5, y as f32 + 0.5);
            let mut rgb = [0_f32; 3];
            for clipped in &meshes {
                if !clipped.clip_rect.contains(at) {
                    continue;
                }
                let Primitive::Mesh(mesh) = &clipped.primitive else {
                    continue;
                };
                for ix in mesh.indices.as_chunks::<3>().0 {
                    let [a, b, c] = [ix[0], ix[1], ix[2]].map(|i| mesh.vertices[i as usize]);
                    let cross = |a: egui::Vec2, b: egui::Vec2| a.x * b.y - a.y * b.x;
                    let den = cross(b.pos - a.pos, c.pos - a.pos);
                    if den.abs() < 1e-8 {
                        continue;
                    }
                    let u = cross(at - a.pos, c.pos - a.pos) / den;
                    let v = cross(b.pos - a.pos, at - a.pos) / den;
                    let w = 1. - u - v;
                    if u.min(v).min(w) < -1e-5 {
                        continue;
                    }
                    let texel =
                        texture(w * a.uv.to_vec2() + u * b.uv.to_vec2() + v * c.uv.to_vec2());
                    let color: [f32; 4] = std::array::from_fn(|i| {
                        texel[i]
                            * (w * f32::from(a.color[i])
                                + u * f32::from(b.color[i])
                                + v * f32::from(c.color[i]))
                    });
                    for (dst, src) in rgb.iter_mut().zip(color) {
                        *dst = src + *dst * (1. - color[3] / 255.);
                    }
                }
            }
            Color32::from_rgb(
                rgb[0].round() as u8,
                rgb[1].round() as u8,
                rgb[2].round() as u8,
            )
        };
        let row = (field.bottom()
            - 2.5
            - (field.height() - 5.) * (294.13 + 30.) / (498.04 + 294.13 + 60.))
            .floor() as i32;
        let x = (field.right() - 7.) as i32;
        let center = pixel(x - 1, row);
        assert!(
            center.r() > 225 && center.g() > 180 && center.b() < 130,
            "landed gold: {center:?}"
        );
        let edge = pixel(x - 3, row);
        let rung = pixel(x + 5, row);
        assert!(edge.r() < 90 && edge.g() < 70, "obsidian keyline: {edge:?}");
        assert!(
            rung.r() > edge.r() + 35 && rung.g() > edge.g() + 22,
            "ground rung {rung:?}, edge {edge:?}"
        );
    }
}
