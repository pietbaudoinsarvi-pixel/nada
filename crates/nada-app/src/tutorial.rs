//! Guided listening in the real studio. Only actions newer than the step's entry count.
mod evidence;
mod router;
use crate::{
    AudioCommand, Command, Document, LaunchMode, MainMode, Studio,
    audition::AuditionOwner,
    theme::{self, *},
};
use eframe::egui::{
    self, Align2, Context, FontId, Id, LayerId, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2,
    vec2,
};
use evidence::scroll_id;
use nada_core::{
    Engine, Frame, ListenMode, Project, SAMPLE_RATE,
    journey::{JourneyEdition, JourneyId, JourneyKey, JourneyLevel, build_journey_key},
};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum SpotlightTarget {
    Play,
    Studio,
    Mixer,
    Tijdlijn,
    Klankveld,
    Noten,
    Kweek,
    Klanklab,
    RichtingPuck,
    RichtingBehind,
    ReineKlank,
    LevendSpel,
    VormLijn,
    Kamerband,
    AddEffect,
    AgentNada,
    Vormgever,

    Luisterstilte,
    AiMaster,
    ProjectExport,
    Klankbalans,
    Tijdskristal,
    Sterrenkaart,
    Rack,
    MixerFader,
    Ritme,
    Scanned,
    Prisma,
    Voice,
    Strike,
    DroneMute,
    Library,
    LensEar,
    LiveKeys,
    NoteBody,
    NoteTail,
    Hold,
    OrbitRatio,
    OrbitChoice,
    MemoryFx,
    RequestProof,
    PianoKeys,
    ListenMode,
    MorphPad,
    FieldLink,
    FieldNode,
    ProofChoice,
    StarMirror,
    StarRing,
    PaintCanvas,
    MomentA,
    MomentB,
    CloseModal,
    TrackStrip,
    Clip,
    ProofBefore,
    ProofAfter,
    Info,
    Paint,
    OrbitPlay,

    LibraryApply,

    ProofKeep,
    Forest,
    Unison,
    Fall,

    KeyCapture,
    FieldMoveMode,
    NewCanvas,
    LibraryTab,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StepGoal {
    Play,
    ReineKlank,
    LevendSpel,
    Ornament,
    Richting,
    Kamerband,
    KlankveldLink,
    Prisma,
    Vormgever,

    Shesha,
    Finish,
    Agent,
    Voice,
    Stillness,
    Ademritme,
    Reflection,
    FirstStrike,
    BassQuieter,
    DroneReturn,
    LibrarySound,
    LensHear,
    BalanceChoice,
    ThreeNotes,
    BendNote,
    LongNote,
    HoldRelease,
    RemoveBeat,
    Orbit34,
    Orbit345,
    ShiftBeat,
    ListenReturn,
    ChoirMorph,
    FieldMove,
    MouthRelease,
    VoiceMemory,
    ProofChoice,
    StarGlide,
    StarMirror,
    StarRing,
    PaintStroke,
    RootArrival,
    MomentCapture,
    MomentRecall,
    ReleaseC,
    FirstEcho,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum EvidenceKind {
    Heard,
    Edited,
    Saved,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Route {
    Pad,
    Mixer,
    Timeline,
    Studio,
    Notes,
    Rhythm,
    Orbit,
    Rack,
    Field,
    Paint,
}

#[derive(Clone, Copy)]
pub(super) struct StepSpec {
    pub step_id: &'static str,
    pub instruction_nl: &'static str,
    pub where_it_goes_nl: &'static str,
    pub hint_nl: &'static str,
    pub gold_confirm_nl: &'static str,
    pub target: SpotlightTarget,
    pub check: StepGoal,
    evidence: EvidenceKind,
    route: Route,
    track: &'static str,
}

macro_rules! step {
    ($id:literal,$goal:ident,$target:ident,$kind:ident,$route:ident,$track:literal,$action:literal,$where:literal,$hint:literal,$confirm:literal) => {
        StepSpec {
            step_id: $id,
            check: StepGoal::$goal,
            target: SpotlightTarget::$target,
            evidence: EvidenceKind::$kind,
            route: Route::$route,
            track: $track,
            instruction_nl: $action,
            where_it_goes_nl: $where,
            hint_nl: $hint,
            gold_confirm_nl: $confirm,
        }
    };
}
const AARDE: &[StepSpec] = &[
    step!(
        "first-strike",
        FirstStrike,
        Strike,
        Heard,
        Pad,
        "",
        "Sla één keer op de bronzen klankschaal.",
        "Onthoud hoe dit klonk.",
        "Raak Kielwater aan. De schaal klinkt op C.",
        "Je eerste slag klinkt uit."
    ),
    step!(
        "bass-balance",
        BassQuieter,
        MixerFader,
        Edited,
        Mixer,
        "warme_bas",
        "Schuif Warme bas minstens 3 dB zachter tot de hartslag spreekt.",
        "Op deze C landen aan het eind zeven stemmen.",
        "Open Mixer en trek de schuif bij Warme bas omlaag.",
        "De hartslag krijgt ruimte onder de bas."
    ),
    step!(
        "drone-return",
        DroneReturn,
        DroneMute,
        Edited,
        Timeline,
        "grondtoon",
        "Zet Grondtoon even uit en weer aan.",
        "Deze balans neem je mee naar alle volgende reizen.",
        "Tik twee keer op de demper van Grondtoon. Luister tussendoor naar de bas.",
        "De bas draagt de grondtoon weer samen met de snaar."
    ),
];
const AARDE_D: &[StepSpec] = &[
    step!(
        "own-sound",
        LibrarySound,
        Library,
        Edited,
        Studio,
        "warme_bas",
        "Proef een diepe klank in Bibliotheek en zet haar op je spoor.",
        "Elke eigen klank blijft bewerkbaar in je stuk.",
        "Sleep je gekozen klank naar de bas.",
        "Je eigen klank rust onder de hartslag."
    ),
    step!(
        "lens-hear",
        LensHear,
        LensEar,
        Heard,
        Rack,
        "warme_bas",
        "Open Info op de bas en druk op Hoor het verschil.",
        "Zo hoor je bij elke knop meteen het echte oorzaak-gevolg.",
        "Wijs een regelaar op de bas aan en raak het oor in Info aan.",
        "Je hoorde de bas aan twee kanten van de regelaar."
    ),
    step!(
        "balance-choice",
        BalanceChoice,
        Klankbalans,
        Saved,
        Mixer,
        "",
        "Geef het laag ruimte met Klankbalans. Bewaar of verwerp je voorstel.",
        "Deze ruimte onderin houdt straks volle mixen open.",
        "Vergelijk beide versies en kies welke je wilt houden.",
        "Jij hebt de balans gekozen."
    ),
];
const WATER: &[StepSpec] = &[
    step!(
        "pure-third",
        ReineKlank,
        ReineKlank,
        Heard,
        Notes,
        "bamboefluit",
        "Speel de lange F boven D. Zet Reine klank uit en weer aan.",
        "Zo stemmen alle instrumenten in Nada op één grondtoon.",
        "Start de fluitzin. Hoor bij de reine kleine terts het trillen vertragen.",
        "Fluit en snaar vinden dezelfde resonantie."
    ),
    step!(
        "living-phrase",
        LevendSpel,
        LevendSpel,
        Edited,
        Notes,
        "bamboefluit",
        "Geef de fluitfrase Levend spel zodat de inzetten ademen.",
        "De natuurlijke timing reist mee naar elke variatie.",
        "Kies de eerste fluitfrase in Noten.",
        "De aanzetten kregen elk hun eigen tijd."
    ),
    step!(
        "falling-note",
        Ornament,
        Fall,
        Edited,
        Notes,
        "bamboefluit",
        "Geef de slotnoot Op één adem omlaag in Adem & Versiering.",
        "Elke versiering blijft verweven met de noot.",
        "Kies de laatste fluitnoot en daarna de dalende versiering.",
        "De fluit buigt door haar slottoon."
    ),
];
const WATER_D: &[StepSpec] = &[
    step!(
        "three-notes",
        ThreeNotes,
        LiveKeys,
        Saved,
        Studio,
        "bamboefluit",
        "Speel met Levende toetsen drie eigen tonen terug aan de fluit.",
        "Jouw eigen noten komen direct op het spoor.",
        "Speel drie toetsen en bewaar je spel.",
        "Je antwoord staat in de fluitlijn."
    ),
    step!(
        "bend-note",
        BendNote,
        NoteBody,
        Edited,
        Notes,
        "bamboefluit",
        "Buig één gespeelde noot langs de ladder.",
        "Je hand en het oor sturen nu samen de melodie.",
        "Sleep een noot in Noten omhoog of omlaag.",
        "De melodie heeft een nieuwe wending."
    ),
    step!(
        "long-note",
        LongNote,
        NoteTail,
        Edited,
        Notes,
        "bamboefluit",
        "Verleng je laatste noot boven de snaar.",
        "Deze lijn keert terug zodra je stemmen gaat mengen.",
        "Pak de rechterrand van de laatste noot.",
        "Je laatste toon vloeit langer uit."
    ),
];
const VUUR: &[StepSpec] = &[
    step!(
        "downbeat",
        Play,
        Play,
        Heard,
        Studio,
        "",
        "Tik mee op de trom of speel het stuk vanaf tel één.",
        "Die gezamenlijke landing draagt elke groove.",
        "Spatie laat de trom en gitaar samen beginnen.",
        "De eerste slag klinkt."
    ),
    step!(
        "hold-release",
        HoldRelease,
        Hold,
        Heard,
        Rhythm,
        "",
        "Houd in Kweek bij Ritme één slag vast tot de landing.",
        "Gekweekte ritmes kun je altijd terugleggen in Studio.",
        "Houd het speelvlak ingedrukt en laat op je eigen tel los.",
        "Je handen bepalen de landing."
    ),
    step!(
        "leave-gap",
        RemoveBeat,
        NoteBody,
        Edited,
        Notes,
        "kala",
        "Haal één tussenslag weg zodat het ritme sterker trekt.",
        "Wat je weglaat maakt de volgende slag zwaarder.",
        "Kies een korte noot tussen twee accenten en druk op Delete.",
        "Het gat trekt aan de volgende slag."
    ),
];
const VUUR_D: &[StepSpec] = &[
    step!(
        "three-four",
        Orbit34,
        OrbitRatio,
        Heard,
        Orbit,
        "",
        "Open Tijdskristal en speel drie tegen vier.",
        "Twee klokken die elkaar steeds weer op tel één vinden.",
        "Kies drie tegen vier en raak Hoor het ritme aan.",
        "De twee ritmes lopen in elkaar."
    ),
    step!(
        "five-pulse",
        Orbit345,
        OrbitRatio,
        Heard,
        Orbit,
        "",
        "Voeg de vijfde puls toe en tel mee tot de gezamenlijke landing.",
        "Zo bouw je vloeiende tegenritmes zonder star raster.",
        "Speel drie tegen vier tegen vijf en laat één cyclus klinken.",
        "De drie klokken vallen samen."
    ),
    step!(
        "shift-beat",
        ShiftBeat,
        NoteBody,
        Edited,
        Notes,
        "tijdskristal",
        "Verschuif één slag zodat de spanning kantelt.",
        "Dit patroon leeft nu in je ritmespoor.",
        "Sleep één aanslag in Tijdskristal iets naar links of rechts.",
        "De aanslag trekt aan zijn buren."
    ),
];
const LUCHT: &[StepSpec] = &[
    step!(
        "behind-shoulder",
        Richting,
        RichtingBehind,
        Edited,
        Mixer,
        "vloeibare_snaar",
        "Zet Vloeibare snaar in Richting achter je schouder.",
        "Deze plaats blijft in 3D aan het spoor verbonden.",
        "Raak de richtingsschijf van de snaar aan.",
        "De snaar antwoordt van achter je schouder."
    ),
    step!(
        "forest-room",
        Kamerband,
        Kamerband,
        Heard,
        Mixer,
        "",
        "Sluit Richting en kies bij Kamerband de open plek in het bos.",
        "Alle stemmen delen nu één echte akoestische ruimte.",
        "Laat één snaartoon doorklinken tussen de bomen.",
        "De ruimte klinkt om het ensemble."
    ),
    step!(
        "listen-mode",
        ListenReturn,
        ListenMode,
        Edited,
        Mixer,
        "",
        "Wissel tussen koptelefoon en speakers en schakel terug.",
        "Zo klopt je ruimtebeeld op elk systeem.",
        "Gebruik de luisterschakelaar naast Richting.",
        "Je hebt de twee ruimtebeelden vergeleken."
    ),
];
const LUCHT_D: &[StepSpec] = &[
    step!(
        "choir-morph",
        ChoirMorph,
        MorphPad,
        Edited,
        Rack,
        "tegenkoor",
        "Beweeg het koor tussen de vier hoeken van Chimera.",
        "Vier klanklichamen smelten traploos samen tot één stem.",
        "Sleep door het klankvlak op het koorspoor.",
        "De vier stemmen kregen een nieuwe verhouding."
    ),
    step!(
        "cross-link",
        KlankveldLink,
        FieldLink,
        Edited,
        Field,
        "",
        "Trek in Klankveld een draad van de snaar naar het koor.",
        "De ene stem kleurt nu live de klank van de andere.",
        "Kies Verbind A → B en sleep van Vloeibare snaar naar Tegenkoor.",
        "De snaar kleurt het koor."
    ),
    step!(
        "move-voice",
        FieldMove,
        FieldNode,
        Edited,
        Field,
        "",
        "Verplaats één stem in het veld tot de balans kantelt.",
        "Deze verweving reist mee in je eindmix.",
        "Sleep de stem van je af of dichterbij.",
        "De stem kreeg een eigen plaats."
    ),
];
const STEM: &[StepSpec] = &[
    step!(
        "mouth-release",
        MouthRelease,
        Strike,
        Heard,
        Pad,
        "",
        "Strijk Mondzijde van oe naar aa. Laat los tot de lippen sluiten in m.",
        "Elke loslating vormt een eigen medeklinker.",
        "Houd de stem even vast voordat je loslaat.",
        "De lippen sluiten om jouw klank."
    ),
    step!(
        "voice-take",
        Voice,
        Voice,
        Saved,
        Pad,
        "",
        "Neem één korte stemzin op of kies Gebruik voorbeeldstem.",
        "Je stem blijft lokaal en vormt het hart van deze frase.",
        "Zing één korte zin en stop de opname.",
        "Je zin heeft een plek in de muziek."
    ),
    step!(
        "hear-voice",
        Play,
        Play,
        Heard,
        Studio,
        "",
        "Speel je ruwe zin terug naast de begeleiding.",
        "In de volgende reis onderzoek je wat je eraan wilt bewaren.",
        "Raak Stuk aan om de stem terug te horen.",
        "Je stem klinkt tussen de instrumenten."
    ),
];
const STEM_D: &[StepSpec] = &[
    step!(
        "voice-memory",
        VoiceMemory,
        AddEffect,
        Edited,
        Rack,
        "@voice",
        "Voeg Herinnering toe of buig je zin met Stemvormen.",
        "Het stuk luistert mee en echoot je eigen kleuring.",
        "Open Effect toevoegen op je stemspoor.",
        "Je zin krijgt een antwoord."
    ),
    step!(
        "smooth-proof",
        Agent,
        AgentNada,
        Heard,
        Studio,
        "",
        "Vraag Agent Nada om een gladdere PROEF en vergelijk Voor en Na.",
        "Agent Nada doet altijd eerst een omkeerbaar voorstel.",
        "Je opname blijft hier. Vraag een proef en luister naar beide versies.",
        "Je hebt je eigen stem met de gladdere versie vergeleken."
    ),
    step!(
        "voice-choice",
        ProofChoice,
        ProofChoice,
        Saved,
        Studio,
        "",
        "Kies welke versie je houdt met Behoud of Verwerp.",
        "Jouw oor beslist wat overblijft.",
        "Raak je keuze aan in de proefbalk.",
        "Jouw keuze blijft in je stuk."
    ),
];
const LICHT: &[StepSpec] = &[
    step!(
        "star-glide",
        StarGlide,
        Sterrenkaart,
        Heard,
        Rack,
        "kantelglas",
        "Sla Kantelglas aan en sleep naar een nabije ster.",
        "Elke beweging verandert de hele resonantieruimte.",
        "Laat de boventonen onder je vinger verschuiven.",
        "Je slag klinkt op een nieuwe plek."
    ),
    step!(
        "star-mirror",
        StarMirror,
        StarMirror,
        Heard,
        Rack,
        "kantelglas",
        "Spiegel de klank en wacht terwijl ze door het stille midden keert.",
        "Elke klank heeft een exacte tegenpool.",
        "De schaal slaat opnieuw aan zodra je spiegelt.",
        "De andere kant klinkt."
    ),
    step!(
        "star-ring",
        StarRing,
        StarRing,
        Heard,
        Rack,
        "kantelglas",
        "Volg de ring één stap en luister waar de klank landt.",
        "Alle 240 sterren blijven onder je vingers bereikbaar.",
        "Laat de uitklank van de nieuwe plek doorklinken.",
        "Eén slag. 240 plekken om haar te laten klinken."
    ),
];
const LICHT_D: &[StepSpec] = &[
    step!(
        "light-stroke",
        PaintStroke,
        PaintCanvas,
        Edited,
        Paint,
        "",
        "Teken in Paint één lichtstreek boven de zwevende snaar.",
        "Je streek wordt direct hoorbaar licht in het spoor.",
        "Begin laag en laat je streek langzaam stijgen.",
        "Je lichtstreek heeft een eigen vorm."
    ),
    step!(
        "prism-haze",
        Prisma,
        Prisma,
        Edited,
        Rack,
        "vloeibare_snaar",
        "Schuif Waas open in Klankprisma voor kristallen naglans.",
        "Elke noot breekt nu in boventonen uiteen.",
        "Volg de naglans achter de snaar.",
        "De snaar glanst langer na."
    ),
    step!(
        "late-root",
        RootArrival,
        Play,
        Heard,
        Studio,
        "",
        "Luister tot A op tel twaalf landt of zet haar zelf als slotanker.",
        "Uitstel maakt de uiteindelijke landing groter.",
        "Laat de zwevende snaar doorlopen tot de lage A antwoordt.",
        "Na het wachten landt de grondtoon."
    ),
];
const STILTE: &[StepSpec] = &[
    step!(
        "moment-a",
        MomentCapture,
        MomentA,
        Saved,
        Studio,
        "",
        "Speel één C en leg Moment A vast.",
        "Moment A bewaart je hele stuk vóór de wending.",
        "Raak A aan in de rij Momenten.",
        "Moment A houdt je eerste versie vast."
    ),
    step!(
        "one-tone",
        Vormgever,
        Vormgever,
        Saved,
        Timeline,
        "",
        "Kies Samen naar één toon bij Vormgever. Vergelijk en bewaar de PROEF.",
        "Alle zeven stemmen vinden nu dezelfde C.",
        "Laat beide versies klinken voordat je kiest.",
        "De zeven stemmen landen samen."
    ),
    step!(
        "moment-b",
        MomentRecall,
        MomentB,
        Saved,
        Studio,
        "",
        "Leg Moment B vast en schakel één keer tussen A en B.",
        "Zo vergelijk je hele versies van je werk met één klik.",
        "Leg de wending vast in B en roep A terug.",
        "Je hebt beide versies gehoord."
    ),
];
const STILTE_D: &[StepSpec] = &[
    step!(
        "release-c",
        ReleaseC,
        Strike,
        Heard,
        Pad,
        "",
        "Houd C3 op Na je hand vast en laat los. Hoor je de grondtoon nog?",
        "Je oor vult zelf aan wat stilviel.",
        "Laat de hoge harmonischen zonder hun grondtoon doorzingen.",
        "De grondtoon is weg. Hoor je hem nog?"
    ),
    step!(
        "catch-tail",
        Shesha,
        Luisterstilte,
        Saved,
        Pad,
        "",
        "Open Luisterstilte met Tab. Druk R om de uitklank te vangen.",
        "Het klinkende restant wordt een zaadje in je project.",
        "Vang het restant terwijl de schaal nog uitklinkt.",
        "Je hebt de uitklank bewaard."
    ),
    step!(
        "first-echo",
        FirstEcho,
        Strike,
        Heard,
        Pad,
        "",
        "Laat de laatste boventonen uitsterven.",
        "",
        "Luister naar wat er terugkomt.",
        "Dit was je eerste slag."
    ),
];
struct ListeningNotes {
    character: &'static str,
    tools: &'static str,
    lore: &'static str,
    question: &'static str,
    steps: &'static [StepSpec],
}
fn notes(key: impl Into<JourneyKey>) -> &'static ListeningNotes {
    const JOURNEYS: [ListeningNotes; 14] = [
        ListeningNotes {
            character: "Eerste slag & vaste grond",
            tools: "Kielwater · Mixer",
            lore: "Een lage toon die je voeten weer voelbaar maakt.",
            question: "Wat heeft deze grondtoon nog nodig, en wat mag je weglaten?",
            steps: AARDE,
        },
        ListeningNotes {
            character: "Eigen klank & balans",
            tools: "Bibliotheek · Levende Lens",
            lore: "Een lage toon die je voeten weer voelbaar maakt.",
            question: "Welke klank is echt van jou?",
            steps: AARDE_D,
        },
        ListeningNotes {
            character: "Fluit op één adem",
            tools: "Reine klank · Levend spel",
            lore: "Waar een melodie stroomt en even rust.",
            question: "Welke noot wil blijven hangen, en welke wil meteen verder?",
            steps: WATER,
        },
        ListeningNotes {
            character: "Zelf spelen op water",
            tools: "Levende toetsen · Noten",
            lore: "Waar een melodie stroomt en even rust.",
            question: "Welke toon mag zakken?",
            steps: WATER_D,
        },
        ListeningNotes {
            character: "Gaten & hartslag",
            tools: "Houd vast & laat los · Noten",
            lore: "Waar de hartslag warmte krijgt.",
            question: "Waar trekt het gat het sterkst?",
            steps: VUUR,
        },
        ListeningNotes {
            character: "Tijdskristal",
            tools: "Drie tegen vier · vijfde puls",
            lore: "Waar de hartslag warmte krijgt.",
            question: "Wanneer vallen ze voor jou op het mooiste moment samen?",
            steps: VUUR_D,
        },
        ListeningNotes {
            character: "Ruimte om je heen",
            tools: "Richting · Kamerband",
            lore: "Waar dichtbij een verre stem antwoordt.",
            question: "Wie staat dichtbij, en wie mag van ver komen?",
            steps: LUCHT,
        },
        ListeningNotes {
            character: "Levende koren & Klankveld",
            tools: "Chimera · Verbind A → B",
            lore: "Waar dichtbij een verre stem antwoordt.",
            question: "Wie kleurt wie het mooist?",
            steps: LUCHT_D,
        },
        ListeningNotes {
            character: "Eigen stem & Mondzijde",
            tools: "Mondzijde · Stemopname",
            lore: "Waar je eigen klank ruimte krijgt.",
            question: "Waar hoor je jezelf het duidelijkst?",
            steps: STEM,
        },
        ListeningNotes {
            character: "Stem, herinnering & Agent Nada",
            tools: "Herinnering · PROEF",
            lore: "Waar je eigen klank ruimte krijgt.",
            question: "Wat verloor je stem toen ze gladder werd?",
            steps: STEM_D,
        },
        ListeningNotes {
            character: "De andere kant van de klank",
            tools: "Kantelglas · Sterrenkaart",
            lore: "Waar één boventoon je oor een richting geeft.",
            question: "Welke kant houd je?",
            steps: LICHT,
        },
        ListeningNotes {
            character: "Licht tekenen & wachten op A",
            tools: "Paint · Klankprisma",
            lore: "Waar één boventoon je oor een richting geeft.",
            question: "Hoe lang mag je wachten voordat de grondtoon valt?",
            steps: LICHT_D,
        },
        ListeningNotes {
            character: "Zeven stemmen naar één toon",
            tools: "Momenten · Vormgever",
            lore: "Waar de laatste toon uit je handen glijdt.",
            question: "Welk moment is het meest waar?",
            steps: STILTE,
        },
        ListeningNotes {
            character: "Na je hand",
            tools: "Loslaten · Luisterstilte",
            lore: "Waar de laatste toon uit je handen glijdt.",
            question: "Wanneer is het af?",
            steps: STILTE_D,
        },
    ];
    let key = key.into();
    &JOURNEYS
        [2 * usize::from(key.bead.number() - 1) + usize::from(key.level == JourneyLevel::Diepte)]
}

fn step_at(key: impl Into<JourneyKey>, index: usize) -> StepSpec {
    let n = notes(key);
    n.steps.get(index).copied().unwrap_or(StepSpec {
        instruction_nl: n.question,
        ..step!(
            "reflection",
            Reflection,
            AgentNada,
            Heard,
            Studio,
            "",
            "",
            "",
            "Luister nog eens naar je eigen versie.",
            ""
        )
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StepSnapshot {
    run_id: u64,
    project_epoch: u64,
    entry_seq: u64,
}

struct Run {
    key: JourneyKey,
    step: usize,
    entry: StepSnapshot,
    confirmed: Option<Instant>,
    exploring: bool,
    show_hint: bool,
    baseline: Option<Arc<Document>>,
    changed_once: bool,
    completed_steps: Vec<String>,
    proof_ready: bool,
    voice_proof: Option<String>,
    vorm_proof: Option<String>,
    listening_after: Option<(u64, u64)>,
    finish_after_listen: Option<u64>,
    entered: Instant,
    orbit_started: bool,
    tuning_changed: bool,
    scroll_requested: bool,
    last_activity: Instant,
}

impl Run {
    fn new(key: JourneyKey, step: usize, entry: StepSnapshot) -> Self {
        Self {
            key,
            step: step.min(notes(key).steps.len()),
            entry,
            confirmed: None,
            exploring: false,
            show_hint: false,
            entered: Instant::now(),
            orbit_started: false,
            tuning_changed: false,
            baseline: None,
            changed_once: false,
            completed_steps: Vec::new(),
            proof_ready: false,
            voice_proof: None,
            vorm_proof: None,
            listening_after: None,
            finish_after_listen: None,
            scroll_requested: true,
            last_activity: Instant::now(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PreviewKey {
    journey: JourneyKey,
    mode: ListenMode,
}

struct Preview {
    key: PreviewKey,
    job: Receiver<Result<Arc<[Frame]>, String>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

struct JourneyListening {
    tag: Option<u64>,
    resume_transport: bool,
    generation: u64,
}

#[derive(Default)]
pub(super) struct Tutorial {
    selected: Option<JourneyKey>,
    completed_key: Option<JourneyKey>,
    validated_steps: std::collections::BTreeMap<String, usize>,
    validation: Option<Receiver<std::collections::BTreeMap<String, usize>>>,
    selector_open: bool,
    resume_requested: bool,
    run: Option<Run>,
    run_id: u64,
    project_epoch: u64,
    seq: u64,
    gesture: Option<StepSnapshot>,
    preview: Option<Preview>,
    listening: Option<JourneyListening>,
    preview_cache: Vec<(PreviewKey, Arc<[Frame]>)>,
}

const GOLD_HOLD: Duration = Duration::from_millis(1800);
pub(super) const COACH_HEIGHT: f32 = 64.;

impl Tutorial {
    pub(crate) fn clear_gesture(&mut self) {
        self.gesture = None;
    }
    fn stamp(&self) -> StepSnapshot {
        StepSnapshot {
            run_id: self.run_id,
            project_epoch: self.project_epoch,
            entry_seq: self.seq,
        }
    }

    fn record(&mut self, goal: StepGoal) {
        let Some(run) = &mut self.run else { return };
        if goal != StepGoal::Reflection
            && run.confirmed.is_none()
            && step_at(run.key, run.step).check == goal
        {
            run.confirmed = Some(Instant::now());
        }
    }
}

impl Studio {
    pub(super) fn tutorial_context(&self) -> Option<(JourneyKey, usize, &'static str)> {
        let run = self.tutorial.run.as_ref()?;
        Some((run.key, run.step, notes(run.key).question))
    }

    pub(super) fn tutorial_instruction(&self) -> Option<&'static str> {
        let run = self.tutorial.run.as_ref()?;
        Some(step_at(run.key, run.step).instruction_nl)
    }

    pub(super) fn tutorial_reset(&mut self) {
        self.tutorial_sound_reset();
        self.tutorial.run = None;
        self.tutorial.completed_key = None;
        self.tutorial.preview = None;
        self.tutorial.selector_open = false;
        self.tutorial.resume_requested = false;
        self.tutorial.listening = None;
        self.tutorial.project_epoch = self.tutorial.project_epoch.wrapping_add(1);
        self.tutorial.gesture = None;
    }

    pub(super) fn tutorial_active(&self) -> bool {
        self.tutorial.run.is_some() || self.tutorial.completed_key.is_some()
    }
    pub(super) fn tutorial_selector_open(&self) -> bool {
        self.tutorial.selector_open
    }
    pub(crate) fn tutorial_input_stamp(&self) -> Option<StepSnapshot> {
        self.tutorial.gesture.or_else(|| self.tutorial_entry())
    }
    pub(super) fn tutorial_entry(&self) -> Option<StepSnapshot> {
        self.tutorial.run.as_ref().map(|run| run.entry)
    }

    /// The gesture belongs to the step visible when the musician began it.
    pub(super) fn tutorial_confirm_from(&mut self, entry: Option<StepSnapshot>, goal: StepGoal) {
        if entry.is_some() && self.tutorial_entry() == entry {
            self.tutorial.record(goal);
        }
    }

    pub(super) fn invalidate_tutorial_echo(&mut self) {
        self.tutorial.seq = self.tutorial.seq.wrapping_add(1);
        let stamp = self.tutorial.stamp();
        if let Some(run) = &mut self.tutorial.run {
            run.entry = stamp;
            run.confirmed = None;
        }
    }

    pub(super) fn tutorial_waiting_for_agent(&self, entry: Option<StepSnapshot>) -> bool {
        self.tutorial.run.as_ref().is_some_and(|run| {
            entry == Some(run.entry)
                && run.confirmed.is_none()
                && matches!(
                    step_at(run.key, run.step).check,
                    StepGoal::Agent | StepGoal::ProofChoice
                )
        })
    }

    pub(super) fn confirm_fresh_agent_proof(
        &mut self,
        entry: Option<StepSnapshot>,
        previous: Option<&str>,
    ) {
        let Some(run) = self
            .tutorial
            .run
            .as_ref()
            .filter(|_| self.tutorial_waiting_for_agent(entry))
        else {
            return;
        };
        let Some(change) = &self.pending_change else {
            return;
        };
        let Some(doc) = self.doc.as_ref().filter(|doc| doc.dir == change.dir) else {
            return;
        };
        let Ok(proposed) = Project::parse(&change.proposed_text) else {
            return;
        };
        let old = previous.and_then(|text| Project::parse(text).ok());
        if proposed == doc.project || old.as_ref() == Some(&proposed) {
            return;
        }

        let mut beat = self.position.beat;
        let voice_proof = run.key == JourneyKey::new(JourneyId::Stem, JourneyLevel::Diepte);
        if voice_proof {
            use nada_core::journey::journey_voice_onset;
            let Some(name) = router::voice_track(&doc.project) else {
                return;
            };
            let original = &doc.project.tracks[name];
            let Some(voice) = proposed.tracks.get(name).filter(|voice| {
                *voice != original
                    && !voice.mute
                    && old.as_ref().and_then(|p| p.tracks.get(name)) != Some(*voice)
            }) else {
                return;
            };
            let Some(start) = journey_voice_onset(original) else {
                return;
            };
            if journey_voice_onset(voice).is_none() {
                return;
            }
            beat = start;
        }

        let run = self.tutorial.run.as_mut().unwrap();
        run.voice_proof = voice_proof.then(|| change.proposed_text.clone());
        run.proof_ready = true;
        if let Some(proof) = self
            .guide
            .proef
            .as_mut()
            .filter(|p| p.text == change.proposed_text)
        {
            if voice_proof {
                proof.beat = beat;
            }
        } else {
            self.prepare_proef(beat, None, None);
        }
    }

    pub(super) fn tutorial_action(&mut self, goal: StepGoal) {
        if self.tutorial.gesture.is_none() || self.tutorial.gesture == self.tutorial_entry() {
            self.tutorial.record(goal);
        }
    }

    pub(super) fn tutorial_link_label(&self) -> String {
        if let Some(key) = self.next_journey()
            && (!self.prefs.tutorial_checkpoints.is_empty()
                || self.prefs.tutorial_completed.contains(&true)
                || self.prefs.tutorial_depth_completed.contains(&true))
        {
            format!(
                "Verder met {} · {}",
                key.slug().to_uppercase(),
                key.bead.name_nl()
            )
        } else {
            "Leer Nada · 7 kralen".into()
        }
    }

    fn next_journey(&self) -> Option<JourneyKey> {
        self.tutorial
            .run
            .as_ref()
            .map(|run| run.key)
            .or_else(|| {
                self.prefs.recent.iter().find_map(|dir| {
                    self.prefs
                        .tutorial_checkpoints
                        .values()
                        .find(|c| &c.project_dir == dir && c.step_id != COMPLETED_STEP)
                        .map(|c| c.journey_key)
                })
            })
            .or_else(|| {
                [JourneyLevel::Basis, JourneyLevel::Diepte]
                    .into_iter()
                    .find_map(|level| {
                        JourneyId::ALL
                            .into_iter()
                            .find(|bead| !self.level_done(JourneyKey::new(*bead, level)))
                            .map(|bead| JourneyKey::new(bead, level))
                    })
            })
    }

    fn level_done(&self, key: JourneyKey) -> bool {
        let i = usize::from(key.bead.number() - 1);
        match key.level {
            JourneyLevel::Basis => self.prefs.tutorial_completed[i],
            JourneyLevel::Diepte => self.prefs.tutorial_depth_completed[i],
        }
    }

    pub(super) fn open_tutorial_selector(&mut self) {
        let checkpoints = self.prefs.tutorial_checkpoints.clone();
        self.tutorial.validated_steps.clear();
        self.tutorial.validation = if checkpoints.is_empty() {
            None
        } else {
            let (send, job) = mpsc::channel();
            std::thread::spawn(move || {
                let validated = checkpoints
                    .into_iter()
                    .filter_map(|(slug, cp)| {
                        if slug != cp.journey_key.slug() || cp.step_id == COMPLETED_STEP {
                            return None;
                        }
                        let text =
                            std::fs::read_to_string(cp.project_dir.join(nada_core::PROJECT_FILE))
                                .ok()?;
                        let project = Project::parse(&text).ok()?;
                        checkpoint_index(&cp, &project).map(|step| (slug, step))
                    })
                    .collect();
                let _ = send.send(validated);
            });
            Some(job)
        };
        self.tutorial.selected = self
            .next_journey()
            .or(self.tutorial.completed_key)
            .or(Some(JourneyId::Aarde.into()));
        self.tutorial.selector_open = true;
    }

    fn close_tutorial_selector(&mut self) {
        self.tutorial.selector_open = false;
        self.tutorial.preview = None;
        self.release_audition(&AuditionOwner::Journey);
        self.release_audition(&AuditionOwner::JourneyGround);
    }

    fn resume_step(&self, key: JourneyKey) -> Option<usize> {
        self.tutorial.validated_steps.get(key.slug()).copied()
    }

    fn poll_checkpoints(&mut self, ctx: &Context) {
        let Some(job) = &self.tutorial.validation else {
            return;
        };
        match job.try_recv() {
            Ok(validated) => self.tutorial.validated_steps = validated,
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(32));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
        self.tutorial.validation = None;
    }

    fn save_tutorial_step(&mut self) {
        if let (Some(run), Some(doc)) = (&self.tutorial.run, &self.doc) {
            self.prefs.tutorial_checkpoints.insert(
                run.key.slug().into(),
                crate::preferences::TutorialCheckpoint {
                    project_dir: doc.dir.clone(),
                    journey_key: run.key,
                    step_id: checkpoint_step_id(run.key, run.step).into(),
                    completed_steps: run.completed_steps.clone(),
                },
            );
            self.tutorial
                .validated_steps
                .insert(run.key.slug().into(), run.step);
        }
        self.send(Command::SavePreferences(self.prefs.clone()));
    }

    fn launch_journey(&mut self, key: JourneyKey) {
        if self.obsidian.creating || self.project_replacement.is_some() || self.start_requested {
            return;
        }
        if self.resume_step(key).is_some()
            && self.tutorial.run.as_ref().is_some_and(|run| run.key == key)
        {
            self.close_tutorial_selector();
            return;
        }
        let preview_playing = self
            .tutorial
            .listening
            .as_ref()
            .is_some_and(|listen| listen.tag.is_some());
        self.journey_l_cut(preview_playing);
        if self.audition.is(&AuditionOwner::Journey) {
            if let Some(listen) = &mut self.tutorial.listening {
                // The callback now owns the fading PCM tail.
                listen.tag = None;
            }
            self.replace_audition_project();
        }
        self.close_tutorial_selector();
        if self.resume_step(key).is_some()
            && let Some(cp) = self.prefs.tutorial_checkpoints.get(key.slug())
        {
            if self.tutorial.run.as_ref().is_none_or(|run| run.key != key) {
                let checkpoint = cp.clone();
                self.tutorial.resume_requested = true;
                self.replace_document(Command::ResumeJourney(checkpoint));
            }
            return;
        }
        match build_journey_key(key, JourneyEdition::Starter) {
            Ok(project) => {
                let cmd = if key == JourneyKey::new(JourneyId::Stem, JourneyLevel::Diepte)
                    && let Some(voice) = self.prefs.tutorial_checkpoints.get("5a")
                {
                    Command::NewVoiceJourney(Box::new(project), voice.project_dir.clone())
                } else {
                    Command::NewStory(Box::new(project), LaunchMode::Journey(key), None)
                };
                self.replace_document(cmd);
            }
            Err(error) => self.error(error),
        }
    }

    pub(super) fn tutorial_resume_unavailable(&mut self, key: JourneyKey) {
        self.start_create_failed();
        self.tutorial.resume_requested = false;
        self.open_tutorial_selector();
        self.tutorial.selected = Some(key);
        self.notice("Deze reis kan niet worden hervat. Je kunt een nieuwe reis beginnen.");
    }

    pub(super) fn tutorial_loaded(&mut self, doc: &Document, mode: LaunchMode) {
        let requested = self.tutorial.resume_requested;
        self.tutorial_reset();
        let (key, step, completed_steps) = match mode {
            LaunchMode::Journey(key) => (key, 0, Vec::new()),
            _ if requested => {
                let Some(key) = doc.project.journey_key else {
                    return;
                };
                let Some(cp) = self.prefs.tutorial_checkpoints.get(key.slug()) else {
                    return;
                };
                if cp.project_dir != doc.dir {
                    return;
                }
                let Some(step) = checkpoint_index(cp, &doc.project) else {
                    return;
                };
                (key, step, cp.completed_steps.clone())
            }
            _ => return,
        };
        self.main_mode = MainMode::Studio;
        self.stillness = false;
        self.threshold = Default::default();
        self.agent_nada.open = false;
        self.agent_nada.focus = false;
        self.tutorial.run_id = self.tutorial.run_id.wrapping_add(1);
        let mut run = Run::new(key, step, self.tutorial.stamp());
        run.completed_steps = completed_steps;
        self.tutorial.run = Some(run);
        self.tutorial_enter_step();
        self.save_tutorial_step();
        if step == notes(key).steps.len() {
            self.reflect_with_music(false);
        }
    }

    fn reflect_with_music(&mut self, start: bool) {
        if self.doc.is_some() && !self.is_recording_any() && (self.running || start) {
            self.looping = true;
            self.set_loop();
            if !self.running {
                self.set_transport(true);
            }
        }
    }

    pub(super) fn next_tutorial_step(&mut self) {
        self.tutorial.seq = self.tutorial.seq.wrapping_add(1);
        let stamp = self.tutorial.stamp();
        let Some(run) = &mut self.tutorial.run else {
            return;
        };
        if run.step >= notes(run.key).steps.len() {
            return;
        }
        let id = checkpoint_step_id(run.key, run.step);
        if run.confirmed.is_some() && !run.completed_steps.iter().any(|done| done == id) {
            run.completed_steps.push(id.into());
        }
        run.step += 1;
        run.entry = stamp;
        run.confirmed = None;
        run.show_hint = false;
        let reflection = run.step == notes(run.key).steps.len();
        self.tutorial_enter_step();
        self.save_tutorial_step();
        if reflection {
            self.reflect_with_music(false);
        }
    }

    fn finish_journey_button(&mut self, ui: &mut Ui) {
        let proof = self.pending_change.is_some();
        let label = if proof {
            "Bewaar mijn versie & rond af"
        } else {
            "Rond reis af"
        };
        let revision = self
            .pending_change
            .as_ref()
            .map(|change| &change.proposed_text);
        let done = ui.push_id(revision, |ui| {
            ui.add_enabled(
                self.live_agent_draft.is_none(),
                Keycap::new(label).led(GOLD).small(),
            )
            .on_disabled_hover_text("Stop Agent Nada om dit voorstel te kiezen")
            .clicked()
        });
        if done.inner {
            if proof && !self.can_keep_proef() {
                self.hear_change(false);
                if let Some(run) = &mut self.tutorial.run {
                    run.finish_after_listen = self
                        .guide
                        .proef
                        .as_ref()
                        .and_then(|p| p.listening_before.map(|(tag, _)| tag));
                }
            } else if !proof || self.keep_change(false).is_some() {
                self.complete_tutorial();
            }
        }
    }

    pub(crate) fn finish_heard_tutorial_proof(&mut self, tag: u64) {
        if let Some(run) = &mut self.tutorial.run
            && run.step == notes(run.key).steps.len()
            && run.finish_after_listen == Some(tag)
        {
            run.finish_after_listen = None;
            if self.keep_change(false).is_some() {
                self.complete_tutorial();
            }
        }
    }

    fn complete_tutorial(&mut self) {
        let Some(run) = self.tutorial.run.take() else {
            return;
        };
        let key = run.key;
        let done = match key.level {
            JourneyLevel::Basis => &mut self.prefs.tutorial_completed,
            JourneyLevel::Diepte => &mut self.prefs.tutorial_depth_completed,
        };
        done[usize::from(key.bead.number() - 1)] = true;
        if let Some(cp) = self.prefs.tutorial_checkpoints.get_mut(key.slug()) {
            cp.step_id = COMPLETED_STEP.into();
        }
        self.tutorial.validated_steps.remove(key.slug());
        self.tutorial.completed_key = Some(key);
        self.send(Command::SavePreferences(self.prefs.clone()));
    }

    fn tutorial_completion_bar(&mut self, ui: &mut Ui) {
        let Some(key) = self.tutorial.completed_key else {
            return;
        };
        theme::brushed_frame(
            ui,
            cockpit_frame(false).fill(COOL_STUDIO_STEEL),
            0.62,
            false,
            |ui| {
                ui.set_min_height(40.);
                ui.horizontal_centered(|ui| {
                    ui.label(
                        egui::RichText::new(format!("{} afgerond", key.slug().to_uppercase()))
                            .color(GOLD),
                    );
                    if ui
                        .add(Keycap::new("Blijf in mijn stuk").primary())
                        .clicked()
                    {
                        self.tutorial.completed_key = None;
                    }
                    if let Some(next) = key.next()
                        && ui.add(Keycap::new("Volgende reis →")).clicked()
                    {
                        self.launch_journey(next);
                    }
                    if ui.add(Keycap::new("Naar de 7 kralen")).clicked() {
                        self.open_tutorial_selector();
                        self.tutorial.selected = Some(key);
                    }
                    if key == JourneyKey::new(JourneyId::Stilte, JourneyLevel::Diepte) {
                        if ui.add(Keycap::new("AI Master").small()).clicked()
                            && let Some(doc) = self.doc.clone()
                        {
                            self.run_ai_master(
                                ui.ctx(),
                                &doc,
                                nada_core::master::MasterStyle::Streaming,
                            );
                        }
                        if ui.add(Keycap::new("Export").small()).clicked() {
                            self.project_dialog(crate::panels::ProjectAction::Export);
                        }
                    }
                });
            },
        );
    }

    fn audition_journey(&mut self, ctx: &Context, key: JourneyKey) {
        if self.is_recording_any() {
            self.notice("Rond je opname af om het eindresultaat te horen.");
            return;
        }
        let key = PreviewKey {
            journey: key,
            mode: self
                .doc
                .as_ref()
                .map_or_else(ListenMode::default, |doc| self.heard_listen_mode(doc)),
        };
        self.claim_audition(AuditionOwner::Journey);
        if self.tutorial.listening.is_none() {
            // Withdraw pending A/B starts without rewinding the transport to its cue.
            self.panic_generation += 1;
            self.audio(AudioCommand::CancelListen(self.panic_generation));
            if self.proposal_graph.is_some() {
                // A prepared listen can already be ahead of CancelListen in the audio queue.
                // Revoke its start now and leave the selected full mix ready for resume.
                self.restore_heard_project();
            }
            self.tutorial.listening = Some(JourneyListening {
                tag: None,
                resume_transport: self.running,
                generation: self.panic_generation,
            });
            self.running = false;
            self.audio(AudioCommand::Play(false));
        }
        self.tutorial.preview = None;
        if let Some((_, pcm)) = self
            .tutorial
            .preview_cache
            .iter()
            .find(|(cached, _)| *cached == key)
        {
            self.play_journey_pcm(pcm.clone());
            return;
        }
        self.stop_journey_pcm();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (send, job) = mpsc::channel();
        let ctx = ctx.clone();
        self.tutorial.preview = Some(Preview { key, job, cancel });
        std::thread::spawn(move || {
            let _ = send.send(render_journey_preview(key, &flag));
            ctx.request_repaint();
        });
    }

    fn poll_journey_preview(&mut self) {
        let Some(job) = &self.tutorial.preview else {
            return;
        };
        if !self.audition.is(&AuditionOwner::Journey) {
            self.tutorial.preview = None;
            self.release_audition(&AuditionOwner::Journey);
            return;
        }
        let key = job.key;
        let result = match job.job.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Het luistervoorbeeld kon niet worden opgebouwd.".into())
            }
        };
        self.tutorial.preview = None;
        match result {
            Ok(pcm) => {
                let cache = &mut self.tutorial.preview_cache;
                cache.retain(|(cached, _)| cached.mode == key.mode);
                if cache.len() == 6 {
                    cache.remove(0);
                }
                cache.push((key, pcm.clone()));
                self.play_journey_pcm(pcm);
            }
            Err(error) => {
                self.release_audition(&AuditionOwner::Journey);
                self.error(error);
            }
        }
    }

    fn play_journey_pcm(&mut self, pcm: Arc<[Frame]>) {
        let tag = crate::next_barrier_tag();
        if let Some(listen) = &mut self.tutorial.listening {
            listen.tag = Some(tag);
            self.audition.begin(None);
            self.audio(AudioCommand::AuditionPair(
                tag,
                crate::audio::PairAudio::Pcm(pcm),
            ));
        }
    }

    fn stop_journey_pcm(&mut self) {
        if let Some(tag) = self
            .tutorial
            .listening
            .as_mut()
            .and_then(|listen| listen.tag.take())
        {
            self.audio(AudioCommand::CancelPair(tag));
            self.audio(AudioCommand::Audition(None));
        }
    }

    pub(super) fn journey_preview_finished(&mut self, tag: u64) {
        if self
            .tutorial
            .listening
            .as_ref()
            .and_then(|listen| listen.tag)
            == Some(tag)
        {
            self.release_audition(&AuditionOwner::Journey);
        }
    }

    pub(super) fn end_journey_preview(&mut self, replacing: bool) {
        self.tutorial.preview = None;
        self.stop_journey_pcm();
        if let Some(previous) = self.tutorial.listening.take()
            && !replacing
            && previous.resume_transport
            && previous.generation == self.panic_generation
        {
            self.running = true;
            self.audio(AudioCommand::Play(true));
        }
    }

    pub(super) fn tutorial_selector(&mut self, ctx: &Context) {
        if !self.tutorial.selector_open {
            return;
        }
        self.poll_journey_preview();
        self.poll_checkpoints(ctx);
        let mut selected = self.tutorial.selected.unwrap_or(JourneyId::Aarde.into());
        let face = cockpit_frame(false)
            .fill(COOL_STUDIO_STEEL)
            .inner_margin(0)
            .corner_radius(12);
        let modal = egui::Modal::new(Id::unique("journey_selector"))
            .frame(egui::Frame::NONE)
            .backdrop_color(egui::Color32::from_black_alpha(194))
            .show(ctx, |ui| {
                theme::brushed_frame(ui, face, 0.78, false, |ui| {
                    let width = (ctx.content_rect().width() - 28.).clamp(312., 1000.);
                    let (plate, _) = ui.allocate_exact_size(vec2(width, 540.), Sense::hover());
                    let narrow = width < 720.;
                    let x = plate.left() + if narrow { 12. } else { 24. };
                    let y = plate.top();
                    let left_w = if narrow {
                        54.
                    } else {
                        (width * 0.26).min(260.)
                    };
                    let left = Rect::from_min_size(pos2(x, y + 72.), vec2(left_w, 418.));
                    let right = Rect::from_min_max(
                        pos2(left.right() + if narrow { 10. } else { 24. }, y + 76.),
                        pos2(
                            (left.right() + 24. + 644.).min(plate.right() - 18.),
                            y + 447.,
                        ),
                    );
                    let p = ui.painter().clone();
                    p.text(
                        pos2(x, y + 21.),
                        Align2::LEFT_TOP,
                        "Leer Nada",
                        FontId::proportional(27.),
                        BONE,
                    );
                    p.text(
                        pos2(x + 139., y + 39.),
                        Align2::LEFT_CENTER,
                        "Zeven kralen",
                        FontId::proportional(14.),
                        MUTED,
                    );
                    p.line_segment(
                        [pos2(x, y + 61.), pos2(plate.right() - 24., y + 61.)],
                        Stroke::new(1., SOFT_LINE),
                    );
                    p.rect_filled(left, 9., WARM_TEMPLE_OBSIDIAN);
                    recessed_bevel(&p, left, 9.);
                    let string_x = left.left() + if narrow { 27. } else { 32. };
                    for (dx, color) in
                        [(-1., BRONZE.gamma_multiply(0.35)), (0., GOLD), (1., BRONZE)]
                    {
                        p.line_segment(
                            [
                                pos2(string_x + dx, left.top() + 8.),
                                pos2(string_x + dx, left.bottom() - 8.),
                            ],
                            Stroke::new(1., color),
                        );
                    }
                    for (i, bead) in JourneyId::ALL.into_iter().enumerate() {
                        let top = left.top() + 6. + 58. * i as f32;
                        let row = Rect::from_min_max(
                            pos2(left.left() + 2., top),
                            pos2(left.right() - 2., top + 58.),
                        );
                        let response = ui.interact(
                            row,
                            Id::unique(("journey", bead.number())),
                            Sense::click(),
                        );
                        let label = format!("{} · {}", bead.number(), bead.name_nl());
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::RadioButton,
                                ui.is_enabled(),
                                bead == selected.bead,
                                &label,
                            )
                        });
                        let active = bead == selected.bead;
                        if response.clicked() && !active {
                            selected.bead = bead;
                            self.tutorial.preview = None;
                            self.release_audition(&AuditionOwner::Journey);
                            if !self.running && !self.is_recording_any() {
                                self.claim_audition(AuditionOwner::JourneyGround);
                                self.audition.begin(Some(Duration::from_secs(2)));
                                self.audio(AudioCommand::JourneyGround(bead));
                            }
                        }
                        let active = bead == selected.bead;
                        let basis = self.prefs.tutorial_completed[i];
                        let depth = self.prefs.tutorial_depth_completed[i];
                        if active || response.hovered() {
                            p.rect_filled(
                                row.shrink2(vec2(3., 3.)),
                                5.,
                                if active {
                                    NEON.gamma_multiply(0.11)
                                } else {
                                    BONE.gamma_multiply(0.04)
                                },
                            );
                        }
                        paint_bead(&p, pos2(string_x, row.center().y), active, basis, depth);
                        if !narrow {
                            p.text(
                                pos2(left.left() + 57., row.center().y),
                                Align2::LEFT_CENTER,
                                &label,
                                FontId::proportional(if active { 18. } else { 16. }),
                                if active {
                                    BONE
                                } else {
                                    BONE.gamma_multiply(0.88)
                                },
                            );
                            p.text(
                                pos2(row.right() - 11., row.center().y),
                                Align2::RIGHT_CENTER,
                                format!("{} van 2", u8::from(basis) + u8::from(depth)),
                                FontId::proportional(11.),
                                if basis || depth { GOLD } else { MUTED },
                            );
                            if i < 6 {
                                p.line_segment(
                                    [
                                        pos2(left.left() + 54., row.bottom()),
                                        pos2(row.right() - 8., row.bottom()),
                                    ],
                                    Stroke::new(0.5, SOFT_LINE),
                                );
                            }
                        } else {
                            response.on_hover_text(label);
                        }
                    }
                    let right_p = p.with_clip_rect(right);
                    right_p.text(
                        right.min,
                        Align2::LEFT_TOP,
                        selected.bead.name_nl(),
                        FontId::proportional(30.),
                        BONE,
                    );
                    right_p.text(
                        pos2(right.right(), right.top() + 19.),
                        Align2::RIGHT_CENTER,
                        format!("{}   ·   {} BPM", selected.bead.key(), selected.bead.bpm()),
                        FontId::proportional(13.),
                        GOLD,
                    );
                    let lore = right_p.layout(
                        notes(selected).lore.into(),
                        FontId::proportional(13.5),
                        BRONZE.lerp_to_gamma(BONE, 0.65),
                        right.width(),
                    );
                    right_p.galley(right.min + vec2(0., 49.), lore, BONE);
                    let gap = if narrow { 6. } else { 14. };
                    let card_w = (right.width() - gap) / 2.;
                    for (i, level) in [JourneyLevel::Basis, JourneyLevel::Diepte]
                        .into_iter()
                        .enumerate()
                    {
                        let key = JourneyKey::new(selected.bead, level);
                        let card = Rect::from_min_size(
                            right.min + vec2(i as f32 * (card_w + gap), 94.),
                            vec2(card_w, 228.),
                        );
                        let response =
                            ui.interact(card, Id::unique(("journey_level", i)), Sense::click());
                        let label = if i == 0 { "A · Basis" } else { "B · Diepte" };
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::RadioButton,
                                ui.is_enabled(),
                                selected == key,
                                label,
                            )
                        });
                        if response.clicked() && selected != key {
                            selected = key;
                            if self.audition.is(&AuditionOwner::Journey) {
                                self.audition_journey(ctx, selected);
                            }
                        }
                        let active = key == selected;
                        let travel = theme::paint_tactile_keycap(
                            ui,
                            card,
                            response.id,
                            9.,
                            active,
                            response.hovered(),
                            response.is_pointer_button_down_on(),
                            response.clicked(),
                            NEON,
                        );
                        let inside = card
                            .shrink(if narrow { 7. } else { 16. })
                            .translate(vec2(0., travel));
                        let cp = p.with_clip_rect(inside);
                        let ink = if active { polarity(0.5) } else { BONE };
                        cp.text(
                            inside.min,
                            Align2::LEFT_TOP,
                            label,
                            FontId::proportional(if narrow { 14. } else { 19. }),
                            ink,
                        );
                        if matches!(key.slug(), "1a" | "2a" | "4a" | "7b") && !narrow {
                            crate::glyphs::paint_glyph(
                                &cp,
                                Rect::from_center_size(
                                    inside.right_top() + vec2(-10., 10.),
                                    vec2(21., 21.),
                                ),
                                crate::glyphs::Glyph::Headphones,
                                crate::glyphs::GlyphState::Idle,
                                0.,
                            );
                        }
                        let scope = Rect::from_min_max(
                            inside.min + vec2(0., 36.),
                            pos2(inside.right(), inside.top() + 113.),
                        );
                        paint_harmonics(&cp, scope, key, active);
                        let name = cp.layout(
                            notes(key).character.into(),
                            FontId::proportional(if narrow { 15. } else { 20. }),
                            ink,
                            inside.width(),
                        );
                        cp.galley(inside.min + vec2(0., 126.), name, ink);
                        let status = if self.level_done(key) {
                            "Afgerond"
                        } else if self.resume_step(key).is_some() {
                            "Onderweg"
                        } else {
                            notes(key).tools
                        };
                        let sub = cp.layout(
                            status.into(),
                            FontId::proportional(12.),
                            if active { ink } else { MUTED },
                            inside.width(),
                        );
                        cp.galley(inside.left_bottom() - vec2(0., sub.size().y), sub, ink);
                    }
                    self.tutorial.selected = Some(selected);
                    let footer = Rect::from_min_max(
                        pos2(if narrow { x } else { right.left() }, y + 455.),
                        pos2(right.right(), y + 513.),
                    );
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(footer)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        |ui| {
                            let begin = self
                                .resume_step(selected)
                                .map(|i| format!("Hervat · stap {}", i + 1))
                                .unwrap_or_else(|| "Begin reis".into());
                            if ui
                                .add_enabled(
                                    self.tutorial.validation.is_none(),
                                    Keycap::new(begin)
                                        .primary()
                                        .led(GOLD)
                                        .min_size(vec2(96., 34.)),
                                )
                                .clicked()
                            {
                                self.launch_journey(selected);
                            }
                            let playing = self.audition.is(&AuditionOwner::Journey);
                            let label = if self.tutorial.preview.is_some() {
                                "Stop voorbereiding"
                            } else if playing {
                                "Stop luisteren"
                            } else {
                                "Beluister eindresultaat"
                            };
                            if ui.add(Keycap::new(label).selected(playing)).clicked() {
                                if playing {
                                    self.release_audition(&AuditionOwner::Journey);
                                } else {
                                    self.audition_journey(ui.ctx(), selected);
                                }
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.add(Keycap::new("Sluiten")).clicked() {
                                        self.close_tutorial_selector();
                                    }
                                },
                            );
                        },
                    );
                });
            });
        if modal.should_close() {
            self.close_tutorial_selector();
        }
    }
}

fn paint_bead(p: &egui::Painter, c: egui::Pos2, active: bool, basis: bool, depth: bool) {
    p.circle_filled(c + vec2(1.5, 2.5), 12., WARM_TEMPLE_OBSIDIAN);
    if active {
        for (r, alpha) in [(19., 0.055), (16., 0.11), (14., 0.28)] {
            p.circle_filled(c, r, NEON.gamma_multiply(alpha));
        }
        p.circle_stroke(c, 13., Stroke::new(1.7, NEON));
    }
    let bead = Rect::from_center_size(c, vec2(22., 22.));
    for (upper, done) in [(true, depth), (false, basis)] {
        let half = if upper {
            Rect::from_min_max(bead.min, pos2(bead.right(), c.y))
        } else {
            Rect::from_min_max(pos2(bead.left(), c.y), bead.max)
        };
        let p = p.with_clip_rect(half);
        let metal = if done {
            GOLD
        } else {
            BRONZE.gamma_multiply(0.62)
        };
        p.circle_filled(c, 10.5, metal.gamma_multiply(0.58));
        for n in 0..7 {
            let f = n as f32 / 7.;
            p.circle_filled(
                c - vec2(3. * f, 4. * f),
                10. - 6. * f,
                metal.gamma_multiply(0.76 + 0.24 * f),
            );
        }
    }
    p.circle_stroke(c, 10.5, Stroke::new(0.75, BRONZE.lerp_to_gamma(GOLD, 0.35)));
    p.circle_filled(c - vec2(3.0, 4.0), 1.7, polarity(0.5));
    if active {
        for dx in [-3., 3.] {
            p.circle_filled(c + vec2(dx, 13.), 1.3, polarity(0.5));
        }
    }
}

fn paint_harmonics(p: &egui::Painter, rect: Rect, key: JourneyKey, active: bool) {
    p.rect_filled(rect, 6., WARM_TEMPLE_OBSIDIAN);
    recessed_bevel(p, rect, 6.);
    let r = rect.shrink2(vec2(8., 6.));
    let ink = if active { NEON } else { BRONZE };
    let count = if key.level == JourneyLevel::Basis {
        2
    } else {
        4
    };
    for line in (0..count).rev() {
        let points = (0..=120)
            .map(|i| {
                let t = i as f32 / 120.;
                let phase = t * std::f32::consts::TAU;
                let freq = key.bead.number() as f32 + 1.;
                let envelope = (phase * 0.5).sin().max(0.).powf(0.8);
                let wave = (phase * freq + line as f32 * 0.34).sin()
                    + 0.26 * (phase * (freq + 1.) * 2.).sin();
                pos2(
                    r.left() + t * r.width(),
                    r.center().y + wave * envelope * r.height() * (0.30 - line as f32 * 0.035),
                )
            })
            .collect::<Vec<_>>();
        let tint = if line == 0 {
            ink.lerp_to_gamma(polarity(0.5), 0.38)
        } else {
            ink.gamma_multiply(0.35)
        };
        p.add(Shape::line(
            points,
            Stroke::new(if line == 0 { 1.6 } else { 0.85 }, tint),
        ));
    }
}

impl crate::preferences::TutorialCheckpoint {
    pub(crate) fn from_legacy_step(
        project_dir: std::path::PathBuf,
        journey_key: JourneyKey,
        index: usize,
    ) -> Self {
        // The original seven lessons used positional checkpoints. Keep only the
        // steps whose action still has a counterpart in the same journey.
        let legacy: &[Option<&str>] = match journey_key.bead {
            JourneyId::Aarde => &[None, None, Some("bass-balance"), None],
            JourneyId::Water => &[
                None,
                Some("pure-third"),
                Some("living-phrase"),
                Some("falling-note"),
            ],
            JourneyId::Vuur => &[Some("downbeat"), Some("hold-release"), None, None],
            JourneyId::Lucht => &[None, Some("behind-shoulder"), Some("forest-room"), None],
            JourneyId::Stem => &[None, Some("voice-take"), None, None],
            JourneyId::Licht => &[None, None, Some("star-glide"), None, None],
            JourneyId::Stilte => &[Some("one-tone"), Some("moment-a"), None, None, None],
        };
        let completed_steps = legacy
            .iter()
            .take(index)
            .flatten()
            .map(|id| (*id).into())
            .collect::<Vec<_>>();
        let step_id = legacy
            .get(index..)
            .and_then(|remaining| remaining.iter().flatten().next().copied())
            .or_else(|| {
                notes(journey_key)
                    .steps
                    .iter()
                    .find(|step| !completed_steps.iter().any(|id| id == step.step_id))
                    .map(|step| step.step_id)
            })
            .unwrap_or("reflection");
        Self {
            project_dir,
            journey_key,
            step_id: step_id.into(),
            completed_steps,
        }
    }
}

const COMPLETED_STEP: &str = "completed";

pub(crate) fn checkpoint_step_id(key: JourneyKey, index: usize) -> &'static str {
    step_at(key, index).step_id
}

pub(super) fn checkpoint_index(
    cp: &crate::preferences::TutorialCheckpoint,
    project: &Project,
) -> Option<usize> {
    let key = cp.journey_key;
    if project.journey_key != Some(key) || cp.step_id == COMPLETED_STEP {
        return None;
    }
    let steps = notes(key).steps;
    let index = (0..=steps.len())
        .find(|&index| checkpoint_step_id(key, index) == cp.step_id)
        .unwrap_or_else(|| {
            steps
                .iter()
                .position(|step| !cp.completed_steps.iter().any(|id| id == step.step_id))
                .unwrap_or(steps.len())
        });
    steps
        .get(index)
        .is_none_or(|step| router::project_supports_step(project, *step))
        .then_some(index)
}

fn render_journey_preview(key: PreviewKey, cancel: &AtomicBool) -> Result<Arc<[Frame]>, String> {
    let mut project = build_journey_key(key.journey, JourneyEdition::Finished)?;
    project.listen_mode = key.mode;
    let mut engine = Engine::prepare(&project, Path::new("."), None)?;
    let rate = SAMPLE_RATE as usize;
    let len = (engine.duration() as usize).clamp(12 * rate, 16 * rate);
    let mut pcm = vec![[0.; 2]; len];
    for block in pcm.chunks_mut(1024) {
        if cancel.load(Ordering::Acquire) {
            return Err("Luisteren gestopt.".into());
        }
        engine.render(block);
    }
    let fade = rate / 3;
    for (i, frame) in pcm[len - fade..].iter_mut().enumerate() {
        let gain = 0.5 + 0.5 * (std::f32::consts::PI * i as f32 / (fade - 1) as f32).cos();
        *frame = frame.map(|sample| sample * gain);
    }
    Ok(pcm.into())
}

impl Studio {
    fn tick_tutorial_confirmation(&mut self, ctx: &Context) {
        self.tutorial_orbit_tick();
        if let Some(at) = self.tutorial.run.as_ref().and_then(|run| run.confirmed) {
            let left = GOLD_HOLD.saturating_sub(at.elapsed());
            if left.is_zero() {
                self.next_tutorial_step();
            } else {
                ctx.request_repaint_after(left);
            }
        }
    }

    pub(super) fn tutorial_coach(&mut self, ui: &mut Ui) {
        if self.tutorial.completed_key.is_some() {
            self.tutorial_completion_bar(ui);
            return;
        }
        self.tick_tutorial_confirmation(ui.ctx());
        let Some(run) = &self.tutorial.run else {
            return;
        };
        let (id, index, confirmed, exploring, show_hint) = (
            run.key,
            run.step,
            run.confirmed.is_some(),
            run.exploring,
            run.show_hint,
        );
        let step = step_at(id, index);
        let question = step.check == StepGoal::Reflection;
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), COACH_HEIGHT), Sense::hover());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0., COOL_STUDIO_STEEL);
        paint_brushed_surface(ui, rect, 1., 0.58, false);
        p.line_segment(
            [
                rect.left_bottom() - vec2(0., 1.),
                rect.right_bottom() - vec2(0., 1.),
            ],
            Stroke::new(
                1.,
                if confirmed {
                    GOLD
                } else {
                    BRONZE.gamma_multiply(0.65)
                },
            ),
        );
        let color = if confirmed { GOLD } else { NEON_BRIGHT };
        let spine = rect.left() + 13.;
        p.line_segment(
            [
                pos2(spine, rect.top() + 9.),
                pos2(spine, rect.bottom() - 8.),
            ],
            Stroke::new(0.9, BRONZE.gamma_multiply(0.62)),
        );
        p.circle_filled(pos2(spine, rect.center().y), 6., color.gamma_multiply(0.18));
        p.circle_filled(pos2(spine, rect.center().y), 2.8, color);
        let x = rect.left() + 27.;
        let compact = rect.width() < 730.;
        let title = if question {
            format!(
                "Reis {} · {}  /  Open vraag",
                id.slug().to_uppercase(),
                id.bead.name_nl()
            )
        } else {
            format!(
                "Reis {} · {}  /  Stap {} van {}",
                id.slug().to_uppercase(),
                if compact {
                    id.bead.name_nl()
                } else {
                    notes(id).character
                },
                index + 1,
                notes(id).steps.len()
            )
        };
        let description = if confirmed {
            step.gold_confirm_nl
        } else {
            step.instruction_nl
        };
        let mut next = false;
        if question {
            // Reserve the first line for the musician's entire question, even with the agent open.
            let question_x = if compact { x } else { x + 164. };
            if !compact {
                p.text(
                    pos2(x, rect.top() + 12.),
                    Align2::LEFT_CENTER,
                    title,
                    FontId::proportional(12.),
                    GOLD,
                );
            }
            p.text(
                pos2(question_x, rect.top() + 12.),
                Align2::LEFT_CENTER,
                description,
                FontId::proportional(if compact { 13. } else { 15. }),
                BONE,
            );
            let area = Rect::from_min_max(
                pos2(x, rect.top() + 24.),
                pos2(rect.right() - 9., rect.bottom() - 3.),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(area)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    let open_proof = self.pending_change.is_some();
                    if open_proof {
                        self.finish_journey_button(ui);
                    }
                    if ui
                        .add(
                            Keycap::new(if exploring {
                                "Terug naar vraag"
                            } else {
                                "Ik probeer iets"
                            })
                            .small(),
                        )
                        .clicked()
                    {
                        if let Some(run) = &mut self.tutorial.run {
                            run.exploring = !exploring;
                        }
                        if !exploring && self.agent_drawer_visible() {
                            self.close_agent_nada(ui.ctx());
                        }
                        if !exploring {
                            self.reflect_with_music(true);
                        }
                    }
                    if ui
                        .add(Keycap::new("Praat met Agent Nada").small())
                        .clicked()
                    {
                        self.tutorial_ask(ui.ctx(), false);
                    }
                    if !open_proof {
                        self.finish_journey_button(ui);
                    }
                },
            );
        } else {
            let text_area = Rect::from_min_max(
                pos2(x, rect.top() + 24.),
                rect.right_bottom() - vec2(10., 0.),
            );
            let text = p.with_clip_rect(text_area);
            p.text(
                pos2(x, rect.top() + 14.),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(12.),
                if confirmed { GOLD } else { MUTED },
            );
            text.text(
                pos2(x, rect.top() + 35.),
                Align2::LEFT_CENTER,
                description,
                FontId::proportional(if compact { 14. } else { 16. }),
                if confirmed { GOLD } else { BONE },
            );
            text.text(
                pos2(x, rect.top() + 53.),
                Align2::LEFT_CENTER,
                if show_hint {
                    step.hint_nl
                } else {
                    step.where_it_goes_nl
                },
                FontId::proportional(11.5),
                if show_hint {
                    GOLD.lerp_to_gamma(BRONZE, 0.28)
                } else {
                    MUTED
                },
            );
            let body = ui.interact(
                text_area,
                ui.scope_id().with("journey_instruction"),
                if confirmed {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            next = body.clicked() && confirmed;
            let area = Rect::from_min_max(
                pos2(x + 170., rect.top() + 3.),
                pos2(rect.right() - 10., rect.top() + 25.),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(area)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                |ui| {
                    if ui
                        .add(Keycap::new(if confirmed { "Verder" } else { "Sla over" }).small())
                        .clicked()
                    {
                        next = true;
                    }
                    let hint = ui.add(Keycap::selectable(show_hint, "Hint").small().accent(GOLD));
                    if hint.has_focus() {
                        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Space));
                    }
                    if hint.clicked()
                        && let Some(run) = &mut self.tutorial.run
                    {
                        run.show_hint = !show_hint;
                        run.scroll_requested = true;
                        hint.request_focus();
                        ui.ctx().request_repaint();
                    }
                    self.tutorial_sound_pad(ui);
                    if step.check == StepGoal::Voice
                        && ui
                            .add(Keycap::new("Gebruik voorbeeldstem").small())
                            .clicked()
                    {
                        self.tutorial_example_voice();
                    }
                    if step.check == StepGoal::Voice {
                        self.voice_mic_button(
                            ui,
                            crate::voice_mic::VoiceTarget::GuideStem,
                            "Zing je zin",
                            "Stem opnemen",
                            "Zing één frase om haar met de fluit in PROEF te horen.",
                        );
                    }
                    if (step.check == StepGoal::Agent || step.check == StepGoal::ProofChoice)
                        && self.pending_change.is_none()
                        && {
                            let caption = if self.agent_nada.busy() {
                                "Stop en maak de proef hier"
                            } else {
                                "Vraag een proef"
                            };
                            let ask = ui.add(Keycap::new(caption).small());
                            spotlight(ui, SpotlightTarget::RequestProof, ask.rect);
                            ask.clicked()
                        }
                    {
                        if self.agent_nada.busy() {
                            self.tutorial_local_proof();
                        } else {
                            self.tutorial_ask(ui.ctx(), true);
                        }
                    }
                },
            );
        }
        if next {
            self.next_tutorial_step();
        }
    }

    pub(super) fn tutorial_stillness_cue(&mut self, ctx: &Context) {
        if self.journey_sound.closing_line.is_some()
            && self.tutorial_goal() == Some(StepGoal::FirstEcho)
        {
            let p = ctx.layer_painter(LayerId::new(
                egui::Order::Foreground,
                Id::unique("journey_whisper"),
            ));
            p.text(
                ctx.content_rect().center(),
                Align2::CENTER_CENTER,
                self.journey_sound.closing_line.unwrap_or_default(),
                FontId::proportional(22.),
                polarity(0.5),
            );
            // Leaving stillness reveals the open question in the coach strip.
            return;
        }
        self.tick_tutorial_confirmation(ctx);
        match self.tutorial_goal() {
            Some(StepGoal::FirstEcho) => {
                egui::Area::new(Id::unique("journey_final_contact"))
                    .anchor(Align2::CENTER_CENTER, egui::Vec2::ZERO)
                    .show(ctx, |ui| self.tutorial_sound_pad(ui));
            }
            Some(StepGoal::Shesha | StepGoal::Reflection) => {
                let cue = if self.tutorial_goal() == Some(StepGoal::Shesha) {
                    "Vang het restant (R)"
                } else {
                    "Tab · Neem je laatste toon mee naar de open vraag."
                };
                let p = ctx.layer_painter(LayerId::new(
                    egui::Order::Foreground,
                    Id::unique("journey_whisper"),
                ));
                p.text(
                    ctx.content_rect().center_top() + vec2(0., 15.),
                    Align2::CENTER_TOP,
                    cue,
                    FontId::proportional(13.),
                    GOLD.gamma_multiply(0.85),
                );
            }
            _ => {}
        }
    }

    pub(super) fn tutorial_paint_spotlight(&self, ctx: &Context) {
        let Some(run) = &self.tutorial.run else {
            return;
        };
        let step = step_at(run.key, run.step);
        if self.tutorial.selector_open || self.stillness || step.check == StepGoal::Reflection {
            return;
        }
        let age = run.last_activity.elapsed();
        let opacity = if run.key.level == JourneyLevel::Diepte && !run.show_hint {
            let delay = Duration::from_secs(5);
            if age < delay {
                ctx.request_repaint_after(delay - age);
                return;
            }
            let fade = ((age - delay).as_secs_f32() / 0.4).min(1.);
            if fade < 1. {
                ctx.request_repaint();
            }
            fade
        } else {
            1.
        };
        let target = self.tutorial_route(ctx, step);
        let Some((_, rect, layer)) = ctx
            .data(|d| d.get_temp::<(u64, Rect, LayerId)>(spot_id(target)))
            .filter(|(p, _, _)| *p == ctx.cumulative_pass_nr())
        else {
            return;
        };
        let p = ctx.layer_painter(layer);
        for (extent, width, alpha) in [(4., 2., 0.09), (2.5, 1.5, 0.22), (1., 1., 0.91)] {
            p.rect_stroke(
                rect.expand(extent),
                5. + extent,
                Stroke::new(width, GOLD.gamma_multiply(alpha * opacity)),
                StrokeKind::Outside,
            );
        }
    }
}

pub(crate) fn track_strip(ui: &Ui, name: &str, rect: Rect) {
    if ui
        .ctx()
        .data(|d| d.get_temp::<String>(Id::unique("journey_track")).as_deref() == Some(name))
    {
        spotlight(ui, SpotlightTarget::TrackStrip, rect);
        let requested = ui
            .ctx()
            .data(|d| d.get_temp::<String>(Id::unique("journey_scroll_track")));
        if requested.as_deref() == Some(name) {
            if !ui.clip_rect().contains_rect(rect) {
                ui.scroll_to_rect(rect, Some(egui::Align::Center));
            }
            ui.ctx()
                .data_mut(|d| d.remove::<String>(Id::unique("journey_scroll_track")));
        }
    }
}

pub(crate) fn keycap_spot(ui: &Ui, label: &str, rect: Rect) {
    use SpotlightTarget::*;
    let target = match label {
        "Sluiten" | "Sluiten (Esc)" | "Sluit module" | "Annuleren" | "Cancel" => CloseModal,
        "Klanken" => Library,
        "Bibliotheek" => LibraryTab,
        "Op spoor" => LibraryApply,
        "Houd vast" => Hold,
        "Bewaar spel" => KeyCapture,
        "Verwerp" => ProofChoice,
        "Behoud" => ProofKeep,
        "Voor" => ProofBefore,
        "Na" => ProofAfter,
        "Open plek in het bos" => Forest,
        "Samen naar één toon" => Unison,
        "Op één adem omlaag" => Fall,
        "Nieuw leeg canvas" => NewCanvas,
        _ => return,
    };
    spotlight(ui, target, rect);
}

fn spot_id(target: SpotlightTarget) -> Id {
    Id::unique(("journey_spotlight", target))
}

pub(super) fn register_targets(ctx: &Context, active: bool) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("journey_guide_active"), active));
}

/// A registration follows the actual widget's layer and clip, including scrolled modal content.
pub(super) fn spotlight(ui: &Ui, target: SpotlightTarget, rect: Rect) {
    if !ui.ctx().data(|d| {
        d.get_temp::<bool>(Id::unique("journey_guide_active"))
            .unwrap_or_default()
    }) {
        return;
    }
    if !ui.is_enabled() {
        return;
    }
    if ui.ctx().data(|d| {
        d.get_temp::<(SpotlightTarget, String)>(scroll_id())
            .is_some_and(|(t, name)| {
                t == target
                    && (name.is_empty()
                        || name == "@voice"
                        || d.get_temp::<String>(Id::unique("journey_selection"))
                            .as_ref()
                            == Some(&name))
            })
    }) && ui.is_visible()
    {
        if !ui.clip_rect().contains_rect(rect) {
            ui.scroll_to_rect(rect, Some(egui::Align::Center));
        }
        ui.ctx()
            .data_mut(|d| d.remove::<(SpotlightTarget, String)>(scroll_id()));
    }
    let visible = rect.intersect(ui.clip_rect());
    if !ui.is_visible() || visible.width() < 4. || visible.height() < 4. {
        return;
    }
    if target == SpotlightTarget::CloseModal
        && ui
            .ctx()
            .memory(|m| m.top_modal_layer())
            .is_some_and(|layer| layer != ui.layer_id())
    {
        return;
    }
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx()
        .data_mut(|d| d.insert_temp(spot_id(target), (pass, visible, ui.layer_id())));
}

#[cfg(test)]
pub(crate) mod curriculum_tests {
    use super::*;
    use crate::{preferences::Preferences, test_ui::TestUi};
    use nada_core::journey::build_journey;

    pub(crate) fn journey_fixture(
        ui: &mut TestUi,
        id: impl Into<JourneyKey>,
    ) -> (std::path::PathBuf, Arc<Document>) {
        let dir = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-lesson-agent",
        )
        .unwrap();
        let id = id.into();
        let text = nada_core::journey::build_journey_key(id, JourneyEdition::Starter)
            .unwrap()
            .to_text()
            .unwrap();
        nada_core::new_project_from_text(&dir, &text).unwrap();
        let session = nada_core::Session::open(&dir).unwrap();
        let doc = Arc::new(Document::new(dir.clone(), text, &session));
        ui.studio.loaded(doc.clone(), true, LaunchMode::Journey(id));
        (dir, doc)
    }

    #[test]
    fn each_journey_fits_one_listening_action_per_step() {
        for id in JourneyKey::ALL_14 {
            let n = notes(id);
            assert_eq!(n.steps.len(), 3);
            for step in n.steps {
                assert!(
                    step.instruction_nl.split_whitespace().count() <= 20,
                    "{}",
                    step.instruction_nl
                );
                assert!(!step.gold_confirm_nl.is_empty());
                assert!(!step.gold_confirm_nl.contains('!'));
            }
            assert_eq!(step_at(id, n.steps.len()).instruction_nl, n.question);
        }
    }

    #[test]
    fn finished_listen_caches_exclusive_pcm_and_resumes_at_the_original_position() {
        let mut ui = TestUi::new();
        let base = ui.open_empty_project();
        let mut proposal = base.project.clone();
        proposal.tempo_bpm += 8.;
        ui.studio.play(true);
        ui.studio.stage_master_change(&base, proposal, 4.).unwrap();
        let crate::Command::ListenChange(_, _, listen_generation, _, current) =
            ui.commands.try_iter().last().unwrap()
        else {
            panic!("expected PROEF listen");
        };
        ui.studio.position.beat = 2.25;
        let key = JourneyId::Stilte.into();
        ui.studio.audition_journey(&ui.ctx, key);
        assert!(!current.is_current());
        let pause: Vec<_> = ui.audio.try_iter().collect();
        assert!(
            pause
                .iter()
                .any(|cmd| matches!(cmd, AudioCommand::CancelListen(g) if *g > listen_generation))
        );
        assert!(matches!(pause.last(), Some(AudioCommand::Play(false))));
        assert!(!pause.iter().any(|cmd| matches!(cmd, AudioCommand::Seek(_))));
        // A save can publish a fresh Document while the independent lesson renders.
        ui.studio.doc = Some(Arc::new(base.with_project(base.project.clone())));
        let deadline = Instant::now() + Duration::from_secs(30);
        while ui.studio.tutorial.preview.is_some() {
            ui.studio.poll_journey_preview();
            assert!(Instant::now() < deadline, "rendering the preview timed out");
            std::thread::sleep(Duration::from_millis(2));
        }
        let read_pcm = || {
            ui.audio.try_iter().find_map(|command| match command {
                AudioCommand::AuditionPair(tag, crate::audio::PairAudio::Pcm(pcm)) => {
                    Some((tag, pcm))
                }
                AudioCommand::Engine(..) | AudioCommand::Seek(_) => {
                    panic!("listening moved the project")
                }
                _ => None,
            })
        };
        let (tag, pcm) = read_pcm().expect("PCM preview");
        assert!((12 * SAMPLE_RATE as usize..=16 * SAMPLE_RATE as usize).contains(&pcm.len()));
        assert_eq!(pcm.last(), Some(&[0., 0.]));
        assert!(pcm.iter().flatten().any(|sample| sample.abs() > 0.1));
        assert!(!ui.studio.running);
        ui.studio.journey_preview_finished(tag);
        assert!(ui.studio.running);
        assert_eq!(ui.studio.position.beat, 2.25);
        ui.studio.audition_journey(&ui.ctx, key);
        assert!(
            ui.studio.tutorial.preview.is_none(),
            "cache should play immediately"
        );
        let (next, cached) = read_pcm().expect("cached PCM preview");
        assert!(Arc::ptr_eq(&cached, &pcm));
        ui.studio.journey_preview_finished(tag);
        assert!(
            !ui.studio.running,
            "stale completion stopped the new preview"
        );
        ui.studio.close_tutorial_selector();
        let commands: Vec<_> = ui.audio.try_iter().collect();
        assert!(
            commands
                .iter()
                .any(|c| matches!(c, AudioCommand::CancelPair(tag) if *tag == next))
        );
        assert!(
            commands
                .iter()
                .any(|c| matches!(c, AudioCommand::Audition(None)))
        );
        assert!(matches!(commands.last(), Some(AudioCommand::Play(true))));
    }

    #[test]
    fn journey_cache_keeps_only_six_recent_examples_in_the_current_listening_mode() {
        let mut ui = TestUi::new();
        ui.studio.claim_audition(AuditionOwner::Journey);
        let keys = JourneyKey::ALL_14;
        for (index, journey) in keys.iter().copied().take(8).enumerate() {
            let mode = if index < 7 {
                ListenMode::Koptelefoon
            } else {
                ListenMode::Speakers
            };
            let key = PreviewKey { journey, mode };
            let (send, job) = mpsc::channel();
            send.send(Ok(Arc::from([[0., 0.]]))).unwrap();
            ui.studio.tutorial.preview = Some(Preview {
                key,
                job,
                cancel: Arc::new(AtomicBool::new(false)),
            });
            ui.studio.poll_journey_preview();
            let cache = &ui.studio.tutorial.preview_cache;
            if index == 6 {
                assert_eq!(cache.len(), 6);
                assert_eq!(cache[0].0.journey, keys[1]);
            } else if index == 7 {
                assert_eq!(cache.len(), 1);
                assert_eq!(cache[0].0.mode, ListenMode::Speakers);
            }
        }
    }

    #[test]
    fn skipping_invalidates_in_flight_actions_even_without_transport_or_edits() {
        let mut ui = TestUi::new();
        let doc = ui.open_empty_project();
        ui.studio
            .tutorial_loaded(&doc, LaunchMode::Journey(JourneyId::Stilte.into()));
        let before = ui.studio.tutorial_entry();
        ui.studio.next_tutorial_step();
        ui.studio.next_tutorial_step();
        ui.studio
            .tutorial_confirm_from(before, StepGoal::MomentRecall);
        assert!(ui.studio.tutorial.run.as_ref().unwrap().confirmed.is_none());
        ui.studio
            .tutorial_confirm_from(ui.studio.tutorial_entry(), StepGoal::MomentRecall);
        assert!(ui.studio.tutorial.run.as_ref().unwrap().confirmed.is_some());
    }

    #[test]
    fn stilte_during_the_final_gold_hold_stays_silent_in_the_open_question() {
        let mut ui = TestUi::new();
        let doc = ui.open_empty_project();
        ui.studio
            .tutorial_loaded(&doc, LaunchMode::Journey(JourneyId::Aarde.into()));
        for _ in 1..AARDE.len() {
            ui.studio.next_tutorial_step();
        }
        ui.studio.running = true;
        ui.studio.tutorial_action(StepGoal::DroneReturn);
        let run = ui.studio.tutorial.run.as_mut().unwrap();
        run.confirmed = Some(run.confirmed.unwrap() - GOLD_HOLD);
        ui.studio.panic_silence();
        ui.studio.tick_tutorial_confirmation(&ui.ctx);
        assert_eq!(
            ui.studio.tutorial_instruction(),
            Some(notes(JourneyId::Aarde).question)
        );
        assert!(!ui.studio.running);
        assert!(
            !ui.audio
                .try_iter()
                .any(|command| matches!(command, AudioCommand::Play(true)))
        );
    }

    #[test]
    fn selector_keeps_one_launch_action_and_only_plucks_on_a_stopped_bead_click() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        ui.studio.open_tutorial_selector();
        ui.draw(vec![]);
        let frame = ui.draw(vec![]);
        assert_eq!(crate::test_ui::text_rects(&frame, "Begin reis").len(), 1);
        let water = crate::test_ui::text_rect(&frame, "2 · Water").center();
        ui.draw(vec![egui::Event::PointerMoved(water)]);
        assert!(
            !ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::JourneyGround(_)))
        );
        ui.click(water);
        assert!(
            ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::JourneyGround(JourneyId::Water)))
        );
        let frame = ui.draw(vec![]);
        ui.click(crate::test_ui::text_rect(&frame, "B · Diepte").center());
        assert_eq!(ui.studio.tutorial.selected.unwrap().slug(), "2b");
        assert!(
            !ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::JourneyGround(_)))
        );
        ui.studio.running = true;
        let frame = ui.draw(vec![]);
        ui.click(crate::test_ui::text_rect(&frame, "3 · Vuur").center());
        assert_eq!(ui.studio.tutorial.selected.unwrap().slug(), "3b");
        assert!(
            !ui.audio
                .try_iter()
                .any(|cmd| matches!(cmd, AudioCommand::JourneyGround(_)))
        );
    }

    #[test]
    fn legacy_six_a_without_kantelglas_offers_a_fresh_lesson_without_rewriting_files() {
        let root = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-legacy-licht",
        )
        .unwrap();
        let dir = root.join("old-licht");
        let key = JourneyKey::from(JourneyId::Licht);
        let mut project = build_journey(JourneyId::Licht, JourneyEdition::Starter).unwrap();
        project.journey_key = None;
        project.tracks.remove("kantelglas");
        project.order.retain(|name| name != "kantelglas");
        project.story = Some("Mijn oude lichtreis".into());
        let text = project.to_text().unwrap();
        nada_core::new_project_from_text(&dir, &text).unwrap();
        let json = serde_json::json!({"tutorial_resume":[6,2],"tutorial_project_dir":dir,"latency_ms":21.5}).to_string();
        let settings = root.join("studio.json");
        std::fs::write(&settings, &json).unwrap();
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        ui.studio.prefs = Preferences::load_from(&root);
        assert_eq!(
            ui.studio.prefs.tutorial_checkpoints["6a"].step_id,
            "star-glide"
        );
        ui.studio.open_tutorial_selector();
        ui.studio.tutorial.selected = Some(key);
        let deadline = Instant::now() + Duration::from_secs(8);
        while ui.studio.tutorial.validation.is_some() {
            ui.studio.poll_checkpoints(&ui.ctx);
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert_eq!(ui.studio.resume_step(key), None);
        ui.draw(vec![]);
        let frame = ui.draw_at(vec![], Some(ui.ctx.input(|i| i.time) + 1.));
        crate::test_ui::text_rect(&frame, "Begin reis");
        ui.studio.launch_journey(key);
        assert!(ui.commands.try_iter().any(|command| matches!(command, Command::NewStory(project, LaunchMode::Journey(k), _) if k == key && project.tracks.contains_key("kantelglas"))));
        assert_eq!(std::fs::read_to_string(settings).unwrap(), json);
        assert_eq!(
            std::fs::read_to_string(dir.join(nada_core::PROJECT_FILE)).unwrap(),
            text
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn deleted_or_mismatched_resume_starts_a_fresh_journey() {
        let mut ui = TestUi::new();
        ui.size = vec2(1280., 760.);
        let id = JourneyId::Water;
        let root =
            nada_core::export::create_exclusive_staging_dir(&std::env::temp_dir(), "nada-resume")
                .unwrap();
        let mut worker =
            crate::project_io::Worker::with_project_root(ui.studio.audio.clone(), root.clone());
        let deleted = root.join("deleted");
        let starter = build_journey(id, JourneyEdition::Starter)
            .unwrap()
            .to_text()
            .unwrap();
        nada_core::new_project_from_text(&deleted, &starter).unwrap();
        let key = JourneyKey::from(id);
        ui.studio.prefs.tutorial_checkpoints.insert(
            key.slug().into(),
            crate::preferences::TutorialCheckpoint {
                project_dir: deleted.clone(),
                journey_key: key,
                step_id: checkpoint_step_id(key, 2).into(),
                completed_steps: Vec::new(),
            },
        );
        let validate = |ui: &mut TestUi| {
            ui.studio.open_tutorial_selector();
            let timeout = Instant::now() + Duration::from_secs(8);
            while ui.studio.tutorial.validation.is_some() {
                ui.studio.poll_checkpoints(&ui.ctx);
                assert!(Instant::now() < timeout);
                std::thread::yield_now();
            }
            ui.studio.resume_step(key)
        };
        assert_eq!(validate(&mut ui), Some(2));
        let other = build_journey(JourneyId::Vuur, JourneyEdition::Starter).unwrap();
        std::fs::write(
            deleted.join(nada_core::PROJECT_FILE),
            other.to_text().unwrap(),
        )
        .unwrap();
        assert_eq!(validate(&mut ui), None);
        std::fs::remove_dir_all(&deleted).unwrap();
        assert_eq!(validate(&mut ui), None);
        ui.draw(vec![]);
        let out = ui.draw(vec![]);
        crate::test_ui::text_rect(&out, "Begin reis");
        ui.studio.launch_journey(key);
        let launch = ui
            .commands
            .try_iter()
            .find(|c| matches!(c, Command::NewStory(..)))
            .unwrap();
        worker
            .run(launch, &|e| ui.replies.send(e).unwrap())
            .unwrap();
        ui.studio.poll(&ui.ctx);
        assert_eq!(
            ui.studio.tutorial_context().map(|(id, step, _)| (id, step)),
            Some((key, 0))
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn delayed_agent_mix_analysis_cannot_confirm_the_step_entered_after_asking() {
        let mut ui = TestUi::new();
        let id = JourneyId::Aarde;
        let (root, doc) = journey_fixture(&mut ui, id);
        let mock = crate::agent_nada::mock_worker(&mut ui.studio);
        assert!(
            ui.studio
                .ask_agent_nada(&ui.ctx, "Breng de mix in balans.".into())
        );
        let (request, reply) = mock.try_recv().unwrap();
        for _ in 1..AARDE.len() {
            ui.studio.next_tutorial_step();
        }
        reply
            .send(crate::cloud::Reply::Done(Ok(crate::cloud::Completed::new(
                request.conversation,
                nada_agent::Outcome {
                    answer: "Ik luister naar de balans.".into(),
                    studio_actions: vec![nada_agent::StudioAction {
                        mix_breath: Some(true),
                        ..Default::default()
                    }],
                    pending: None,
                    usage: Default::default(),
                    committed: false,
                },
            ))))
            .unwrap();
        ui.studio.poll(&ui.ctx);
        let job = ui.studio.master_job.as_mut().expect("mix analysis started");
        let (send, receive) = mpsc::channel();
        job.rx = receive;
        let mut proposed = doc.project.clone();
        proposed.tracks.get_mut("warme_bas").unwrap().gain_db -= 3.;
        send.send(Ok((
            Some(proposed.to_text().unwrap()),
            "De bas geeft meer ruimte.".into(),
            None,
        )))
        .unwrap();
        ui.studio.poll(&ui.ctx);
        assert!(ui.studio.pending_change.is_some());
        assert!(ui.studio.tutorial.run.as_ref().unwrap().confirmed.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn delayed_agent_kamerband_proof_cannot_confirm_a_later_step() {
        let mut ui = TestUi::new();
        let (root, _) = journey_fixture(&mut ui, JourneyId::Lucht);
        let mock = crate::agent_nada::mock_worker(&mut ui.studio);
        assert!(
            ui.studio
                .ask_agent_nada(&ui.ctx, "Geef de fluit ruimte in het bos.".into())
        );
        let (request, reply) = mock.try_recv().unwrap();
        ui.studio.next_tutorial_step();
        ui.studio.next_tutorial_step();
        reply
            .send(crate::cloud::Reply::Done(Ok(crate::cloud::Completed::new(
                request.conversation,
                nada_agent::Outcome {
                    answer: "Hoor de slottoon uitwaaieren.".into(),
                    studio_actions: vec![nada_agent::StudioAction {
                        room_band: Some(nada_core::room_band::RoomFeel::Aranyageya.slug().into()),
                        ..Default::default()
                    }],
                    pending: None,
                    usage: Default::default(),
                    committed: false,
                },
            ))))
            .unwrap();
        ui.studio.poll(&ui.ctx);
        assert!(ui.studio.pending_change.is_some());
        assert!(ui.studio.tutorial.run.as_ref().unwrap().confirmed.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stem_agent_step_requires_a_fresh_voice_edit_instead_of_a_tempo_edit() {
        let mut ui = TestUi::new();
        let (root, doc) = journey_fixture(
            &mut ui,
            JourneyKey::new(JourneyId::Stem, JourneyLevel::Diepte),
        );
        ui.studio.next_tutorial_step();
        let mock = crate::agent_nada::mock_worker(&mut ui.studio);
        let mut project = doc.project.clone();
        project.tempo_bpm += 4.;
        ui.studio
            .stage_project_proef(&doc, project.clone(), 0., None, None)
            .unwrap();
        for response in [
            None,
            Some(project.clone()),
            Some({
                let mut revised = project.clone();
                revised.tempo_bpm += 4.;
                revised
            }),
            Some({
                let mut revised = project;
                let voice = router::voice_track(&doc.project).unwrap();
                revised.tracks.get_mut(voice).unwrap().gain_db -= 3.;
                revised
            }),
        ] {
            let voice = router::voice_track(&doc.project).unwrap();
            let expected = response
                .as_ref()
                .is_some_and(|p| p.tracks[voice] != doc.project.tracks[voice]);
            ui.studio.tutorial_ask(&ui.ctx, true);
            let (request, reply) = mock.try_recv().unwrap();
            assert!(request.prompt.contains("PROEF"));
            let pending = response.map(|p| {
                let proposed_text = p.to_text().unwrap();
                Box::new(nada_agent::PendingChange {
                    dir: doc.dir.clone(),
                    original_text: doc.text.clone(),
                    diff: nada_agent::ProjectDiff::between(&doc.text, &proposed_text),
                    proposed_text,
                    generated_files: vec![],
                    wrote_full_project: false,
                })
            });
            reply
                .send(crate::cloud::Reply::Done(Ok(crate::cloud::Completed::new(
                    request.conversation,
                    nada_agent::Outcome {
                        answer: "Geef de slottoon meer ruimte.".into(),
                        studio_actions: vec![],
                        pending,
                        usage: Default::default(),
                        committed: false,
                    },
                ))))
                .unwrap();
            ui.studio.poll(&ui.ctx);
            assert_eq!(
                ui.studio.tutorial.run.as_ref().unwrap().proof_ready,
                expected
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_preferences_and_in_progress_project_resume() {
        let old: Preferences = serde_json::from_str(r#"{"latency_ms":21.5,"tutorial_completed":[true,false,false,false,false,false,false]}"#).unwrap();
        assert_eq!(old.latency_ms, 21.5);
        assert_eq!(
            old.tutorial_completed,
            [true, false, false, false, false, false, false]
        );
        assert_eq!(old.tutorial_depth_completed, [false; 7]);
        assert!(old.tutorial_checkpoints.is_empty());
        let mut ui = TestUi::new();
        let (root, doc) = journey_fixture(&mut ui, JourneyId::Water);
        let key = JourneyKey::from(JourneyId::Water);
        let mut change = doc.project.clone();
        change.story = Some("Mijn eigen verhaal".into());
        ui.studio.prefs.tutorial_checkpoints.insert(
            key.slug().into(),
            crate::preferences::TutorialCheckpoint {
                project_dir: doc.dir.clone(),
                journey_key: key,
                step_id: checkpoint_step_id(key, 2).into(),
                completed_steps: vec![checkpoint_step_id(key, 0).into()],
            },
        );
        let doc = doc.with_project(change);
        ui.studio.tutorial.resume_requested = true;
        ui.studio.tutorial_loaded(&doc, LaunchMode::Normal);
        let run = ui.studio.tutorial.run.as_ref().unwrap();
        assert_eq!((run.key, run.step), (key, 2));
        assert!(run.confirmed.is_none());
        ui.studio.tutorial_loaded(&doc, LaunchMode::Normal);
        assert!(!ui.studio.tutorial_active());
        let cp = ui
            .studio
            .prefs
            .tutorial_checkpoints
            .get_mut(key.slug())
            .unwrap();
        assert_eq!(cp.step_id, checkpoint_step_id(key, 2));
        cp.step_id = "vervallen-stap".into();
        assert_eq!(checkpoint_index(cp, &doc.project), Some(1));
        cp.completed_steps.clear();
        assert_eq!(checkpoint_index(cp, &doc.project), Some(0));
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod integration_tests;
#[cfg(test)]
mod route_tests;
