use std::collections::HashMap;

use serde::Deserialize;

use crate::ViewState;

/// Category of the markers the user places.
pub const CUSTOM_CATEGORY: &str = "custom";

/// Plants and other things that grow back: they have their
/// own toggle, can't be marked found and aren't counted.
pub const RENEWABLE_CATEGORY: &str = "renewable";

/// Everything that respawns: plants, and the scarabs that only refill flasks.
pub const RENEWABLE_CATEGORIES: [&str; 3] =
    [RENEWABLE_CATEGORY, "crimson_scarab", "cerulean_scarab"];

/// The materials group is hidden by default, except for these.
const VISIBLE_MATERIALS: [&str; 7] = [
    "smithing_stone",
    "ancient_smithing_stone",
    "glovewort",
    "ghost_glovewort",
    "great_glovewort",
    "miquellas_lily",
    "trinas_lily",
];

#[derive(Clone, Debug, Deserialize)]
pub struct Category {
    pub id: String,
    pub group: String,
    /// Rough count to compare against, not ground truth.
    pub expected: usize,
    /// How the category's icon looks.
    #[serde(flatten)]
    pub art: Art,
}

/// Category icon: a game image and how it's processed so it reads from a distance.
/// Item pictures shown up close and in the card are left as they are.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Art {
    /// `item/<iconId>`, `map/<name>` or `menu/<name>`.
    pub icon: Option<String>,
    /// Ring colour, `RRGGBB`.
    pub color: Option<String>,
    /// Tinted plate instead of the usual one: edge and centre, `RRGGBB`.
    pub plate: Option<[String; 2]>,
    /// Part of the image to use: top left and bottom right corners as fractions.
    pub crop: Option<[f32; 4]>,
    /// Clip to a circle, or menu icons show their square corners.
    #[serde(default)]
    pub round: bool,
    /// Brightness multiplier.
    pub gain: Option<f32>,
    /// Saturation multiplier.
    pub saturation: Option<f32>,
    /// Opacity multiplier: a thin glow is invisible otherwise.
    pub alpha: Option<f32>,
    /// Don't brighten a dark image, it's meant to stay dark.
    #[serde(default)]
    pub dark: bool,
    /// Ring width as a fraction of the icon.
    pub ring: Option<f32>,
    /// Size multiplier.
    pub size: Option<f32>,
    /// `bone`: keep only the light skull from the art. `full`: the whole image, no plate.
    pub style: Option<String>,
}

#[derive(Deserialize)]
struct File {
    category: Vec<Category>,
}

/// Off until the user turns them on: Martyr Effigies and summoning signs.
const HIDDEN: [&str; 2] = ["martyr_effigy", "summoning_sigil"];

/// Categories from `reference/categories.toml`, plus one for the user's own markers.
/// Names live in the locale files: `category.<id>` and `group.<id>`.
pub struct Categories {
    pub all: Vec<Category>,
    /// Group ids in display order.
    pub groups: Vec<String>,
    by_id: HashMap<String, usize>,
}

impl Categories {
    pub fn builtin() -> Self {
        let file: File = toml::from_str(include_str!("../../../reference/categories.toml"))
            .expect("categories.toml is checked by a test");
        let mut all = file.category;
        let mut groups: Vec<String> = vec![];
        for category in &all {
            if !groups.contains(&category.group) {
                groups.push(category.group.clone());
            }
        }
        groups.push(CUSTOM_CATEGORY.into());
        all.push(Category {
            id: CUSTOM_CATEGORY.into(),
            group: CUSTOM_CATEGORY.into(),
            expected: 0,
            // The game's own player marker, so it reads as "mine".
            art: Art {
                icon: Some("map/memo_27".into()),
                color: Some("f2f2f2".into()),
                ..Default::default()
            },
        });
        let by_id = all
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.clone(), i))
            .collect();
        Self { all, groups, by_id }
    }

    pub fn index(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    /// Filters of a new profile.
    pub fn default_view(&self) -> ViewState {
        ViewState {
            hidden_categories: self
                .all
                .iter()
                .filter(|c| {
                    c.group == "materials" && !VISIBLE_MATERIALS.contains(&c.id.as_str())
                        || HIDDEN.contains(&c.id.as_str())
                })
                .map(|c| c.id.clone())
                .collect(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_file_is_complete() {
        let categories = Categories::builtin();
        assert_eq!(categories.all.len(), 71 + 1);
        assert_eq!(categories.groups.len(), 10 + 1);
        assert_eq!(categories.groups[0], "places");
        assert_eq!(categories.by_id.len(), categories.all.len(), "duplicate id");
        let hidden = categories.default_view().hidden_categories;
        assert_eq!(hidden.len(), 11 - VISIBLE_MATERIALS.len() + HIDDEN.len());
        assert!(hidden.contains("crafting_material"));
    }

    #[test]
    fn every_category_has_an_icon_and_a_color() {
        for category in Categories::builtin().all {
            let art = category.art;
            assert!(art.icon.is_some(), "{}: no icon", category.id);
            for color in art.color.iter().chain(art.plate.iter().flatten()) {
                assert_eq!(color.len(), 6, "{}: {color}", category.id);
                assert!(u32::from_str_radix(color, 16).is_ok(), "{color}");
            }
            assert!(art.color.is_some(), "{}: no color", category.id);
        }
    }
}
