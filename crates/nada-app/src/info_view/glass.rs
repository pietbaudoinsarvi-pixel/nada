//! The same causal drawing lives on the rack face and under the listening lens.
//! The etched contour is the reference. Only a tagged audio snapshot moves the ink.
use super::*;
use egui::{Align2, FontId, Painter, Pos2, Rect, Shape, StrokeKind, pos2};

pub(crate) struct Reading {
    pub name: &'static str,
    pub beats: [&'static str; 3],
    pub detail: &'static str,
}

pub(crate) fn reading(kind: &str) -> Option<Reading> {
    let (name, beats, detail) = match kind {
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
            "22-shruti kiest verhoudingen rond de grondtoon. Cents meten de afwijking ten opzichte van 12-TET.",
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
    })
}

pub(crate) fn for_control(kind: &str, title: &str) -> Option<Reading> {
    let mut r = reading(kind)?;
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
        ("samaveda", "Klinker verschuiven") => [
            "De zang kleurt donkerder",
            "Middentonen zakken iets",
            "In het hart van je zin",
        ],
        ("samaveda", "Splits lange toon") => [
            "Een toon opent",
            "Losse lettergrepen dragen hem",
            "Midden in je zanglijn",
        ],
        ("samaveda", "Rek omlaag uit") => [
            "De toon daalt",
            "Eén adem verbindt de treden",
            "Op een aangehouden klinker",
        ],
        ("samaveda", "Dubbele cel") => [
            "Een stukje keert terug",
            "De herhaling klinkt zachter",
            "Vlak voor je slotnoot",
        ],
        ("samaveda", "Snijd met stilte") => [
            "De zin houdt in",
            "Stilte scheidt twee gebaren",
            "Waar de zanger inademt",
        ],
        ("samaveda", "Zingende adem-brug") => [
            "Een koor antwoordt",
            "Zachte stemmen vullen de opening",
            "Tussen twee zangzinnen",
        ],
        ("samaveda", "Vrije adem-maat") => [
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

fn line(p: &Painter, pts: &[Pos2], ghost: bool, width: f32, intensity: f32) {
    if ghost {
        p.add(Shape::dashed_line(
            pts,
            Stroke::new(width, MUTED.gamma_multiply(intensity)),
            3.,
            2.5,
        ));
    } else {
        p.add(Shape::line(
            pts.to_vec(),
            Stroke::new(width + 2.3, NEON.gamma_multiply(intensity * 0.16)),
        ));
        p.add(Shape::line(
            pts.to_vec(),
            Stroke::new(width, NEON.gamma_multiply(intensity)),
        ));
    }
}

pub(crate) fn paint(
    p: &Painter,
    rect: Rect,
    kind: &str,
    probe: Option<&CausalProbe>,
    legends: bool,
) {
    let compact = rect.width() < 30.;
    let rim = if compact { 2. } else { 4. };
    p.rect(
        rect,
        rim,
        OBSIDIAN,
        Stroke::new(1., LINE),
        StrokeKind::Inside,
    );
    let gutter = if compact { 1. } else { 6. };
    let mut field = rect.shrink(gutter);
    if legends {
        field.max.y -= 11.;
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
        let v: Vec<_> = pts.iter().map(|&(x, y)| at(x, y)).collect();
        line(
            p,
            &v,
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
        let pts = (0..=48)
            .map(|i| {
                let (sn, cs) = (i as f32 * std::f32::consts::TAU / 48.).sin_cos();
                at(cx + rx * cs, cy + ry * sn)
            })
            .collect::<Vec<_>>();
        line(p, &pts, ghost, 1., if ghost { 0.48 } else { bright });
    };
    let trace = |col: usize, y: f32, height: f32, ghost: bool| {
        let pts = q
            .trace
            .iter()
            .enumerate()
            .map(|(i, f)| at(i as f32 / 15., y + height * f[col].max(0.).sqrt().min(1.)))
            .collect::<Vec<_>>();
        line(p, &pts, ghost, 1., if ghost { 0.75 } else { bright });
    };
    let mut moment = 0.52;
    match kind {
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
            let pts: Vec<_> = (0..23)
                .map(|i| {
                    let x = i as f32 / 22.;
                    (
                        x,
                        0.15 + 0.62
                            * (1. - x)
                            * (0.55 + 0.45 * (i % 2) as f32)
                            * (1. - s[0] * 0.55),
                    )
                })
                .collect();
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
            let reflected = seq
                .iter()
                .map(|&(x, y)| (1. - x, if staircase { 1. - y } else { y }))
                .collect::<Vec<_>>();
            axis(&reflected, false);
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
                let pts = (0..=32)
                    .map(|i| {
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
                    })
                    .collect::<Vec<_>>();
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
        "eq" if live => {
            // Compare the actual brightness on both sides on the same hop axis.
            trace(2, 0.06, 0.88, true);
            trace(3, 0.06, 0.88, false);
        }
        "eq" => {
            axis(&[(0., 0.5), (1., 0.5)], true);
            axis(
                &[
                    (0., 0.24),
                    (0.12, 0.5),
                    (0.3, 0.5),
                    (0.47, 0.8),
                    (0.61, 0.47),
                    (0.77, 0.39),
                    (1., 0.52),
                ],
                false,
            );
        }
        "compressor" | "limiter" => {
            axis(&[(0., 0.08), (1., 0.92)], true);
            axis(
                &[
                    (0., 0.08),
                    (0.5, 0.5),
                    (1., 0.7 - 0.2 * (q.gr_db.abs() / 24.).min(1.)),
                ],
                false,
            );
        }
        "neural_amp" if live => {
            // Distance from the unity diagonal shows how far the amp pushed
            // each measured input level. The most recent hop gets the halo.
            axis(&[(0., 0.), (1., 1.)], true);
            let levels = q.trace.map(|h| (h[0].sqrt().min(1.), h[1].sqrt().min(1.)));
            axis(&levels, false);
            let (input, output) = levels[15];
            dot(input, output, 2.);
        }
        "neural_amp" => {
            axis(&[(0., 0.07), (1., 0.93)], true);
            axis(
                &[
                    (0., 0.2),
                    (0.23, 0.22),
                    (0.37, 0.28),
                    (0.63, 0.73),
                    (0.77, 0.8),
                    (1., 0.82),
                ],
                false,
            );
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
        "tuning" | "samaveda" => {
            let wave = |x: f32, shift: f32| {
                if kind == "tuning" {
                    0.5 + 0.34 * (x * 22. + shift).sin()
                } else {
                    0.28 + 0.5 * (x * std::f32::consts::PI).sin().powi(3) + shift * 0.09
                }
            };
            for g in [true, false] {
                let pts = (0..50)
                    .map(|i| {
                        let x = i as f32 / 49.;
                        (x, wave(x, if g { x * 2.7 } else { 0. }))
                    })
                    .collect::<Vec<_>>();
                axis(&pts, g);
            }
        }
        "balance" => {
            for i in 0..7 {
                let x = 0.06 + i as f32 * 0.145;
                let h = 0.4 + 0.4 * (i as f32 * 1.3).sin().abs();
                axis(&[(x - 0.025, 0.12), (x - 0.025, h)], true);
                axis(
                    &[
                        (x + 0.025, 0.12),
                        (x + 0.025, h * if i == 3 { 1.1 } else { 0.74 }),
                    ],
                    false,
                );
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
            line(p, &pts, label == "Voor", 1., 1.);
        }
        // Both traces use the same local scale. Stereo RMS avoids cancellation; the
        // brightness contribution makes a change in timbre visible at constant level.
        if live && field.width() > 100. {
            let width = (field.width() - 80.).clamp(16., 75.);
            let scope = |after: usize| {
                q.trace
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        let level = f[after].clamp(0., 1.).sqrt();
                        let bright = f[2 + after].clamp(0., 2.) * 0.5;
                        pos2(
                            field.right() - width + width * i as f32 / 15.,
                            y + 3. - level * (2. + 6. * bright),
                        )
                    })
                    .collect::<Vec<_>>()
            };
            line(p, &scope(0), true, 1., 0.9);
            line(p, &scope(1), false, 1., bright);
        }
        let x = at(moment, 0.).x;
        p.add(Shape::convex_polygon(
            vec![
                pos2(x - 2.8, field.top()),
                pos2(x + 2.8, field.top()),
                pos2(x, field.top() + 4.),
            ],
            GOLD,
            Stroke::NONE,
        ));
        if q.ear_phase > 0. {
            p.vline(
                at(q.ear_phase, 0.).x,
                field.y_range(),
                Stroke::new(1.2, GOLD),
            );
        }
    }
}
