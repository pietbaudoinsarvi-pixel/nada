//! Guided listening in the real studio. Only actions newer than the step's entry count.
use crate::{
    AudioCommand, Command, Document, LaunchMode, MainMode, Studio,
    audition::AuditionOwner,
    theme::{self, *},
};
use eframe::egui::{
    self, Align2, Context, FontId, Id, LayerId, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2,
    vec2,
};
use nada_core::{
    Engine, Project, SAMPLE_RATE,
    journey::{JourneyEdition, JourneyId, build_journey},
};
use std::{
    collections::VecDeque,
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
    Momenten,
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
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StepGoal {
    Play,
    Mixer,
    MixerEdit,
    Klankbalans,
    ReineKlank,
    LevendSpel,
    Ornament,
    Tijdskristal,
    Klanklab,
    Richting,
    Kamerband,
    KlankveldLink,
    Prisma,
    Scanned,
    E8,
    Vormgever,
    Moment,
    Shesha,
    Finish,
    Agent,
    Voice,
    KweekRitme,
    Stillness,
    Ademritme,
    Reflection,
}

#[derive(Clone, Copy)]
pub(super) struct JourneyStep {
    pub instruction_nl: &'static str,
    pub where_it_goes_nl: &'static str,
    pub hint_nl: &'static str,
    pub gold_confirm_nl: &'static str,
    pub target: SpotlightTarget,
    pub check: StepGoal,
}

macro_rules! step {
    ($action:literal, $where:literal, $hint:literal, $confirm:literal, $target:ident, $check:ident) => {
        JourneyStep {
            instruction_nl: $action,
            where_it_goes_nl: $where,
            hint_nl: $hint,
            gold_confirm_nl: $confirm,
            target: SpotlightTarget::$target,
            check: StepGoal::$check,
        }
    };
}

const AARDE: &[JourneyStep] = &[
    step!(
        "Druk op Stuk en luister waar de hartslag onder de bas landt.",
        "De lage C draagt straks je hele mix.",
        "Spatie start het stuk ook.",
        "De hartslag klinkt onder de lage C.",
        Play,
        Play
    ),
    step!(
        "Open de Mixer en volg de adem van de bas.",
        "Elke strook hoort bij één stem in je stuk.",
        "De meters bewegen mee met de klank.",
        "De bas heeft zijn eigen strook.",
        Mixer,
        Mixer
    ),
    step!(
        "Schuif de bas zachter tot de hartslag erdoorheen komt.",
        "De verhouding reist mee naar je eindmix.",
        "Sleep de volumeschuif bij Warme bas.",
        "Je nieuwe balans klinkt in het stuk.",
        MixerFader,
        MixerEdit
    ),
    step!(
        "Open Klankbalans en luister naar het gewicht van de lage tonen.",
        "Je hoort waar de bas ruimte vraagt.",
        "Luister één ronde voordat je verder schuift.",
        "De lage tonen hebben een hoorbaar gewicht.",
        Klankbalans,
        Klankbalans
    ),
];

const WATER: &[JourneyStep] = &[
    step!(
        "Speel de fluitzin en luister hoe ze rond dezelfde toon cirkelt.",
        "De fluit tekent de boog boven het water.",
        "Spatie laat de eerste adem klinken.",
        "De bamboefluit cirkelt rond haar rusttoon.",
        Play,
        Play
    ),
    step!(
        "Kies Reine klank en luister waar de fluit samenvalt met de snaar.",
        "De toonhoogte verandert in de noten van de frase.",
        "Kies de fluitfrase in Noten. Zet Reine klank uit en weer aan voor de vergelijking.",
        "Fluit en snaar vinden dezelfde resonantie.",
        ReineKlank,
        ReineKlank
    ),
    step!(
        "Geef de frase Levend spel en hoor de aanzetten ademen.",
        "De kleine verschuivingen gaan met de fluitlijn mee.",
        "Volg de afstand tussen twee opeenvolgende noten.",
        "De aanzetten ademen ieder op hun eigen tijd.",
        LevendSpel,
        LevendSpel
    ),
    step!(
        "Teken een brede boog en luister naar de laatste dalende adem.",
        "De versiering blijft aan de gekozen noot hangen.",
        "Probeer Brede boog of Op één adem omlaag.",
        "De fluit buigt door haar slottoon.",
        VormLijn,
        Ornament
    ),
];

const VUUR: &[JourneyStep] = &[
    step!(
        "Start het stuk en luister waar gitaar en trom elkaar raken.",
        "Die gezamenlijke landing draagt je ritme.",
        "Tel mee tot gitaar en slagwerk weer samenkomen.",
        "Gitaar en trom landen samen.",
        Play,
        Play
    ),
    step!(
        "Kies Ritme in Kweek en luister naar de gaten tussen slagen.",
        "Je gekozen ritmelijn kan terug naar Studio.",
        "Volg eerst de trom, daarna de rust.",
        "De ritmevarianten laten verschillende gaten vallen.",
        Ritme,
        KweekRitme
    ),
    step!(
        "Speel Tijdskristal in drie tegen vier tegen vijf en hoor de landing.",
        "De stemmen vinden elkaar terug op de eerste slag.",
        "Open Tijdskristal bij de noten van de ritmelijn.",
        "De verschillende pulsaties ontmoeten elkaar weer.",
        Tijdskristal,
        Tijdskristal
    ),
    step!(
        "Open Klanklab en hoor het hout achter de aanslag.",
        "Hier krijgt je ritmelijn haar eigen klanklichaam.",
        "Luister naar de staart van één tik.",
        "Je hoort de aanslag van dichtbij.",
        Klanklab,
        Klanklab
    ),
];

const LUCHT: &[JourneyStep] = &[
    step!(
        "Start de fluit en luister hoe dichtbij je linkeroor ze klinkt.",
        "De fluit blijft je anker in de ruimte.",
        "Met een koptelefoon hoor je de afstand het best.",
        "De fluit ademt links dichtbij.",
        Play,
        Play
    ),
    step!(
        "Zet de snaar achter je schouder en luister naar de afstand.",
        "Deze plaats blijft aan het spoor verbonden.",
        "Kies de snaar in Mixer, open Richting en kies Achter je schouder.",
        "De snaar antwoordt van achter je schouder.",
        RichtingBehind,
        Richting
    ),
    step!(
        "Kies Open plek in het bos en hoor de slottoon uitwaaieren.",
        "Kamerband geeft het hele ensemble dezelfde ruimte.",
        "Luister naar wat blijft hangen na de fluit.",
        "De slottoon klinkt uit tussen de bomen.",
        Kamerband,
        Kamerband
    ),
    step!(
        "Verbind twee stemmen in Klankveld en luister hoe ze elkaar kleuren.",
        "De verbinding blijft deel van je ensemble.",
        "Trek een verbinding van de snaar naar het koor.",
        "Twee stemmen kleuren elkaars klank.",
        Klankveld,
        KlankveldLink
    ),
];

const STEM: &[JourneyStep] = &[
    step!(
        "Speel de zanglijn en luister waar de melodie om adem vraagt.",
        "Die ademplek wordt je ingang om mee te zingen.",
        "Volg de bamboefluit met je eigen adem.",
        "De zanglijn laat ruimte om in te vallen.",
        Play,
        Play
    ),
    step!(
        "Neem een stemzin op en luister naar de korrel in de aanzet.",
        "Je stem of de voorbeeldstem wordt een bewerkbare lijn.",
        "Zing één adem of gebruik de voorbeeldstem.",
        "Je stemzin heeft een plek in de muziek.",
        Voice,
        Voice
    ),
    step!(
        "Buig de zangzin en luister hoe de adem de pauze overbrugt.",
        "De buiging reist met de melodie mee.",
        "Probeer Houd de zin even in of Zing door de pauze heen.",
        "De zanglijn draagt door de pauze.",
        VormLijn,
        Ornament
    ),
    step!(
        "Vraag Agent Nada een proef en luister naar de tweede versie.",
        "De proef laat je samen vergelijken.",
        "Vraag om meer ademruimte aan het einde van de frase.",
        "Je zangzin heeft een antwoord gekregen.",
        AgentNada,
        Agent
    ),
];

const LICHT: &[JourneyStep] = &[
    step!(
        "Start het stuk en luister hoe de grondtoon pas later verschijnt.",
        "De aangehouden snaar maakt plek voor de eerste lage A.",
        "Druk op Stuk of gebruik Spatie.",
        "De snaar laat je wachten op haar grondtoon.",
        Play,
        Play
    ),
    step!(
        "Verander de snaarspanning en luister naar het glanzende randje.",
        "De klank verandert in het snaarspoor.",
        "Open de Vloeibare snaar en beweeg één regelaar.",
        "De snaar heeft een andere glans.",
        Scanned,
        Scanned
    ),
    step!(
        "Verplaats één ster en luister hoe de boventonen verschuiven.",
        "De sterrenkaart verandert de kleur van je snaar.",
        "Open de sterrenkaart bij het instrument.",
        "De boventonen staan in een nieuwe verhouding.",
        Sterrenkaart,
        E8
    ),
    step!(
        "Voeg Klankprisma toe en luister welke toon door het licht breekt.",
        "Het prisma kleurt het geselecteerde spoor.",
        "Kies Klankprisma bij Effect toevoegen, of draai aan het bestaande prisma.",
        "Het prisma laat andere boventonen door.",
        Prisma,
        Prisma
    ),
    step!(
        "Open Klanklab en luister hoe lang de houten tik blijft hangen.",
        "Die korte tik geeft de snaar een voorrand.",
        "Vergelijk de eerste tik met de nagalm.",
        "Het hout tekent de aanzet van je snaar.",
        Klanklab,
        Klanklab
    ),
];

const STILTE: &[JourneyStep] = &[
    step!(
        "Kies Samen naar één toon en hoor zeven stemmen op C landen.",
        "Vormgever brengt de slotnoten naar huis.",
        "Luister vanaf het begin van de laatste frase.",
        "De stemmen vinden dezelfde C.",
        Vormgever,
        Vormgever
    ),
    step!(
        "Wissel tussen Moment A en B en luister naar de langste staart.",
        "Elk Moment bewaart een versie van dit stuk.",
        "Leg beide versies vast voordat je terugschakelt.",
        "De gekozen versie klinkt weer.",
        Momenten,
        Moment
    ),
    step!(
        "Master of exporteer je stuk en luister naar de laatste uitklank.",
        "Je eindmix kan nu de studio uit.",
        "AI Master laat je beide versies vergelijken.",
        "Je eindmix heeft zijn eigen uitklank.",
        AiMaster,
        Finish
    ),
    step!(
        "Open Luisterstilte en druk B om de lengte van je adem te horen.",
        "Je hoort het stuk zonder de mengtafel in beeld.",
        "Tab brengt je naar Luisterstilte. B schakelt Ademritme.",
        "Je ademritme draagt de stilte.",
        Luisterstilte,
        Ademritme
    ),
    step!(
        "Druk R na de slottoon en luister naar wat achterblijft.",
        "Shesha bewaart het klinkende restant.",
        "Laat iets klinken voordat je het restant vangt.",
        "Het restant van je laatste noot klinkt door.",
        Luisterstilte,
        Shesha
    ),
];

struct ListeningNotes {
    character: &'static str,
    tools: &'static str,
    lore: &'static str,
    question: &'static str,
    steps: &'static [JourneyStep],
}

fn notes(id: JourneyId) -> &'static ListeningNotes {
    const JOURNEYS: [ListeningNotes; 7] = [
        ListeningNotes {
            character: "diepe hartslag",
            tools: "Mixer · Klankbalans",
            lore: "Aarde hoort bij Muladhara, waar een lage toon je voeten weer voelbaar maakt.",
            question: "Wat heeft deze grondtoon nog nodig, en wat mag je weglaten?",
            steps: AARDE,
        },
        ListeningNotes {
            character: "fluit op één adem",
            tools: "Reine klank · Levend spel",
            lore: "Water hoort bij Svadhisthana, waar een melodie mag stromen en even mag rusten.",
            question: "Welke noot wil blijven hangen, en welke wil meteen verder?",
            steps: WATER,
        },
        ListeningNotes {
            character: "gloeiend tegenritme",
            tools: "Kweek · Tijdskristal",
            lore: "Vuur hoort bij de derde chakra, Manipura: de plek van wil en warmte.",
            question: "Welke slag kun je weglaten zodat het ritme juist sterker trekt?",
            steps: VUUR,
        },
        ListeningNotes {
            character: "fluit bij je linkeroor",
            tools: "Richting · Kamerband",
            lore: "Lucht hoort bij Anahata, waar je dichtbij hoort wat aan de andere kant antwoordt.",
            question: "Welk geluid wil je dichtbij houden, en welk mag van ver komen?",
            steps: LUCHT,
        },
        ListeningNotes {
            character: "zingende snaren",
            tools: "Stemopname · Agent Nada",
            lore: "Stem hoort bij Vishuddha, waar je eigen klank ruimte krijgt om te spreken.",
            question: "Wat hoor je in je stem dat je beslist niet wilt gladstrijken?",
            steps: STEM,
        },
        ListeningNotes {
            character: "kristallen boventonen",
            tools: "Klankprisma · Sterrenkaart",
            lore: "Licht hoort bij Ajna, waar één heldere boventoon je oor een richting geeft.",
            question: "Wat werd helderder toen je iets weghaalde, en wat mis je nu?",
            steps: LICHT,
        },
        ListeningNotes {
            character: "zeven stemmen naar huis",
            tools: "Vormgever · Momenten · Shesha",
            lore: "Stilte hoort bij Sahasrara, waar de laatste toon rustig uit je handen mag gaan.",
            question: "Hoeveel stilte heeft je laatste noot nodig om echt aan te komen?",
            steps: STILTE,
        },
    ];
    &JOURNEYS[usize::from(id.number() - 1)]
}

fn step_at(id: JourneyId, index: usize) -> JourneyStep {
    let n = notes(id);
    n.steps.get(index).copied().unwrap_or(JourneyStep {
        instruction_nl: n.question,
        where_it_goes_nl: "",
        hint_nl: "Luister nog eens naar je eigen versie.",
        gold_confirm_nl: "",
        target: SpotlightTarget::AgentNada,
        check: StepGoal::Reflection,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StepSnapshot {
    run_id: u64,
    project_epoch: u64,
    entry_seq: u64,
}

#[derive(Clone, Copy)]
struct Evidence {
    stamp: StepSnapshot,
    goal: StepGoal,
}

struct Run {
    id: JourneyId,
    step: usize,
    entry: StepSnapshot,
    confirmed: Option<Instant>,
    exploring: bool,
    show_hint: bool,
}

impl Run {
    fn new(id: JourneyId, step: usize, entry: StepSnapshot) -> Self {
        Self {
            id,
            step: step.min(notes(id).steps.len()),
            entry,
            confirmed: None,
            exploring: false,
            show_hint: false,
        }
    }
}

struct PreparedPreview {
    song: Box<Engine>,
    original: Box<Engine>,
}

struct Preview {
    job: Receiver<Result<PreparedPreview, String>>,
    source: Option<Arc<Document>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

struct ListeningReturn {
    engine: Box<Engine>,
    source: Option<Arc<Document>>,
    beat: f64,
    playing: bool,
    generation: u64,
}

#[derive(Default)]
pub(super) struct Tutorial {
    selected: Option<JourneyId>,
    selector_open: bool,
    resume_requested: bool,
    run: Option<Run>,
    run_id: u64,
    project_epoch: u64,
    seq: u64,
    evidence: VecDeque<Evidence>,
    preview: Option<Preview>,
    listening_return: Option<ListeningReturn>,
}

const GOLD_HOLD: Duration = Duration::from_millis(1800);
pub(super) const COACH_HEIGHT: f32 = 64.;

impl Tutorial {
    fn stamp(&self) -> StepSnapshot {
        StepSnapshot {
            run_id: self.run_id,
            project_epoch: self.project_epoch,
            entry_seq: self.seq,
        }
    }

    fn record(&mut self, goal: StepGoal) {
        if self.run.is_none() {
            return;
        }
        self.seq = self.seq.wrapping_add(1);
        let evidence = Evidence {
            stamp: self.stamp(),
            goal,
        };
        if self.evidence.len() == 32 {
            self.evidence.pop_front();
        }
        self.evidence.push_back(evidence);
        let Some(run) = &mut self.run else { return };
        if run.confirmed.is_none()
            && evidence.stamp.run_id == run.entry.run_id
            && evidence.stamp.project_epoch == run.entry.project_epoch
            && evidence.stamp.entry_seq > run.entry.entry_seq
            && evidence.goal == step_at(run.id, run.step).check
            && evidence.goal != StepGoal::Reflection
        {
            run.confirmed = Some(Instant::now());
        }
    }
}

impl Studio {
    pub(super) fn tutorial_context(&self) -> Option<(JourneyId, usize, &'static str)> {
        let run = self.tutorial.run.as_ref()?;
        Some((run.id, run.step, notes(run.id).question))
    }

    pub(super) fn tutorial_instruction(&self) -> Option<&'static str> {
        let run = self.tutorial.run.as_ref()?;
        Some(step_at(run.id, run.step).instruction_nl)
    }

    pub(super) fn tutorial_reset(&mut self) {
        self.tutorial.run = None;
        self.tutorial.preview = None;
        self.tutorial.selector_open = false;
        self.tutorial.resume_requested = false;
        self.tutorial.listening_return = None;
        self.tutorial.project_epoch = self.tutorial.project_epoch.wrapping_add(1);
        self.tutorial.evidence.clear();
    }

    pub(super) fn tutorial_active(&self) -> bool {
        self.tutorial.run.is_some()
    }
    pub(super) fn tutorial_selector_open(&self) -> bool {
        self.tutorial.selector_open
    }
    pub(super) fn tutorial_entry(&self) -> Option<StepSnapshot> {
        self.tutorial.run.as_ref().map(|run| run.entry)
    }

    /// The gesture belongs to the step visible when the musician began it.
    pub(super) fn tutorial_confirm_from(&mut self, entry: Option<StepSnapshot>, goal: StepGoal) {
        if entry.is_some() && self.tutorial_entry() == entry {
            self.tutorial_action(goal);
        }
    }

    pub(super) fn tutorial_waiting_for_agent(&self, entry: Option<StepSnapshot>) -> bool {
        self.tutorial.run.as_ref().is_some_and(|run| {
            entry == Some(run.entry)
                && run.confirmed.is_none()
                && step_at(run.id, run.step).check == StepGoal::Agent
        })
    }

    pub(super) fn confirm_fresh_agent_proof(
        &mut self,
        entry: Option<StepSnapshot>,
        previous: Option<&str>,
    ) {
        if self.tutorial_waiting_for_agent(entry)
            && let Some(change) = &self.pending_change
            && let Some(doc) = self.doc.as_ref().filter(|doc| doc.dir == change.dir)
            && let Ok(proposed) = Project::parse(&change.proposed_text)
            && proposed != doc.project
            && previous
                .and_then(|text| Project::parse(text).ok())
                .is_none_or(|old| proposed != old)
        {
            self.tutorial_confirm_from(entry, StepGoal::Agent);
        }
    }

    pub(super) fn tutorial_action(&mut self, goal: StepGoal) {
        self.tutorial.record(goal);
    }

    pub(super) fn tutorial_link_label(&self) -> String {
        let underway = self.prefs.tutorial_resume.is_some()
            || self.prefs.tutorial_completed.iter().any(|done| *done);
        if underway && let Some(id) = self.next_journey() {
            format!("Verder met reis {} · {}", id.number(), id.name_nl())
        } else {
            "Leer Nada · 7 reizen".into()
        }
    }

    fn next_journey(&self) -> Option<JourneyId> {
        self.tutorial
            .run
            .as_ref()
            .map(|run| run.id)
            .or_else(|| {
                self.prefs
                    .tutorial_resume
                    .and_then(|(n, _)| JourneyId::from_number(n))
            })
            .or_else(|| {
                JourneyId::ALL
                    .into_iter()
                    .find(|id| !self.prefs.tutorial_completed[usize::from(id.number() - 1)])
            })
    }

    pub(super) fn open_tutorial_selector(&mut self) {
        self.tutorial.selected = self.next_journey();
        self.tutorial.selector_open = true;
    }

    fn close_tutorial_selector(&mut self) {
        self.tutorial.selector_open = false;
        self.tutorial.preview = None;
        self.release_audition(&AuditionOwner::Journey);
    }

    fn resume_step(&self, id: JourneyId) -> Option<usize> {
        if self.prefs.tutorial_resume?.0 != id.number() {
            return None;
        }
        let dir = self.prefs.tutorial_project_dir.as_ref()?;
        let text = std::fs::read_to_string(dir.join(nada_core::PROJECT_FILE)).ok()?;
        let project = Project::parse(&text).ok()?;
        self.saved_journey_step(id, &project)
    }

    fn saved_journey_step(&self, id: JourneyId, project: &Project) -> Option<usize> {
        let (n, i) = self.prefs.tutorial_resume?;
        (n == id.number() && project.story.as_deref() == Some(id.story_nl()))
            .then(|| i.min(notes(id).steps.len()))
    }

    fn save_tutorial_step(&mut self) {
        self.prefs.tutorial_resume = self
            .tutorial
            .run
            .as_ref()
            .map(|run| (run.id.number(), run.step));
        self.send(Command::SavePreferences(self.prefs.clone()));
    }

    fn launch_journey(&mut self, id: JourneyId) {
        if self.obsidian.creating || self.project_replacement.is_some() || self.start_requested {
            return;
        }
        self.close_tutorial_selector();
        if self.resume_step(id).is_some()
            && let Some(dir) = self.prefs.tutorial_project_dir.clone()
        {
            if self.tutorial.run.as_ref().is_none_or(|run| run.id != id) {
                self.tutorial.resume_requested = true;
                self.open_document(dir);
            }
            return;
        }
        match build_journey(id, JourneyEdition::Starter) {
            Ok(project) => self.replace_document(Command::NewStory(
                Box::new(project),
                LaunchMode::Journey(id),
                None,
            )),
            Err(error) => self.error(error),
        }
    }

    pub(super) fn tutorial_loaded(&mut self, doc: &Document, mode: LaunchMode) {
        let resume = self.tutorial.resume_requested
            && self.prefs.tutorial_project_dir.as_ref() == Some(&doc.dir);
        self.tutorial_reset();
        let (id, step) = match mode {
            LaunchMode::Journey(id) => (id, 0),
            _ if resume => {
                let Some(id) = self
                    .prefs
                    .tutorial_resume
                    .and_then(|(n, _)| JourneyId::from_number(n))
                else {
                    return;
                };
                let Some(step) = self.saved_journey_step(id, &doc.project) else {
                    return;
                };
                (id, step)
            }
            _ => return,
        };
        self.main_mode = MainMode::Studio;
        self.stillness = false;
        self.threshold = Default::default();
        self.tutorial.run_id = self.tutorial.run_id.wrapping_add(1);
        self.tutorial.run = Some(Run::new(id, step, self.tutorial.stamp()));
        self.prefs.tutorial_project_dir = Some(doc.dir.clone());
        self.save_tutorial_step();
        if step == notes(id).steps.len() {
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

    fn next_tutorial_step(&mut self) {
        self.tutorial.seq = self.tutorial.seq.wrapping_add(1);
        let stamp = self.tutorial.stamp();
        let Some(run) = &mut self.tutorial.run else {
            return;
        };
        if run.step >= notes(run.id).steps.len() {
            return;
        }
        run.step += 1;
        run.entry = stamp;
        run.confirmed = None;
        run.show_hint = false;
        let reflection = run.step == notes(run.id).steps.len();
        self.save_tutorial_step();
        if reflection {
            self.reflect_with_music(false);
        }
    }

    fn complete_tutorial(&mut self) {
        let Some(run) = self.tutorial.run.take() else {
            return;
        };
        self.prefs.tutorial_completed[usize::from(run.id.number() - 1)] = true;
        self.prefs.tutorial_project_dir = None;
        self.save_tutorial_step();
        self.notice(format!(
            "Reis {} afgerond · {} blijft in je project.",
            run.id.number(),
            run.id.name_nl()
        ));
    }

    fn audition_journey(&mut self, ctx: &Context, id: JourneyId) {
        if self.tutorial.preview.is_some() || self.audition.is(&AuditionOwner::Journey) {
            self.tutorial.preview = None;
            self.release_audition(&AuditionOwner::Journey);
            return;
        }
        if self.is_recording_any() {
            self.notice("Rond je opname af om het eindresultaat te horen.");
            return;
        }
        self.claim_audition(AuditionOwner::Journey);
        let source = self.doc.clone();
        let heard = source.as_ref().and_then(|doc| self.heard_document(doc));
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (send, job) = mpsc::channel();
        let ctx = ctx.clone();
        self.tutorial.preview = Some(Preview {
            job,
            cancel,
            source,
        });
        std::thread::spawn(move || {
            // Both graph allocations happen outside the audio and UI threads. Only
            // the two prepared decks cross into the existing lock-free swap path.
            let prepare = || {
                let project = build_journey(id, JourneyEdition::Finished)?;
                let song = Box::new(Engine::prepare(&project, Path::new("."), None)?);
                if flag.load(Ordering::Acquire) {
                    return Err("Luisteren gestopt.".into());
                }
                let original = match heard {
                    Some(doc) => Engine::with_assets(&doc.project, &doc.assets, None)
                        .or_else(|_| Engine::prepare(&doc.project, &doc.dir, None))?,
                    None => Engine::prepare(&Project::default(), Path::new("."), None)?,
                };
                Ok(PreparedPreview {
                    song,
                    original: Box::new(original),
                })
            };
            let _ = send.send(prepare());
            ctx.request_repaint();
        });
    }

    fn poll_journey_preview(&mut self) {
        let Some(job) = &self.tutorial.preview else {
            return;
        };
        if !self.audition.is(&AuditionOwner::Journey) || !same_document(&job.source, &self.doc) {
            self.tutorial.preview = None;
            self.release_audition(&AuditionOwner::Journey);
            return;
        }
        let result = match job.job.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Het luistervoorbeeld kon niet worden opgebouwd.".into())
            }
        };
        self.tutorial.preview = None;
        match result {
            Ok(prepared) => {
                let duration = Duration::from_secs_f64(
                    prepared.song.duration() as f64 / f64::from(SAMPLE_RATE),
                );
                self.tutorial.listening_return = Some(ListeningReturn {
                    engine: prepared.original,
                    source: self.doc.clone(),
                    beat: self.position.beat,
                    playing: self.running,
                    generation: self.panic_generation,
                });
                self.audio(AudioCommand::Loop(None));
                self.audio(AudioCommand::ListenChange {
                    engine: prepared.song,
                    beat: 0.,
                    generation: self.panic_generation,
                    original_tag: None,
                });
                self.audition.begin(Some(duration));
            }
            Err(error) => {
                self.release_audition(&AuditionOwner::Journey);
                self.error(error);
            }
        }
    }

    pub(super) fn end_journey_preview(&mut self, replacing: bool) {
        self.tutorial.preview = None;
        let Some(previous) = self.tutorial.listening_return.take() else {
            return;
        };
        if replacing {
            return;
        }
        let resume = previous.playing && previous.generation == self.panic_generation;
        self.audio(AudioCommand::Play(false));
        if same_document(&previous.source, &self.doc) {
            self.audio(AudioCommand::Engine(previous.engine, false));
            self.set_loop();
            self.seek(previous.beat);
            self.audio(AudioCommand::Play(resume));
        } else {
            // A disk refresh may have installed a newer mix while the selector was open.
            self.send(Command::RestartAudio);
            self.restore_heard_project();
            self.set_loop();
            if resume {
                let draft = self
                    .pending_change
                    .as_ref()
                    .filter(|_| self.hear_after)
                    .map(|p| p.proposed_text.clone());
                self.send(Command::ListenChange(
                    draft,
                    previous.beat,
                    self.panic_generation,
                    None,
                ));
            }
        }
    }

    pub(super) fn tutorial_selector(&mut self, ctx: &Context) {
        if !self.tutorial.selector_open {
            return;
        }
        self.poll_journey_preview();
        let selected = self.tutorial.selected.unwrap_or(JourneyId::Aarde);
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
                    let left = plate.left() + 22.;
                    let top = plate.top();
                    let p = ui.painter();
                    p.text(
                        pos2(left, top + 18.),
                        Align2::LEFT_TOP,
                        "Leer Nada · 7 reizen",
                        FontId::proportional(27.),
                        BONE,
                    );
                    p.text(
                        pos2(left, top + 51.),
                        Align2::LEFT_TOP,
                        "Zeven liedjes, van één toon tot een hele master.",
                        FontId::proportional(13.5),
                        MUTED,
                    );
                    let compact = width < 720.;
                    let row_x = left + if compact { 38. } else { 72. };
                    let mut hovered = None;
                    for (i, id) in JourneyId::ALL.into_iter().enumerate() {
                        let y = top + 80. + i as f32 * 54.;
                        let row =
                            Rect::from_min_max(pos2(row_x, y), pos2(plate.right() - 20., y + 50.));
                        let response =
                            ui.interact(row, Id::unique(("journey", id.number())), Sense::click());
                        let label = format!("{} · {}", id.number(), id.name_nl());
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, &label)
                        });
                        let active = selected == id;
                        let n = notes(id);
                        let t = theme::paint_tactile_keycap(
                            ui,
                            row,
                            response.id,
                            6.,
                            active,
                            response.hovered(),
                            response.is_pointer_button_down_on(),
                            response.clicked(),
                            NEON,
                        );
                        let p = ui.painter();
                        let x = row.left() + 14.;
                        let labels_y = row.top() + if active { 15. } else { 25. } + t;
                        p.text(
                            pos2(x, labels_y),
                            Align2::LEFT_CENTER,
                            &label,
                            FontId::proportional(if compact { 15. } else { 18. }),
                            if active {
                                BONE
                            } else {
                                BONE.gamma_multiply(0.90)
                            },
                        );
                        let character =
                            format!("{} · {} BPM · {}", id.key(), id.bpm(), n.character);
                        if !compact {
                            p.text(
                                pos2(x + row.width() * 0.22, labels_y),
                                Align2::LEFT_CENTER,
                                &character,
                                FontId::proportional(13.5),
                                BONE,
                            );
                            p.text(
                                pos2(x + row.width() * 0.54, labels_y),
                                Align2::LEFT_CENTER,
                                n.tools,
                                FontId::proportional(13.),
                                MUTED,
                            );
                        } else {
                            p.text(
                                pos2(x + 92., labels_y),
                                Align2::LEFT_CENTER,
                                format!("{} · {} BPM", id.key(), id.bpm()),
                                FontId::proportional(12.),
                                MUTED,
                            );
                        }
                        if active {
                            let detail = Rect::from_min_max(
                                pos2(x, row.top() + 25.),
                                row.max - vec2(12., 2.),
                            );
                            p.with_clip_rect(detail).text(
                                pos2(x, row.top() + 35. + t),
                                Align2::LEFT_CENTER,
                                n.lore,
                                FontId::proportional(12.),
                                BRONZE.lerp_to_gamma(BONE, 0.45),
                            );
                        }
                        let done = self.prefs.tutorial_completed[i];
                        let resume = self.resume_step(id);
                        for j in 0..=n.steps.len() {
                            let color = if done || resume.is_some_and(|s| j < s) {
                                GOLD
                            } else if resume == Some(j) {
                                NEON_BRIGHT
                            } else {
                                BRONZE.gamma_multiply(0.68)
                            };
                            let pos = pos2(
                                row.right() - 15. - (n.steps.len() - j) as f32 * 8.,
                                labels_y,
                            );
                            p.circle_filled(pos, 2.25, color);
                        }
                        if response.hovered() || response.has_focus() {
                            hovered = Some(id);
                        }
                        if response
                            .on_hover_text(format!("{character} · {}", n.tools))
                            .clicked()
                            && !active
                        {
                            self.tutorial.selected = Some(id);
                            self.tutorial.preview = None;
                            self.release_audition(&AuditionOwner::Journey);
                        }
                    }
                    let sounding = hovered.unwrap_or(selected);
                    let spine =
                        Rect::from_min_max(pos2(left, top + 77.), pos2(row_x - 12., top + 457.));
                    paint_string(
                        ui,
                        spine,
                        sounding,
                        &self.prefs.tutorial_completed,
                        self.prefs.reduced_motion,
                    );
                    let rule_y = top + 470.;
                    ui.painter().line_segment(
                        [pos2(left, rule_y), pos2(plate.right() - 20., rule_y)],
                        Stroke::new(1., SOFT_LINE),
                    );
                    let footer = Rect::from_min_max(
                        pos2(left, rule_y + 11.),
                        pos2(plate.right() - 20., plate.bottom() - 10.),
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
                                .add(
                                    Keycap::new(begin)
                                        .primary()
                                        .led(GOLD)
                                        .min_size(vec2(112., 33.)),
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
                            if ui
                                .add(Keycap::new(label).selected(playing).min_size(vec2(0., 33.)))
                                .clicked()
                            {
                                self.audition_journey(ui.ctx(), selected);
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

fn same_document(a: &Option<Arc<Document>>, b: &Option<Arc<Document>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn paint_string(ui: &Ui, spine: Rect, id: JourneyId, completed: &[bool; 7], reduced: bool) {
    let p = ui.painter();
    p.rect_filled(spine, 10., WARM_TEMPLE_OBSIDIAN);
    recessed_bevel(p, spine, 10.);
    let x = spine.center().x;
    let y0 = spine.top() + 9.;
    let length = spine.height() - 18.;
    // A pluck decays to an engraved standing wave; a resting selector needs no timer.
    let key = ui.scope_id().with("last_pluck");
    let time = ui.input(|i| i.time);
    let at = ui.ctx().data_mut(|d| {
        let last = d.get_temp::<(u8, f64)>(key);
        if last.is_none_or(|(n, _)| n != id.number()) {
            d.insert_temp(key, (id.number(), time));
            time
        } else {
            last.map_or(time, |(_, t)| t)
        }
    });
    let age = (time - at).max(0.) as f32;
    let amplitude = if reduced {
        1.
    } else {
        1. + 0.46 * (-2.7 * age).exp() * (age * 17.).sin()
    };
    if !reduced && age < 1.6 {
        ui.ctx().request_repaint_after(Duration::from_millis(32));
    }
    let points: Vec<_> = (0..=140)
        .map(|i| {
            let t = i as f32 / 140.;
            let wave = (t * f32::from(id.number()) * std::f32::consts::PI).sin();
            pos2(x + wave * spine.width() * 0.25 * amplitude, y0 + t * length)
        })
        .collect();
    p.line_segment(
        [pos2(x, y0), pos2(x, y0 + length)],
        Stroke::new(0.6, BRONZE.gamma_multiply(0.34)),
    );
    p.add(Shape::line(
        points.clone(),
        Stroke::new(4.0, BRONZE.gamma_multiply(0.3)),
    ));
    p.add(Shape::line(points, Stroke::new(1.45, GOLD)));
    for y in [y0, y0 + length] {
        let peg = pos2(x, y);
        p.circle_filled(peg + vec2(0.7, 1.), 3.8, WARM_TEMPLE_OBSIDIAN);
        p.circle_filled(peg, 3.2, BRONZE);
        p.line_segment(
            [peg + vec2(-1.6, 1.1), peg + vec2(1.6, -1.1)],
            Stroke::new(0.8, WARM_TEMPLE_OBSIDIAN),
        );
        p.circle_filled(peg + vec2(-1.1, -1.2), 0.7, GOLD);
    }
    for (i, done) in completed.iter().enumerate() {
        let y = spine.top() + 28. + 54. * i as f32;
        let t = (y - y0) / length;
        let center = pos2(
            x + (t * f32::from(id.number()) * std::f32::consts::PI).sin()
                * spine.width()
                * 0.25
                * amplitude,
            y,
        );
        let active = usize::from(id.number()) == i + 1;
        let color = if active {
            NEON
        } else if *done {
            GOLD
        } else {
            BRONZE
        };
        if active {
            for (r, a) in [(12., 0.07), (9., 0.14), (6.5, 0.21)] {
                p.circle_filled(center, r, NEON.gamma_multiply(a));
            }
        }
        p.circle_filled(center + vec2(0.7, 1.3), 4.8, WARM_TEMPLE_OBSIDIAN);
        p.circle_filled(center, 4.0, color);
        p.circle_filled(
            center + vec2(-1.0, -1.2),
            1.25,
            if active { NEON_BRIGHT } else { GOLD },
        );
    }
}

impl Studio {
    fn tick_tutorial_confirmation(&mut self, ctx: &Context) {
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
        self.tick_tutorial_confirmation(ui.ctx());
        let Some(run) = &self.tutorial.run else {
            return;
        };
        let (id, index, confirmed, exploring, show_hint) = (
            run.id,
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
            format!("Reis {} · {}  /  Open vraag", id.number(), id.name_nl())
        } else {
            format!(
                "Reis {} · {}  /  Stap {} van {}",
                id.number(),
                id.name_nl(),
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
                    if ui
                        .add(Keycap::new("Rond reis af").led(GOLD).small())
                        .clicked()
                    {
                        self.complete_tutorial();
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
                        hint.request_focus();
                        ui.ctx().request_repaint();
                    }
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
                    if step.check == StepGoal::Agent
                        && ui.add(Keycap::new("Vraag een proef").small()).clicked()
                    {
                        self.tutorial_ask(ui.ctx(), true);
                    }
                },
            );
        }
        if next {
            self.next_tutorial_step();
        }
    }

    pub(super) fn tutorial_stillness_cue(&mut self, ctx: &Context) {
        self.tick_tutorial_confirmation(ctx);
        let Some(run) = &self.tutorial.run else {
            return;
        };
        if run.id != JourneyId::Stilte {
            return;
        }
        let step = step_at(run.id, run.step);
        let cue = if run.confirmed.is_some() {
            step.gold_confirm_nl
        } else {
            match step.check {
                StepGoal::Ademritme => "B · Volg één ronde van je adem.",
                StepGoal::Shesha => "R · Vang wat er van je laatste noot overblijft.",
                StepGoal::Reflection => "Tab · Neem je laatste toon mee naar de open vraag.",
                _ => return,
            }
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

    pub(super) fn tutorial_paint_spotlight(&self, ctx: &Context) {
        let Some(run) = &self.tutorial.run else {
            return;
        };
        let step = step_at(run.id, run.step);
        if self.tutorial.selector_open
            || self.stillness
            || step.check == StepGoal::Reflection
            || self.shortcuts_open
        {
            return;
        }
        let registered = |target| {
            ctx.data(|d| d.get_temp::<(u64, Rect, LayerId)>(spot_id(target)))
                .filter(|(pass, _, _)| *pass == ctx.cumulative_pass_nr())
        };
        let Some((_, rect, layer)) = std::iter::once(step.target)
            .chain(fallbacks(step.target).iter().copied())
            .find_map(registered)
        else {
            return;
        };
        let p = ctx.layer_painter(layer);
        for (extent, width, alpha) in [(4., 2., 0.09), (2.5, 1.5, 0.22), (1., 1., 0.91)] {
            p.rect_stroke(
                rect.expand(extent),
                5. + extent,
                Stroke::new(width, GOLD.gamma_multiply(alpha)),
                StrokeKind::Outside,
            );
        }
    }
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
    let visible = rect.intersect(ui.clip_rect());
    if !ui.is_visible() || visible.width() < 4. || visible.height() < 4. {
        return;
    }
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx()
        .data_mut(|d| d.insert_temp(spot_id(target), (pass, visible, ui.layer_id())));
}

fn fallbacks(target: SpotlightTarget) -> &'static [SpotlightTarget] {
    use SpotlightTarget::*;
    match target {
        RichtingBehind => &[RichtingPuck, Mixer, Studio],
        RichtingPuck | MixerFader | Klankbalans | Kamerband => &[Mixer, Studio],
        Sterrenkaart | Scanned | Klanklab | AddEffect => &[Rack, Studio],
        Prisma => &[AddEffect, Rack, Studio],
        Tijdskristal => &[Ritme, Kweek],
        Ritme => &[Kweek],
        ReineKlank | LevendSpel | VormLijn => &[Noten, Tijdlijn, Studio],
        Vormgever => &[Tijdlijn, Studio],
        AiMaster => &[ProjectExport, Studio],
        Voice => &[Noten, Studio],
        Klankveld | Mixer | Noten | Rack | Tijdlijn => &[Studio],
        _ => &[],
    }
}

#[cfg(test)]
mod curriculum_tests {
    use super::*;
    use crate::{preferences::Preferences, test_ui::TestUi};

    fn journey_fixture(ui: &mut TestUi, id: JourneyId) -> (std::path::PathBuf, Arc<Document>) {
        let dir = nada_core::export::create_exclusive_staging_dir(
            &std::env::temp_dir(),
            "nada-lesson-agent",
        )
        .unwrap();
        let text = build_journey(id, JourneyEdition::Starter)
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
        for id in JourneyId::ALL {
            let n = notes(id);
            assert!((4..=5).contains(&n.steps.len()));
            for step in n.steps {
                assert!(
                    step.instruction_nl.split_whitespace().count() <= 14,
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
    fn finished_listen_uses_a_live_deck_and_restores_the_original_position() {
        let mut ui = TestUi::new();
        let base = ui.open_empty_project();
        ui.studio.running = true;
        ui.studio.position.beat = 2.25;
        ui.studio.audition_journey(&ui.ctx, JourneyId::Stilte);
        let deadline = Instant::now() + Duration::from_secs(12);
        while ui.studio.tutorial.preview.is_some() {
            ui.studio.poll_journey_preview();
            assert!(
                Instant::now() < deadline,
                "preparing the listening deck timed out"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        let preview = ui
            .audio
            .try_iter()
            .find_map(|command| match command {
                AudioCommand::ListenChange {
                    engine, beat: 0., ..
                } => Some(engine),
                _ => None,
            })
            .expect("prepared full song");
        assert_eq!(preview.track_names().len(), 7);
        assert!(preview.duration() > u64::from(SAMPLE_RATE) * 10);
        ui.studio.close_tutorial_selector();
        let commands: Vec<_> = ui.audio.try_iter().collect();
        assert!(commands.iter().any(|c|matches!(c,AudioCommand::Engine(engine,false) if (engine.tempo_bpm()-base.project.tempo_bpm).abs()<0.01)));
        assert!(
            commands
                .iter()
                .any(|c| matches!(c, AudioCommand::Seek(2.25)))
        );
        assert!(matches!(commands.last(), Some(AudioCommand::Play(true))));
    }

    #[test]
    fn skipping_invalidates_in_flight_actions_even_without_transport_or_edits() {
        let mut ui = TestUi::new();
        let doc = ui.open_empty_project();
        ui.studio
            .tutorial_loaded(&doc, LaunchMode::Journey(JourneyId::Stilte));
        let before = ui.studio.tutorial_entry();
        ui.studio.next_tutorial_step();
        ui.studio.next_tutorial_step();
        ui.studio.tutorial_confirm_from(before, StepGoal::Finish);
        assert!(ui.studio.tutorial.run.as_ref().unwrap().confirmed.is_none());
        ui.studio
            .tutorial_confirm_from(ui.studio.tutorial_entry(), StepGoal::Finish);
        assert!(ui.studio.tutorial.run.as_ref().unwrap().confirmed.is_some());
    }

    #[test]
    fn stilte_during_the_final_gold_hold_stays_silent_in_the_open_question() {
        let mut ui = TestUi::new();
        let doc = ui.open_empty_project();
        ui.studio
            .tutorial_loaded(&doc, LaunchMode::Journey(JourneyId::Aarde));
        for _ in 1..AARDE.len() {
            ui.studio.next_tutorial_step();
        }
        ui.studio.running = true;
        ui.studio.tutorial_action(StepGoal::Klankbalans);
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
        ui.studio.prefs.tutorial_resume = Some((id.number(), 2));
        ui.studio.prefs.tutorial_project_dir = Some(deleted.clone());
        assert_eq!(ui.studio.resume_step(id), Some(2));
        let other = build_journey(JourneyId::Vuur, JourneyEdition::Starter).unwrap();
        std::fs::write(
            deleted.join(nada_core::PROJECT_FILE),
            other.to_text().unwrap(),
        )
        .unwrap();
        assert_eq!(ui.studio.resume_step(id), None);
        std::fs::remove_dir_all(&deleted).unwrap();
        assert_eq!(ui.studio.resume_step(id), None);
        ui.studio.open_tutorial_selector();
        ui.draw(vec![]);
        let out = ui.draw(vec![]);
        crate::test_ui::text_rect(&out, "Begin reis");
        ui.studio.launch_journey(id);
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
            Some((id, 0))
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
    fn stem_agent_step_confirms_a_new_proof_only() {
        let mut ui = TestUi::new();
        let (root, doc) = journey_fixture(&mut ui, JourneyId::Stem);
        for _ in 1..STEM.len() {
            ui.studio.next_tutorial_step();
        }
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
                let mut revised = project;
                revised.tempo_bpm += 4.;
                revised
            }),
        ] {
            let expected = response
                .as_ref()
                .is_some_and(|p| p.tempo_bpm == doc.project.tempo_bpm + 8.);
            ui.studio.tutorial_ask(&ui.ctx, true);
            let (request, reply) = mock.try_recv().unwrap();
            assert!(request.prompt.contains("laatste noot") && request.prompt.contains("PROEF"));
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
                ui.studio.tutorial.run.as_ref().unwrap().confirmed.is_some(),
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
        assert!(old.tutorial_resume.is_none());
        let mut ui = TestUi::new();
        let (root, doc) = journey_fixture(&mut ui, JourneyId::Water);
        ui.studio.prefs.tutorial_resume = Some((2, 2));
        ui.studio.prefs.tutorial_project_dir = Some(doc.dir.clone());
        ui.studio.tutorial.resume_requested = true;
        ui.studio.tutorial_loaded(&doc, LaunchMode::Normal);
        let run = ui.studio.tutorial.run.as_ref().unwrap();
        assert_eq!((run.id, run.step), (JourneyId::Water, 2));
        assert!(run.confirmed.is_none());
        ui.studio.tutorial_loaded(&doc, LaunchMode::Normal);
        assert!(!ui.studio.tutorial_active());
        assert_eq!(ui.studio.prefs.tutorial_resume, Some((2, 2)));
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod integration_tests;
