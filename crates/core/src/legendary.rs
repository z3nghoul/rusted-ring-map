use serde::Deserialize;

#[derive(Deserialize)]
struct File {
    weapon: Vec<String>,
    talisman: Vec<String>,
    magic: Vec<String>,
    spirit_ashes: Vec<String>,
}

/// English names of the legendary items, each list in display order.
pub fn legendary() -> [(&'static str, Vec<String>); 4] {
    let file: File = toml::from_str(include_str!("../../../reference/legendary.toml"))
        .expect("legendary.toml is checked by a test");
    [
        ("weapon", file.weapon),
        ("talisman", file.talisman),
        ("magic", file.magic),
        ("spirit_ashes", file.spirit_ashes),
    ]
}
