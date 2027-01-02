//! Random markers, for benchmarks, tests and running without a `data` folder.

use tracker_core::{Categories, Item, Layer, Marker, MarkerData, Names, map::MAP_SIZE};

/// Layer, region key, region grid side, names.
const LAYERS: [(Layer, &str, usize, &str, &str); 3] = [
    (
        Layer::Surface,
        "surface",
        4,
        "Тестовая область",
        "Test area",
    ),
    (
        Layer::Underground,
        "underground",
        2,
        "Подземная область",
        "Underground area",
    ),
    (Layer::Dlc, "dlc", 3, "Область DLC", "DLC area"),
];

pub fn markers(count: usize, categories: &Categories) -> MarkerData {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut random = move || {
        // xorshift64: the same markers on every run
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    // Categories occur as often as in the game.
    let total: usize = categories.all.iter().map(|c| c.expected).sum();
    let pick = |mut place: usize| {
        categories
            .all
            .iter()
            .find(|c| {
                let here = place < c.expected;
                place = place.saturating_sub(c.expected);
                here
            })
            .map_or("consumable", |c| &c.id)
    };

    let mut markers: Vec<Marker> = vec![];
    for (layer, _, side, ..) in LAYERS {
        for cell in 0..side * side {
            let place = |i: usize| (i as f64 + 0.5) * MAP_SIZE / side as f64;
            markers.push(marker(
                markers.len(),
                "site_of_grace",
                layer,
                [place(cell % side), place(cell / side)],
            ));
        }
    }
    let (mut layer, mut pos) = (Layer::Surface, [0.0; 2]);
    for i in markers.len()..count {
        // Every 50th lies on top of the previous one, to test clicking a stack.
        if i % 50 != 49 {
            layer = match i % 20 {
                0..14 => Layer::Surface,
                14..16 => Layer::Underground,
                _ => Layer::Dlc,
            };
            pos = [random() * MAP_SIZE, random() * MAP_SIZE];
        }
        let category = pick((random() * total as f64) as usize);
        markers.push(marker(i, category, layer, pos));
    }
    let regions = LAYERS
        .iter()
        .flat_map(|&(_, key, side, ru, en)| {
            (1..=side * side).map(move |n| {
                (
                    format!("{key}_{n}"),
                    names(format!("{ru} {n}"), format!("{en} {n}")),
                )
            })
        })
        .collect();
    MarkerData {
        regions,
        markers,
        characters: vec![],
        ..Default::default()
    }
}

fn names(ru: String, en: String) -> Names {
    [("ru".to_string(), ru), ("en".to_string(), en)].into()
}

fn marker(i: usize, category: &str, layer: Layer, [x, y]: [f64; 2]) -> Marker {
    let &(_, region, side, ..) = LAYERS
        .iter()
        .find(|l| l.0 == layer)
        .expect("every layer is listed");
    let cell = |v: f64| (v / MAP_SIZE * side as f64) as usize;
    let items = (i.is_multiple_of(3)).then(|| Item {
        name: names(format!("Тестовый предмет {i}"), format!("Test item {i}")),
        count: 1 + i as u32 % 3,
        ..Default::default()
    });
    Marker {
        id: format!("demo:{i}"),
        category: category.into(),
        name: names(format!("Тестовая метка {i}"), format!("Test marker {i}")),
        layer,
        pos: [x, 0.0, y],
        map: String::new(),
        flag: i.is_multiple_of(2).then_some(i as u32 + 1),
        items: items.into_iter().collect(),
        region: Some(format!("{region}_{}", cell(y) * side + cell(x) + 1)),
        parent: None,
        note: names(
            "Здесь будет подсказка.".into(),
            "A hint will be here.".into(),
        ),
        links: vec![],
        place: None,
        until: None,
        also: vec![],
        picture: None,
        look: None,
        fog: vec![],
    }
}
