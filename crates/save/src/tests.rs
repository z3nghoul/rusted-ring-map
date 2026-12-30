//! Saves here are built from zeros: real ones contain the SteamID.

use super::{
    BlockTable, CHECKSUM, Error, FILES, PROFILES_FILE, SUMMARY, Save,
    slot::{
        BEFORE_FLAGS, BEFORE_PROJECTILES, BEFORE_REGIONS, BEFORE_STEAM_ID, CYCLE, FLAGS_SIZE,
        ITEMS, LISTS_AFTER_FLAGS,
    },
};

const STEAM_ID: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
const SLOT_SIZE: usize = 0x280000;

struct Bytes(Vec<u8>);

impl Bytes {
    fn zeros(&mut self, count: usize) -> &mut Self {
        self.0.resize(self.0.len() + count, 0);
        self
    }
    fn u32(&mut self, value: u32) -> &mut Self {
        self.raw(&value.to_le_bytes())
    }
    fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.0.extend(bytes);
        self
    }
}

/// A slot with every variable-length field non-empty.
fn slot(flags: &[u8]) -> Vec<u8> {
    slot_with(flags, &[0; 3])
}

fn slot_with(flags: &[u8], gathered: &[u8]) -> Vec<u8> {
    slot_in_cycle(flags, gathered, 0)
}

fn slot_in_cycle(flags: &[u8], gathered: &[u8], cycle: u32) -> Vec<u8> {
    let mut b = Bytes(vec![]);
    b.u32(262).zeros(0x1C);
    b.zeros(4).u32(0x0010_0000).zeros(13); // weapon
    b.zeros(4).u32(0x1000_0001).zeros(8); // armor
    b.zeros(4).u32(0x2000_0001); // talisman
    b.zeros((ITEMS - 3) * 8);
    b.zeros(BEFORE_PROJECTILES).u32(3).zeros(3 * 8);
    b.zeros(BEFORE_REGIONS).u32(5).zeros(5 * 4);
    b.zeros(CYCLE).u32(cycle).zeros(BEFORE_FLAGS - CYCLE - 4);
    b.raw(flags).zeros(1);
    for size in 0..LISTS_AFTER_FLAGS {
        if size == 3 {
            b.u32(gathered.len() as u32).raw(gathered);
        } else {
            b.u32(size as u32).zeros(size);
        }
    }
    b.zeros(BEFORE_STEAM_ID).raw(&STEAM_ID);
    b.0.resize(SLOT_SIZE, 0);
    b.0
}

fn save(slots: [Option<(&str, u32, Vec<u8>)>; 2]) -> Vec<u8> {
    let mut list = Bytes(vec![]);
    list.zeros(4)
        .raw(&STEAM_ID)
        .zeros(0x140 + 4)
        .u32(6)
        .zeros(6);
    list.raw(&[slots[0].is_some() as u8, slots[1].is_some() as u8])
        .zeros(8);
    let mut bodies = vec![];
    for slot in slots {
        let start = list.0.len();
        if let Some((name, level, body)) = slot {
            for unit in name.encode_utf16() {
                list.raw(&unit.to_le_bytes());
            }
            list.0.resize(start + 0x22, 0);
            list.u32(level).u32(level * 3600);
            bodies.push(body);
        } else {
            bodies.push(vec![0; 64]);
        }
        list.0.resize(start + SUMMARY, 0);
    }
    list.zeros(8 * SUMMARY);
    bodies.resize(PROFILES_FILE, vec![0; 64]);
    bodies.push(list.0);
    bodies.push(vec![0; 64]);

    let mut out = Bytes(vec![]);
    out.raw(b"BND4").zeros(8).u32(FILES as u32).zeros(0x30);
    let mut start = 0x300;
    for body in &bodies {
        let size = body.len() + CHECKSUM;
        out.zeros(8).raw(&(size as u64).to_le_bytes());
        out.u32(start as u32).zeros(12);
        start += size;
    }
    out.0.resize(0x300, 0);
    for body in &bodies {
        use md5::Digest as _;
        out.raw(&md5::Md5::digest(body)).raw(body);
    }
    out.0
}

fn blocks() -> BlockTable {
    BlockTable::from_json(r#"{"0":0,"71":21,"999999":14000000}"#).unwrap()
}

#[test]
fn reads_characters_and_flags() {
    let mut flags = vec![0; FLAGS_SIZE];
    flags[0] = 0b0100_0000; // flag 1
    flags[21 * 125 + 190 / 8] = 0b0000_0010; // flag 71190
    let data = save([None, Some(("Тест⑳", 47, slot(&flags)))]);
    let save = Save::parse(data).unwrap();
    let c = &save.characters;
    assert_eq!(c.len(), 1);
    assert_eq!(
        (c[0].slot, c[0].name.as_str(), c[0].level, c[0].played),
        (1, "Тест⑳", 47, 47 * 3600)
    );

    let flags = save.flags(1).unwrap();
    let get = |flag| flags.get(&blocks(), flag);
    assert_eq!([0, 1, 2].map(get), [Some(false), Some(true), Some(false)]);
    assert_eq!([71190, 71191].map(get), [Some(true), Some(false)]);
    assert_eq!(get(72190), None, "block not in the table");
    assert_eq!(get(999_999_000), None, "past the end of the area");
    assert!(matches!(save.flags(0), Err(Error::NoCharacter)));
    assert!(matches!(save.flags(200), Err(Error::NoCharacter)));
}

#[test]
fn changes_list_only_flags_that_differ() {
    let mut flags = [vec![0; FLAGS_SIZE], vec![0; FLAGS_SIZE]];
    flags[0][0] = 0b1100_0000; // flags 0 and 1
    flags[1][0] = 0b0100_0000;
    flags[1][21 * 125 + 124] = 1; // flag 71999
    flags[1][500 * 125] = 1; // no such place in the table
    let [old, new] = flags.map(|f| {
        let data = save([Some(("А", 1, slot(&f))), None]);
        Save::parse(data).unwrap().flags(0).unwrap()
    });
    assert_eq!(old.changes(&new, &blocks()), [(0, false), (71999, true)]);
    assert_eq!(new.changes(&new, &blocks()), []);
}

#[test]
fn cycle_is_trusted_only_with_its_flag() {
    let read = |cycle, flag: Option<u32>| {
        let mut flags = vec![0; FLAGS_SIZE];
        if let Some(flag) = flag {
            flags[flag as usize / 8] = 0x80 >> (flag % 8);
        }
        let data = save([Some(("А", 1, slot_in_cycle(&flags, &[0; 3], cycle))), None]);
        Save::parse(data).unwrap().flags(0).unwrap().cycle()
    };
    assert_eq!(read(0, Some(50)), Some(0));
    assert_eq!(read(1, Some(51)), Some(1));
    assert_eq!(read(12, Some(57)), Some(12), "flags stop at NG+7");
    assert_eq!(read(1, Some(50)), None);
    assert_eq!(read(0, None), None);
}

#[test]
fn truncated_file_is_an_error() {
    let data = save([Some(("А", 1, slot(&vec![0; FLAGS_SIZE]))), None]);
    for size in [
        0,
        3,
        4,
        15,
        0x40,
        0x41,
        0x1BF,
        0x300,
        0x310,
        data.len() / 2,
        data.len() - 1,
    ] {
        let result = Save::parse(data[..size].to_vec());
        let expected = if size < 4 { "not an" } else { "truncated" };
        let error = result.err().expect("truncated file").to_string();
        assert!(error.contains(expected), "{size}: {error}");
    }
    assert!(matches!(Save::parse(vec![7; 1000]), Err(Error::NotASave)));
}

#[test]
fn huge_file_is_refused_before_it_is_read() {
    let path = std::env::temp_dir().join(format!("rrm-huge-{}", std::process::id()));
    // No content is written, so this is fast.
    std::fs::File::create(&path)
        .unwrap()
        .set_len(101 << 20)
        .unwrap();
    let result = super::read(&path);
    std::fs::remove_file(&path).unwrap();
    assert!(matches!(result, Err(Error::NotASave)));
}

#[test]
fn damaged_slot_does_not_hide_the_others() {
    let good = || slot(&vec![0; FLAGS_SIZE]);
    let mut data = save([Some(("А", 1, good())), Some(("Б", 2, good()))]);
    data[0x300 + CHECKSUM + 1000] ^= 1;
    let save = Save::parse(data).unwrap();
    assert!(matches!(save.flags(0), Err(Error::Damaged)));
    assert!(save.flags(1).is_ok());
}

#[test]
fn unknown_layout_is_reported_with_its_version() {
    // An extra byte before the SteamID, and a list length past the end of the slot.
    let mut shifted = slot(&vec![0; FLAGS_SIZE]);
    shifted.insert(0x30000, 0);
    shifted.truncate(SLOT_SIZE);
    let mut endless = slot(&vec![0; FLAGS_SIZE]);
    let projectiles = 0x20 + ITEMS * 8 + 13 + 8 + BEFORE_PROJECTILES;
    endless[projectiles..projectiles + 4].fill(0xFF);
    let save = Save::parse(save([Some(("А", 1, shifted)), Some(("Б", 2, endless))])).unwrap();
    assert!(matches!(save.flags(0), Err(Error::UnknownVersion(262))));
    assert!(matches!(save.flags(1), Err(Error::UnknownVersion(262))));
}

#[test]
fn gathered_objects_are_named_like_markers() {
    let mut list = Bytes(b"FOEG\x00\x26\x04\x21".to_vec());
    let object = |b: &mut Bytes, instance: u32, state: u32, model: u32| {
        b.u32(instance << 15 | state).u32(10_000_000 + model);
    };
    list.raw(&[0, 0, 1, 12]).u32(32).u32(2).u32(500);
    object(&mut list, 9000, 1, 99_720);
    object(&mut list, 9001, 3, 99_720); // unknown state
    list.raw(&[10, 36, 42, 60]).u32(24).u32(1).u32(7);
    object(&mut list, 9012, 1, 463_610);
    let endless = list.0.clone();
    list.raw(&[0xFF; 4]).zeros(12);

    let flags = vec![0; FLAGS_SIZE];
    let gathered = |list: &[u8]| -> Vec<String> {
        let data = save([Some(("А", 1, slot_with(&flags, list))), None]);
        let flags = Save::parse(data).unwrap().flags(0).unwrap();
        flags.gathered().iter().cloned().collect()
    };
    assert_eq!(
        gathered(&list.0),
        [
            "m12_01_00_00:AEG099_720_9000",
            "m60_42_36_00:AEG463_610_9012"
        ]
    );
    assert!(gathered(&endless).is_empty(), "the list is cut off");
    assert!(gathered(&[]).is_empty());
}

#[test]
fn place_is_read_only_when_it_is_written() {
    let empty = slot(&vec![0; FLAGS_SIZE]);
    let id = empty.windows(8).position(|w| w == STEAM_ID).unwrap();
    let place = |x: f32, map: [u8; 4]| {
        let mut slot = empty.clone();
        let mut b = Bytes(vec![]);
        for v in [x, 92.5, 80.0] {
            b.raw(&v.to_le_bytes());
        }
        b.raw(&map);
        slot[id - BEFORE_STEAM_ID..][..b.0.len()].copy_from_slice(&b.0);
        let save = Save::parse(save([Some(("А", 1, slot)), None])).unwrap();
        save.flags(0).unwrap().place()
    };
    let church = Some(([60, 42, 36], [-47.0, 92.5, 80.0]));
    assert_eq!(place(-47.0, [0, 36, 42, 60]), church);
    assert_eq!(
        place(0.0, [0; 4]),
        None,
        "the character isn't in the world yet"
    );
    assert_eq!(place(0.0, [0xFF; 4]), None);
    assert_eq!(place(f32::NAN, [0, 36, 42, 60]), None);
}
