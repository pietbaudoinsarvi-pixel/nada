//! Composable musical lenses for Agent Nada.

pub struct MasterProfile {
    pub id: &'static str,
    pub name: &'static str,
    pub region: &'static str,
    pub tagline_nl: &'static str,
    pub skill: &'static str,
}

pub const MAX_ACTIVE_MASTERS: usize = 3;

macro_rules! master {
    ($id:literal, $name:literal, $region:literal, $tagline:literal) => {
        MasterProfile {
            id: $id,
            name: $name,
            region: $region,
            tagline_nl: $tagline,
            skill: include_str!(concat!("../masters/", $id, ".md")),
        }
    };
}

pub const MASTERS: [MasterProfile; 28] = [
    master!(
        "quincy_jones",
        "Quincy Jones",
        "Noord-Amerika",
        "Een tegenmelodie in de adempauze."
    ),
    master!(
        "j_dilla",
        "J Dilla",
        "Noord-Amerika",
        "Hiphop-pocket, late snare en korte stemchops."
    ),
    master!(
        "herbie_hancock",
        "Herbie Hancock",
        "Noord-Amerika",
        "Open jazzvoicings rond één verdwaalde noot."
    ),
    master!(
        "suzanne_ciani",
        "Suzanne Ciani",
        "Noord-Amerika",
        "Pluk en strijkglas bewegen door de kamer."
    ),
    master!(
        "jacob_collier",
        "Jacob Collier",
        "Europa",
        "Harmonische spiegel en fijne koorstemming."
    ),
    master!(
        "brian_eno",
        "Brian Eno",
        "Europa",
        "Ambient uit ongelijke lussen en hun stiltes."
    ),
    master!(
        "bjork",
        "Björk",
        "Europa",
        "Rauwe adem wordt een organisch ensemble."
    ),
    master!(
        "nils_frahm",
        "Nils Frahm",
        "Europa",
        "Vilt, houtcontact en een langzame opbloei."
    ),
    master!(
        "zakir_hussain",
        "Zakir Hussain",
        "Azië",
        "Handtrommels volgen een spreekritme en landen na drie herhalingen."
    ),
    master!(
        "ar_rahman",
        "A.R. Rahman",
        "Azië",
        "Glijdende tonen boven een lage grondtoon en ademende strijkers."
    ),
    master!(
        "ryuichi_sakamoto",
        "Ryuichi Sakamoto",
        "Azië",
        "Stilte tussen boventonen en open akkoorden."
    ),
    master!(
        "haruomi_hosono",
        "Haruomi Hosono",
        "Azië",
        "Speelse kruispuls en een bas die durft te zwijgen."
    ),
    master!(
        "fela_kuti",
        "Fela Kuti",
        "Afrika",
        "Afrobeat, kruisritmes en roepende blazers."
    ),
    master!(
        "toumani_diabate",
        "Toumani Diabaté",
        "Afrika",
        "Kora-duimen, houten tikken en hoge antwoorden."
    ),
    master!(
        "miriam_makeba",
        "Miriam Makeba",
        "Afrika",
        "Een warme kring antwoordt op de voorzanger."
    ),
    master!(
        "mulatu_astatke",
        "Mulatu Astatke",
        "Afrika",
        "Tizita, vibrafoon en een late blazer."
    ),
    master!(
        "hermeto_pascoal",
        "Hermeto Pascoal",
        "Zuid-Amerika",
        "Spraak en keukengeluiden worden contrapunt."
    ),
    master!(
        "astor_piazzolla",
        "Astor Piazzolla",
        "Zuid-Amerika",
        "Tango, 3-3-2 en een samen dichtgeslagen balg."
    ),
    master!(
        "arca",
        "Arca",
        "Zuid-Amerika",
        "Kwetsbare klinker onder schurend metaal."
    ),
    master!(
        "william_barton",
        "William Barton",
        "Oceanië",
        "Een diepe, ononderbroken grondtoon ademt."
    ),
    master!(
        "art_garfunkel",
        "Art Garfunkel",
        "Noord-Amerika",
        "Late tweede stem, hangende kwart en kapellucht."
    ),
    master!(
        "pink_floyd",
        "Pink Floyd",
        "Europa",
        "Zingende buigtonen en een lange horizon."
    ),
    master!(
        "black_sabbath",
        "Black Sabbath",
        "Europa",
        "Doom, tritonus en het plots afgeknepen gat."
    ),
    master!(
        "shpongle",
        "Shpongle",
        "Europa / Oceanië",
        "Psybient, bamboeadem en smeltende overgangen."
    ),
    master!(
        "king_crimson",
        "King Crimson",
        "Europa",
        "Artrock, 6-tegen-7 en uitdovende tape."
    ),
    master!(
        "js_bach",
        "Johann Sebastian Bach",
        "Europa",
        "Zelfstandig contrapunt uit één motief."
    ),
    master!(
        "thievery_corporation",
        "Thievery Corporation",
        "Noord-Amerika",
        "Late dub-bas en donkere tape-echo."
    ),
    master!(
        "infected_mushroom",
        "Infected Mushroom",
        "Azië",
        "Psytrance, Phrygische hook en harde drop."
    ),
];

/// Resolve an exact ID or name before trying a case-insensitive substring.
pub fn find_master(query: &str) -> Option<&'static MasterProfile> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    MASTERS
        .iter()
        .find(|master| master.id == query || master.name.to_lowercase() == query)
        .or_else(|| {
            MASTERS.iter().find(|master| {
                master.id.contains(&query) || master.name.to_lowercase().contains(&query)
            })
        })
}

/// Keep valid canonical IDs in selection order, without duplicates.
pub fn normalize_masters(ids: &[String]) -> Vec<String> {
    let mut masters = Vec::new();
    for master in ids.iter().filter_map(|id| find_master(id)) {
        if !masters.iter().any(|id| id == master.id) {
            masters.push(master.id.to_owned());
            if masters.len() == MAX_ACTIVE_MASTERS {
                break;
            }
        }
    }
    masters
}

pub(crate) const PROMPT_HEADING: &str = "Meester-Lenzen voor deze beurt.";
pub(crate) const NO_MASTERS_PROMPT: &str =
    "Meester-Lenzen voor deze beurt. Geen actieve meesters voor deze beurt.";

pub(crate) fn tool_master_brief(block: &serde_json::Value) -> Option<(&str, &str)> {
    if block["type"] != "tool_result" {
        return None;
    }
    let text = block["content"].as_str()?;
    let (summary, brief) = text.split_once("\n\n")?;
    (summary.starts_with("Studio control queued:") && brief.starts_with(PROMPT_HEADING))
        .then_some((summary, brief))
}

pub fn compose_master_prompt(active_ids: &[String]) -> Option<String> {
    let active = normalize_masters(active_ids);
    if active.is_empty() {
        return None;
    }
    let directive = if active.len() == 1 {
        "Inspecteer het actuele project en behandel muziekvragen door het oor van deze ene meester. Herbouw of transformeer het gevraagde deel uitsluitend vanuit diens muzikale keuzes en Nada Shesha-vakmanschap. Behoud de bedoeling en afspraken van de maker. Gebruik PROEF waar beschikbaar."
    } else {
        "Synthese-regel voor combinaties: inspecteer het actuele project en geef iedere gekozen meester één eigen, aanvullende taak, bijvoorbeeld harmonie en stemvoering, ritme en ruimte, of timbre en arrangement. Kies deze taken op het gehoor en gebruik elke lens. Laat slechts één meester beslissen waar keuzes botsen. Laat de ingrepen op elkaar antwoorden en beluister ze als één voorstel via PROEF. Behoud de bedoeling en afspraken van de maker."
    };
    let mut prompt = format!(
        "{PROMPT_HEADING} Deze selectie vervangt eerdere keuzes voor deze beurt. {directive}"
    );
    for id in active {
        if let Some(master) = find_master(&id) {
            prompt.push_str("\n\n");
            prompt.push_str(master.skill.trim_end());
        }
    }
    Some(prompt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn catalog_has_28_unique_complete_dutch_skills() {
        let mut ids = BTreeSet::new();
        assert_eq!(MASTERS.len(), 28);
        for master in &MASTERS {
            assert!(ids.insert(master.id));
            for field in [
                master.id,
                master.name,
                master.region,
                master.tagline_nl,
                master.skill,
            ] {
                assert!(!field.trim().is_empty());
                assert!(!field.contains('\u{2014}'));
            }
            assert!((25..=45).contains(&master.skill.lines().count()));
            for title in [
                "Hoe deze meester luistert",
                "Concrete vertaling naar Nada Shesha",
                "Wat deze meester weghaalt of beschermt",
            ] {
                assert!(master.skill.contains(title), "{}: {title}", master.id);
            }
        }
    }

    #[test]
    fn resolves_and_composes_up_to_three_distinct_lenses_in_order() {
        assert!(find_master("  ").is_none());
        assert_eq!(find_master(" BJÖRK ").unwrap().id, "bjork");
        assert_eq!(find_master("dilla").unwrap().id, "j_dilla");
        assert_eq!(compose_master_prompt(&[]), None);
        let one = compose_master_prompt(&["Bach".into()]).unwrap();
        assert!(one.contains(find_master("bach").unwrap().skill.trim_end()));
        assert!(!one.contains("Synthese-regel"));

        let names = ["Bach", "js_bach", "mistyped", "J Dilla", "Crimson", "Eno"].map(String::from);
        let active = normalize_masters(&names);
        assert_eq!(active, ["js_bach", "j_dilla", "king_crimson"]);
        let prompt = compose_master_prompt(&names).unwrap();
        assert!(prompt.contains("Synthese-regel voor combinaties"));
        let positions = active
            .iter()
            .map(|id| {
                prompt
                    .find(find_master(id).unwrap().skill.trim_end())
                    .unwrap()
            })
            .collect::<Vec<_>>();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(!prompt.contains("Brian Eno"));
    }
}
