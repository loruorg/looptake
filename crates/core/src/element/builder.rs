//! The cast builder: menus for species, look, archetype, age, era, style, wardrobe and distinctive
//! features, turned into the description of a new character.
//!
//! The menus are data here and nowhere else: `GET /elements/builder` serves them, and the web
//! builder renders what it receives. The description is written in code, so the same choices
//! always give the same text and cost nothing.

/// One choice in a menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub id: &'static str,
    pub label: &'static str,
    /// The words the description uses.
    #[serde(skip)]
    pub words: &'static str,
}

const fn choice(id: &'static str, label: &'static str, words: &'static str) -> Choice {
    Choice { id, label, words }
}

/// One menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Menu {
    pub id: &'static str,
    pub label: &'static str,
    /// The most choices a brief may take from it. One for a single choice.
    pub most: usize,
    pub choices: &'static [Choice],
}

pub const SPECIES: Menu = Menu {
    id: "species",
    label: "Species",
    most: 1,
    choices: &[
        choice("human", "Human", "person"),
        choice("animal", "Animal", "anthropomorphic animal"),
        choice("robot", "Robot", "robot"),
        choice("creature", "Creature", "fantasy creature"),
        choice("alien", "Alien", "alien"),
        choice("mascot", "Mascot", "mascot character"),
    ],
};

pub const LOOKS: Menu = Menu {
    id: "look",
    label: "Look",
    most: 1,
    choices: &[
        choice("feminine", "Feminine", "feminine"),
        choice("masculine", "Masculine", "masculine"),
        choice("androgynous", "Androgynous", "androgynous"),
    ],
};

pub const ARCHETYPES: Menu = Menu {
    id: "archetype",
    label: "Archetype",
    most: 1,
    choices: &[
        choice("hero", "Hero", "a hero with a brave, open stance"),
        choice("mentor", "Mentor", "a calm, wise mentor"),
        choice("rebel", "Rebel", "a rebel with a defiant attitude"),
        choice(
            "trickster",
            "Trickster",
            "a playful trickster with a sly grin",
        ),
        choice("detective", "Detective", "a sharp-eyed detective"),
        choice("scientist", "Scientist", "a curious scientist"),
        choice("athlete", "Athlete", "a fit, confident athlete"),
        choice("chef", "Chef", "a busy, warm chef"),
        choice(
            "presenter",
            "Presenter",
            "a friendly presenter who talks to camera",
        ),
        choice("villain", "Villain", "a charming villain"),
        choice("sidekick", "Sidekick", "a loyal, funny sidekick"),
        choice("mascot", "Mascot", "a cheerful brand mascot"),
    ],
};

pub const AGES: Menu = Menu {
    id: "age",
    label: "Age",
    most: 1,
    choices: &[
        choice("teen", "Teen", "in their late teens"),
        choice("20s", "20s", "in their twenties"),
        choice("30s", "30s", "in their thirties"),
        choice("40s", "40s", "in their forties"),
        choice("50s", "50s", "in their fifties"),
        choice("60s", "60+", "in their sixties or older"),
        choice("ageless", "Ageless", "of no clear age"),
    ],
};

pub const ERAS: Menu = Menu {
    id: "era",
    label: "Era",
    most: 1,
    choices: &[
        choice("today", "Today", "today"),
        choice("near-future", "Near future", "the near future"),
        choice("far-future", "Far future", "the far future"),
        choice("1920s", "1920s", "the 1920s"),
        choice("1940s", "1940s", "the 1940s"),
        choice("1960s", "1960s", "the 1960s"),
        choice("1980s", "1980s", "the 1980s"),
        choice("1990s", "1990s", "the 1990s"),
        choice("victorian", "Victorian", "the Victorian era"),
        choice("medieval", "Medieval", "medieval times"),
        choice("ancient", "Ancient", "the ancient world"),
        choice("fantasy", "Fantasy", "a fantasy world"),
    ],
};

pub const STYLES: Menu = Menu {
    id: "style",
    label: "Style",
    most: 1,
    choices: &[
        choice(
            "photoreal",
            "Photoreal",
            "photoreal studio photography, natural skin texture, real fabric",
        ),
        choice(
            "anime",
            "Anime",
            "clean modern anime style, crisp line art, cel shading",
        ),
        choice(
            "chibi",
            "Chibi",
            "chibi style, two heads tall, big eyes, soft cel shading",
        ),
        choice(
            "3d",
            "3D",
            "3D animated family-film render, soft global light, glossy materials",
        ),
        choice(
            "clay",
            "Clay",
            "claymation, plasticine with visible thumbprints, stop-motion studio light",
        ),
        choice(
            "cartoon",
            "Cartoon",
            "flat 2D cartoon, bold clean outlines, flat colours",
        ),
        choice(
            "comic",
            "Comic",
            "graphic-novel ink, heavy blacks, high contrast",
        ),
    ],
};

pub const WARDROBES: Menu = Menu {
    id: "wardrobe",
    label: "Wardrobe",
    most: 1,
    choices: &[
        choice("casual", "Casual", "casual everyday clothes"),
        choice(
            "streetwear",
            "Streetwear",
            "streetwear: hoodie, sneakers, layers",
        ),
        choice("business", "Business", "a smart business outfit"),
        choice("formal", "Formal", "formal evening wear"),
        choice("uniform", "Uniform", "a work uniform that fits the role"),
        choice("sport", "Sport", "sportswear"),
        choice("workwear", "Workwear", "sturdy workwear"),
        choice("period", "Period", "clothes true to the era"),
        choice("armour", "Armour", "fantasy armour"),
        choice("space", "Space suit", "a sci-fi suit"),
        choice("knit", "Cozy knit", "cozy knitwear"),
    ],
};

pub const FEATURES: Menu = Menu {
    id: "features",
    label: "Distinctive features",
    most: 4,
    choices: &[
        choice("freckles", "Freckles", "freckles"),
        choice("glasses", "Glasses", "glasses"),
        choice("scar", "Scar", "a thin scar through one eyebrow"),
        choice("tattoos", "Tattoos", "visible tattoos"),
        choice("beard", "Beard", "a full beard"),
        choice("stubble", "Stubble", "stubble"),
        choice("piercings", "Piercings", "ear piercings"),
        choice("curly", "Curly hair", "curly hair"),
        choice("long-hair", "Long hair", "long hair"),
        choice("short-hair", "Short hair", "short hair"),
        choice("shaved", "Shaved head", "a shaved head"),
        choice("braids", "Braids", "braids"),
        choice("dyed", "Dyed hair", "brightly dyed hair"),
        choice("two-eyes", "Two eye colours", "eyes of two colours"),
        choice("hat", "Hat", "a hat they never take off"),
        choice("headphones", "Headphones", "headphones round the neck"),
    ],
};

/// Every menu, in the order the builder shows them.
pub const MENUS: [Menu; 8] = [
    SPECIES, LOOKS, ARCHETYPES, AGES, ERAS, STYLES, WARDROBES, FEATURES,
];

/// The most characters in the builder's free text.
pub const MAX_NOTES: usize = 400;

/// Why a brief is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BriefError {
    #[error("`{0}` is not one of its menu's choices: GET /elements/builder lists them.")]
    Choice(&'static str),
    #[error("`features` takes at most 4 choices.")]
    TooManyFeatures,
    #[error("`notes` is at most 400 characters.")]
    Notes,
}

/// What the builder sends: one id per menu (each optional), features, and free text.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RawBrief {
    pub species: Option<String>,
    pub look: Option<String>,
    pub archetype: Option<String>,
    pub age: Option<String>,
    pub era: Option<String>,
    pub style: Option<String>,
    pub wardrobe: Option<String>,
    #[serde(default)]
    pub features: Vec<String>,
    pub notes: Option<String>,
}

/// A checked brief.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brief {
    pub species: Choice,
    pub look: Option<Choice>,
    pub archetype: Option<Choice>,
    pub age: Option<Choice>,
    pub era: Option<Choice>,
    pub style: Choice,
    pub wardrobe: Option<Choice>,
    pub features: Vec<Choice>,
    pub notes: String,
}

fn pick(menu: Menu, raw: Option<&str>, field: &'static str) -> Result<Option<Choice>, BriefError> {
    raw.map(str::trim)
        .filter(|raw| !raw.is_empty())
        .map(|raw| {
            menu.choices
                .iter()
                .copied()
                .find(|choice| choice.id == raw)
                .ok_or(BriefError::Choice(field))
        })
        .transpose()
}

impl Brief {
    /// Check a raw brief. A species defaults to human and a style to photoreal.
    ///
    /// # Errors
    ///
    /// [`BriefError`] naming the field.
    pub fn parse(raw: &RawBrief) -> Result<Self, BriefError> {
        if raw.features.len() > FEATURES.most {
            return Err(BriefError::TooManyFeatures);
        }
        let mut features: Vec<Choice> = Vec::new();
        for id in &raw.features {
            let found =
                pick(FEATURES, Some(id), "features")?.ok_or(BriefError::Choice("features"))?;
            if !features.contains(&found) {
                features.push(found);
            }
        }
        let notes = raw
            .notes
            .as_deref()
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if notes.chars().count() > MAX_NOTES {
            return Err(BriefError::Notes);
        }
        Ok(Self {
            species: pick(SPECIES, raw.species.as_deref(), "species")?
                .unwrap_or(SPECIES.choices[0]),
            look: pick(LOOKS, raw.look.as_deref(), "look")?,
            archetype: pick(ARCHETYPES, raw.archetype.as_deref(), "archetype")?,
            age: pick(AGES, raw.age.as_deref(), "age")?,
            era: pick(ERAS, raw.era.as_deref(), "era")?,
            style: pick(STYLES, raw.style.as_deref(), "style")?.unwrap_or(STYLES.choices[0]),
            wardrobe: pick(WARDROBES, raw.wardrobe.as_deref(), "wardrobe")?,
            features,
            notes,
        })
    }

    /// The noun for the subject: `woman`, `teenage boy`, `robot`.
    fn noun(&self) -> String {
        let teen = self.age.is_some_and(|age| age.id == "teen");
        if self.species.id != "human" {
            return match self.look {
                Some(look) => format!("{} {}", look.words, self.species.words),
                None => self.species.words.to_owned(),
            };
        }
        match (self.look.map(|look| look.id), teen) {
            (Some("feminine"), false) => "woman".to_owned(),
            (Some("feminine"), true) => "teenage girl".to_owned(),
            (Some("masculine"), false) => "man".to_owned(),
            (Some("masculine"), true) => "teenage boy".to_owned(),
            (_, true) => "teenager".to_owned(),
            (Some(_) | None, false) => "person".to_owned(),
        }
    }

    /// The description a prompt receives: who, what kind, when, what they wear, what stands out.
    #[must_use]
    pub fn description(&self) -> String {
        let noun = self.noun();
        let article = if noun.starts_with(['a', 'e', 'i', 'o', 'u']) {
            "An"
        } else {
            "A"
        };
        let mut first = format!("{article} {noun}");
        if let Some(age) = self.age.filter(|age| age.id != "teen") {
            first.push(' ');
            first.push_str(age.words);
        }
        if let Some(archetype) = self.archetype {
            first.push_str(", ");
            first.push_str(archetype.words);
        }
        if let Some(era) = self.era.filter(|era| era.id != "today") {
            first.push_str(", from ");
            first.push_str(era.words);
        }
        first.push('.');
        let mut out = vec![first];
        if let Some(wardrobe) = self.wardrobe {
            out.push(format!("Wears {}.", wardrobe.words));
        }
        if !self.features.is_empty() {
            let words: Vec<&str> = self.features.iter().map(|f| f.words).collect();
            out.push(format!("Distinctive: {}.", words.join(", ")));
        }
        if !self.notes.is_empty() {
            let mut notes = self.notes.clone();
            if !notes.ends_with(['.', '!', '?']) {
                notes.push('.');
            }
            out.push(notes);
        }
        out.push(format!("Style: {}.", self.style.words));
        out.join(" ")
    }

    /// Tags for the new element: the style and the archetype.
    #[must_use]
    pub fn tags(&self) -> Vec<String> {
        let mut tags = vec![self.style.id.to_owned()];
        if let Some(archetype) = self.archetype {
            tags.push(archetype.id.to_owned());
        }
        tags
    }
}

/// The render words of a style id, for a sheet of an element made another way.
#[must_use]
pub fn style_words(id: &str) -> Option<&'static str> {
    STYLES
        .choices
        .iter()
        .find(|choice| choice.id == id)
        .map(|choice| choice.words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brief_becomes_one_description() {
        let brief = Brief::parse(&RawBrief {
            look: Some("masculine".to_owned()),
            archetype: Some("detective".to_owned()),
            age: Some("40s".to_owned()),
            era: Some("1940s".to_owned()),
            style: Some("comic".to_owned()),
            wardrobe: Some("period".to_owned()),
            features: vec!["scar".to_owned(), "stubble".to_owned(), "scar".to_owned()],
            notes: Some("  Grey trench coat,\n fedora ".to_owned()),
            ..RawBrief::default()
        })
        .expect("brief");
        assert_eq!(
            brief.description(),
            "A man in their forties, a sharp-eyed detective, from the 1940s. Wears clothes true \
             to the era. Distinctive: a thin scar through one eyebrow, stubble. Grey trench coat, \
             fedora. Style: graphic-novel ink, heavy blacks, high contrast."
        );
        assert_eq!(brief.tags(), ["comic", "detective"]);
    }

    #[test]
    fn an_empty_brief_is_a_photoreal_person_and_a_bad_choice_is_named() {
        let brief = Brief::parse(&RawBrief::default()).expect("brief");
        assert_eq!(
            brief.description(),
            "A person. Style: photoreal studio photography, natural skin texture, real fabric."
        );
        assert_eq!(
            Brief::parse(&RawBrief {
                era: Some("2200s".to_owned()),
                ..RawBrief::default()
            }),
            Err(BriefError::Choice("era"))
        );
        assert_eq!(
            Brief::parse(&RawBrief {
                features: vec!["freckles".to_owned(); 5],
                ..RawBrief::default()
            }),
            Err(BriefError::TooManyFeatures)
        );
    }

    #[test]
    fn a_non_human_takes_its_species_and_a_teen_is_named_so() {
        let fox = Brief::parse(&RawBrief {
            species: Some("animal".to_owned()),
            style: Some("clay".to_owned()),
            notes: Some("A red fox with a mustard scarf".to_owned()),
            ..RawBrief::default()
        })
        .expect("fox");
        assert!(
            fox.description()
                .starts_with("An anthropomorphic animal. A red fox")
        );
        let teen = Brief::parse(&RawBrief {
            look: Some("feminine".to_owned()),
            age: Some("teen".to_owned()),
            ..RawBrief::default()
        })
        .expect("teen");
        assert!(teen.description().starts_with("A teenage girl."));
    }

    #[test]
    fn every_menu_has_unique_ids_and_serialises_without_its_words() {
        for menu in MENUS {
            let mut ids: Vec<&str> = menu.choices.iter().map(|c| c.id).collect();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), menu.choices.len(), "{}", menu.id);
        }
        let json = serde_json::to_value(STYLES).expect("json");
        assert!(json["choices"][0].get("words").is_none());
        assert_eq!(
            style_words("clay").map(|w| w.starts_with("claymation")),
            Some(true)
        );
    }
}
