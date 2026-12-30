use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use crate::marker::test_marker;

/// A folder per test, removed at the end.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        // Time in the name: process ids repeat, and a previous run's folder holds an old database.
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let name = format!("tracker-core-{}-{now}-{n}", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    fn db(&self) -> PathBuf {
        self.0.join("profiles.db")
    }

    fn backups(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(self.0.join("backups")) else {
            return vec![];
        };
        let mut names: Vec<String> = entries
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The folder comes first so it's dropped last, after the database is closed.
fn setup() -> (Dir, Store, i64, MarkerSet) {
    let dir = Dir::new();
    let mut store = Store::open(&dir.db()).unwrap();
    let profile = store.create_profile(" Основной ", 0xAA5500).unwrap();
    let markers = MarkerSet::new(vec![
        test_marker("a", "", "", Some(7)),
        test_marker("b", "", "", Some(7)),
        test_marker("c", "", "", None),
    ])
    .unwrap();
    (dir, store, profile, markers)
}

fn status(store: &Store, profile: i64, markers: &MarkerSet, id: &str) -> Status {
    let playthrough = store.current_playthrough(profile).unwrap().id;
    store
        .marks(playthrough)
        .unwrap()
        .status(markers.get(id).unwrap())
}

fn note(text: &str) -> Annotation {
    Annotation {
        favorite: true,
        note: text.into(),
    }
}

fn own_marker() -> Marker {
    Marker {
        flag: Some(7),
        ..test_marker("", "Тайник", "", None)
    }
}

#[test]
fn everything_survives_reopen() {
    let (dir, mut store, p, markers) = setup();
    let mut view = ViewState {
        hide_found: true,
        underground: true,
        ..Default::default()
    };
    view.set_layer(Layer::Dlc);
    view.viewpoint().zoom = 2.5;
    view.opened_regions.insert("Лимгрейв".into());
    let save = SaveBinding {
        path: "C:/ER0000.co2".into(),
        slot: 3,
    };
    store.set_view(p, &view).unwrap();
    store.set_setting("theme", "light").unwrap();
    store.set_setting("theme", "dark").unwrap();
    store.bind_save(p, &save, &SaveData::default()).unwrap();
    store.set_found(p, &markers, "c", Some(true)).unwrap();
    store.set_annotation(p, "a", note("тут")).unwrap();
    let own = store.save_custom_marker(p, own_marker()).unwrap();
    drop(store);

    let store = Store::open(&dir.db()).unwrap();
    assert_eq!(store.setting("theme").unwrap().as_deref(), Some("dark"));
    assert_eq!(store.setting("нет").unwrap(), None);
    let profile = store.profile(p).unwrap();
    assert_eq!(
        (profile.name.as_str(), profile.color),
        ("Основной", 0xAA5500)
    );
    assert_eq!((profile.view, profile.save), (view, Some(save)));
    assert_eq!(status(&store, p, &markers, "c"), Status::Manual(true));
    assert_eq!(store.annotations(p).unwrap()["a"], note("тут"));
    let custom = &store.custom_markers(p).unwrap()[0];
    assert_eq!((&custom.id, custom.flag), (&own, None));
    assert!(dir.backups().is_empty(), "no migration, so no copy");
}

#[test]
fn manual_beats_save_and_can_be_reset() {
    let (_dir, mut store, p, markers) = setup();
    assert_eq!(status(&store, p, &markers, "a"), Status::Unknown);
    store.update_save_flags(p, &[(7, true)]).unwrap();
    assert_eq!(status(&store, p, &markers, "a"), Status::Save(true));
    store.set_found(p, &markers, "a", Some(false)).unwrap();
    assert!(!status(&store, p, &markers, "a").found());
    store.update_save_flags(p, &[(7, true)]).unwrap();
    assert_eq!(status(&store, p, &markers, "a"), Status::Manual(false));
    store.set_found(p, &markers, "a", None).unwrap();
    assert_eq!(status(&store, p, &markers, "a"), Status::Save(true));
}

#[test]
fn same_flag_is_marked_and_undone_together() {
    let (_dir, mut store, p, markers) = setup();
    store.set_found(p, &markers, "a", Some(true)).unwrap();
    assert_eq!(status(&store, p, &markers, "b"), Status::Manual(true));
    assert!(store.undo(p).unwrap());
    assert_eq!(status(&store, p, &markers, "a"), Status::Unknown);
    assert_eq!(status(&store, p, &markers, "b"), Status::Unknown);
    assert!(!store.undo(p).unwrap());
    assert!(store.redo(p).unwrap());
    assert_eq!(status(&store, p, &markers, "b"), Status::Manual(true));
    assert!(!store.redo(p).unwrap());
}

#[test]
fn new_edit_clears_redo_and_noop_is_not_recorded() {
    let (_dir, mut store, p, markers) = setup();
    store.set_annotation(p, "a", note("1")).unwrap();
    store.set_annotation(p, "a", note("2")).unwrap();
    store.set_annotation(p, "a", note("2")).unwrap();
    store.undo(p).unwrap();
    assert_eq!(store.annotations(p).unwrap()["a"], note("1"));
    store.set_found(p, &markers, "c", Some(true)).unwrap();
    assert!(!store.redo(p).unwrap());
}

#[test]
fn undo_is_separate_for_each_profile() {
    let (_dir, mut store, p, markers) = setup();
    let other = store.create_profile("Второй", 0).unwrap();
    store.set_found(p, &markers, "c", Some(true)).unwrap();
    assert!(!store.undo(other).unwrap());
    assert_eq!(status(&store, other, &markers, "c"), Status::Unknown);
}

#[test]
fn deleting_custom_marker_is_fully_undoable() {
    let (_dir, mut store, p, markers) = setup();
    let id = store.save_custom_marker(p, own_marker()).unwrap();
    store.set_found(p, &markers, &id, Some(true)).unwrap();
    store.add_playthrough(p, None).unwrap();
    store.set_annotation(p, &id, note("мой")).unwrap();
    let before = store.export_profile(p).unwrap();

    store.delete_custom_marker(p, &id).unwrap();
    assert!(store.custom_markers(p).unwrap().is_empty());
    assert!(!store.export_profile(p).unwrap().contains(&id));
    store.undo(p).unwrap();
    assert_eq!(store.export_profile(p).unwrap(), before);

    let stranger = Marker {
        id: "a".into(),
        ..own_marker()
    };
    assert!(matches!(
        store.save_custom_marker(p, stranger),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn new_playthrough_starts_clean_and_keeps_archive() {
    let (_dir, mut store, p, markers) = setup();
    let first = store.current_playthrough(p).unwrap();
    store.set_found(p, &markers, "c", Some(true)).unwrap();
    store.update_save_flags(p, &[(7, true)]).unwrap();
    assert_eq!(store.add_playthrough(p, None).unwrap().number, 2);
    assert_eq!(status(&store, p, &markers, "a"), Status::Unknown);
    assert_eq!(status(&store, p, &markers, "c"), Status::Unknown);
    assert!(!store.undo(p).unwrap(), "undo must not change the archive");
    assert!(store.marks(first.id).unwrap().manual["c"]);
}

#[test]
fn changing_character_drops_only_old_save_flags() {
    let (_dir, mut store, p, markers) = setup();
    let one = SaveBinding {
        path: "x.sl2".into(),
        slot: 0,
    };
    store.bind_save(p, &one, &SaveData::default()).unwrap();
    store.update_save_flags(p, &[(7, true)]).unwrap();
    store.set_found(p, &markers, "c", Some(true)).unwrap();
    store.bind_save(p, &one, &SaveData::default()).unwrap();
    assert_eq!(status(&store, p, &markers, "a"), Status::Save(true));
    store
        .bind_save(p, &SaveBinding { slot: 1, ..one }, &SaveData::default())
        .unwrap();
    assert_eq!(status(&store, p, &markers, "a"), Status::Unknown);
    assert_eq!(status(&store, p, &markers, "c"), Status::Manual(true));
}

/// Unbound and bound again, or the save folder moved:
/// what the game cleared by itself is remembered.
#[test]
fn the_same_character_is_known_again() {
    let (dir, mut store, p, markers) = setup();
    let save = |folder: &str, slot| SaveBinding {
        path: dir.0.join(folder).to_string_lossy().into_owned(),
        slot,
    };
    let named = |name: &str| SaveData {
        name: Some(name.into()),
        cycle: Some(0),
        flags: vec![(7, false)],
        ..Default::default()
    };
    let found = |store: &Store| status(store, p, &markers, "a");
    let home = save("a/ER0000.sl2", 0);
    assert!(!store.bind_save(p, &home, &named("Анна")).unwrap());
    assert_eq!(found(&store), Status::Save(false));
    store.update_save_flags(p, &[(7, true)]).unwrap();
    store.unbind_save(p).unwrap();
    let profile = store.profile(p).unwrap();
    assert_eq!((profile.save, profile.save_name), (None, None));
    assert!(store.bind_save(p, &home, &named("Анна")).unwrap());
    assert_eq!(found(&store), Status::Save(true));

    // The old file is gone: it moved. While it's still
    // there, this is another save with the same name.
    fs::create_dir_all(dir.0.join("a")).unwrap();
    fs::write(&home.path, "").unwrap();
    let mut copy = Store::open(&dir.0.join("copy.db")).unwrap();
    let q = copy.create_profile("А", 0).unwrap();
    copy.bind_save(q, &home, &named("Анна")).unwrap();
    let moved = save("b/ER0000.sl2", 0);
    assert!(!copy.bind_save(q, &moved, &named("Анна")).unwrap());
    fs::remove_file(&home.path).unwrap();
    assert!(store.bind_save(p, &moved, &named("Анна")).unwrap());

    for (save, name) in [
        (save("b/ER0000.co2", 0), "Анна"),
        (save("b/ER0000.co2", 0), "Борис"),
        (save("b/ER0000.co2", 1), "Борис"),
    ] {
        store.update_save_flags(p, &[(7, true)]).unwrap();
        assert!(!store.bind_save(p, &save, &named(name)).unwrap(), "{name}");
        assert_eq!(found(&store), Status::Save(false));
        assert_eq!(store.profile(p).unwrap().save_name.as_deref(), Some(name));
    }
}

#[test]
fn failed_binding_changes_nothing() {
    let (_dir, mut store, p, markers) = setup();
    store.update_save_flags(p, &[(7, true)]).unwrap();
    // A failure in the middle of writing, like running out of space.
    let broken =
        "CREATE TRIGGER t BEFORE INSERT ON save_object BEGIN SELECT RAISE(ABORT, 'x'); END";
    store.conn.execute_batch(broken).unwrap();
    let save = SaveBinding {
        path: "x.sl2".into(),
        slot: 0,
    };
    let data = SaveData {
        flags: vec![(7, false)],
        objects: ["c".to_string()].into(),
        ..Default::default()
    };
    assert!(store.bind_save(p, &save, &data).is_err());
    assert_eq!(store.profile(p).unwrap().save, None);
    assert_eq!(status(&store, p, &markers, "a"), Status::Save(true));
}

/// Databases from before the first release: only developers ever had those schemas.
#[test]
fn unknown_old_schema_is_refused() {
    let dir = Dir::new();
    let store = Store::open(&dir.db()).unwrap();
    store.conn.pragma_update(None, "user_version", 3).unwrap();
    drop(store);
    let refused = Store::open(&dir.db());
    assert!(matches!(refused, Err(Error::Invalid("schema", v)) if v == "3"));
}

#[test]
fn gathered_objects_stay_until_new_game_plus() {
    let (_dir, mut store, p, markers) = setup();
    let set = |ids: &[&str]| ids.iter().map(|id| (*id).into()).collect();
    let found = |store: &Store| ["b", "c"].map(|id| status(store, p, &markers, id));
    store.update_save_objects(p, &set(&["b", "c"])).unwrap();
    assert_eq!(found(&store), [Status::Save(true); 2]);
    store.update_save_objects(p, &set(&["b"])).unwrap();
    assert_eq!(found(&store), [Status::Save(true); 2], "no entry: no data");
    store.set_found(p, &markers, "c", Some(false)).unwrap();
    assert_eq!(found(&store)[1], Status::Manual(false));
    store.set_found(p, &markers, "c", None).unwrap();
    store.update_save_objects(p, &set(&[])).unwrap();
    assert_eq!(
        found(&store),
        [Status::Save(true); 2],
        "the list wasn't read"
    );
    assert_eq!(store.see_cycle(p, 0).unwrap(), Cycle::Same);
    assert_eq!(store.see_cycle(p, 1).unwrap(), Cycle::Advanced);
    assert_eq!(found(&store), [Status::Unknown; 2], "NG+");
}

#[test]
fn export_import_and_copy_keep_data() {
    let (_dir, mut store, p, markers) = setup();
    store
        .bind_save(
            p,
            &SaveBinding {
                path: "C:/76561190000000000/x".into(),
                slot: 1,
            },
            &SaveData {
                name: Some("Анна".into()),
                ..Default::default()
            },
        )
        .unwrap();
    store.set_found(p, &markers, "a", Some(false)).unwrap();
    store
        .update_save_flags(p, &[(7, true), (8, false)])
        .unwrap();
    store.update_save_objects(p, &["c".into()].into()).unwrap();
    store.add_playthrough(p, None).unwrap();
    store.set_annotation(p, "c", note("ё")).unwrap();
    store.save_custom_marker(p, own_marker()).unwrap();

    let json = store.export_profile(p).unwrap();
    assert!(
        !json.contains("76561190000000000"),
        "SteamID must not end up in the export"
    );
    let imported = store.import_profile(&json).unwrap();
    assert_eq!(store.export_profile(imported).unwrap(), json);
    assert_eq!(store.profile(imported).unwrap().save, None);

    let copy = store.copy_profile(p, "Копия").unwrap();
    assert_eq!(
        store.profile(copy).unwrap().save,
        store.profile(p).unwrap().save
    );
    let name = store.profile(copy).unwrap().save_name;
    assert_eq!(name.as_deref(), Some("Анна"));
    assert!(!json.contains("Анна"), "the character name is private too");
    assert_eq!(store.playthroughs(copy).unwrap().len(), 2);
    store.delete_profile(p).unwrap();
    assert_eq!(store.annotations(copy).unwrap()["c"], note("ё"));
}

#[test]
fn bad_import_changes_nothing() {
    let (_dir, mut store, p, _markers) = setup();
    let good = store.export_profile(p).unwrap();
    let playthrough = r#"{"number":1,"created_at":0,"marks":{},"save_flags":{}}"#;
    let twice = format!(
        r#"{{"format":"{EXPORT_FORMAT}","version":1,"name":"x","color":0,"created_at":0,"view":{{}},
           "playthroughs":[{playthrough},{playthrough}],"annotations":{{}},"custom_markers":[]}}"#
    );
    let bad = [
        "".to_string(),
        good[..good.len() / 2].to_string(),
        "{}".to_string(),
        good.replace(EXPORT_FORMAT, "other"),
        good.replace("\"version\": 1", "\"version\": 99"),
        good.replace("Основной", "  "),
        twice,
    ];
    for json in &bad {
        assert!(
            store.import_profile(json).is_err(),
            "accepted a bad file: {json}"
        );
    }
    assert_eq!(store.profiles().unwrap().len(), 1);
}

#[test]
fn delete_removes_all_rows() {
    let (_dir, mut store, p, markers) = setup();
    store.set_found(p, &markers, "a", Some(true)).unwrap();
    store.update_save_flags(p, &[(7, true)]).unwrap();
    store.set_annotation(p, "a", note("1")).unwrap();
    store.save_custom_marker(p, own_marker()).unwrap();
    store.delete_profile(p).unwrap();
    for table in [
        "profile",
        "playthrough",
        "mark",
        "save_flag",
        "save_object",
        "annotation",
        "custom_marker",
    ] {
        let n: i64 = store
            .conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "{table}");
    }
    assert!(matches!(store.delete_profile(p), Err(Error::NotFound(_))));
    assert!(matches!(
        store.set_found(p, &markers, "a", None),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn orphans_are_listed_not_deleted() {
    let (_dir, mut store, p, markers) = setup();
    let own = store.save_custom_marker(p, own_marker()).unwrap();
    for id in ["a", "c", &own] {
        store.set_found(p, &markers, id, Some(true)).unwrap();
    }
    store.set_annotation(p, "gone", note("x")).unwrap();
    let smaller = MarkerSet::new(vec![test_marker("a", "", "", None)]).unwrap();
    let orphans: Vec<String> = store.orphans(p, &smaller).unwrap().into_iter().collect();
    assert_eq!(orphans, ["b", "c", "gone"]);
    assert_eq!(status(&store, p, &markers, "c"), Status::Manual(true));
}

#[test]
fn dlc_keeps_its_own_place_and_base_layer() {
    let mut view = ViewState::default();
    view.set_layer(Layer::Underground);
    view.viewpoint().zoom = 2.0;
    view.set_layer(Layer::Dlc);
    assert_eq!(*view.viewpoint(), Viewpoint::default());
    view.dlc = false;
    assert_eq!(view.layer(), Layer::Underground, "back to the same layer");
    view.set_layer(Layer::Surface);
    assert_eq!(
        view.viewpoint().zoom,
        2.0,
        "surface and underground share a position"
    );
}

#[test]
fn migration_backs_up_and_rolls_back_on_failure() {
    let dir = Dir::new();
    let store = Store::open_with(&dir.db(), &MIGRATIONS[..1]).unwrap();
    // As the first version wrote it: today's code knows columns it didn't have.
    store
        .conn
        .execute_batch(
            "INSERT INTO profile (id, name, color, created_at, save_path, save_slot, view)
             VALUES (1, 'Основной', 0, 0, 'ER0000.sl2', 2, '{}');
             INSERT INTO playthrough (profile_id, number, created_at) VALUES (1, 1, 0);",
        )
        .unwrap();
    let p = 1;
    drop(store);
    let broken = [MIGRATIONS[0], "CREATE TABLE extra (x); SELECT broken;"];
    assert!(Store::open_with(&dir.db(), &broken).is_err());

    // A real migration from the old schema.
    let store = Store::open(&dir.db()).unwrap();
    let profile = store.profile(p).unwrap();
    assert_eq!(profile.name, "Основной");
    assert_eq!(profile.save.unwrap().slot, 2, "the binding survived");
    assert_eq!(profile.save_name, None, "the name will come from the save");
    drop(store);
    let backups = dir.backups();
    assert_eq!(backups.len(), 2, "a copy before each attempt");
    let copy = dir.0.join("backups").join(&backups[0]);
    let copy = Store::open_with(&copy, &MIGRATIONS[..1]).unwrap();
    let name = "SELECT name FROM profile";
    let name: String = copy.conn.query_row(name, [], |r| r.get(0)).unwrap();
    assert_eq!(name, "Основной");

    let older_app = Store::open_with(&dir.db(), &MIGRATIONS[..1]);
    assert!(
        matches!(older_app, Err(Error::NewerSchema(v)) if v == FIRST_SCHEMA + MIGRATIONS.len() - 1)
    );
}

#[test]
fn daily_backup_once_a_day_keeps_five() {
    let (dir, store, _p, _markers) = setup();
    store.daily_backup().unwrap();
    let today = dir.backups().pop().unwrap();
    let folder = dir.0.join("backups");
    for day in 1..=7 {
        fs::write(folder.join(format!("daily-2020-01-0{day}.db")), "").unwrap();
    }
    fs::write(folder.join("schema-1-x.db"), "").unwrap();
    store.daily_backup().unwrap();
    let mut expected: Vec<String> = (4..=7).map(|d| format!("daily-2020-01-0{d}.db")).collect();
    expected.extend([today, "schema-1-x.db".into()]);
    assert_eq!(dir.backups(), expected);
}

#[test]
fn damaged_database_is_an_error() {
    let dir = Dir::new();
    fs::create_dir_all(&dir.0).unwrap();
    fs::write(dir.db(), "это не база данных, а просто какой-то текст").unwrap();
    let error = Store::open(&dir.db()).err().unwrap();
    assert!(error.is_damaged_base());
    assert!(!Error::NewerSchema(9).is_damaged_base());
}

#[test]
fn damaged_database_is_replaced_by_the_last_whole_copy() {
    let (dir, store, p, _markers) = setup();
    store.daily_backup().unwrap();
    drop(store);
    let folder = dir.0.join("backups");
    let today = folder.join(&dir.backups()[0]);
    fs::rename(&today, folder.join("daily-2020-01-01.db")).unwrap();
    fs::write(folder.join("daily-2020-01-02.db"), "копия тоже испорчена").unwrap();
    fs::write(dir.db(), "испорчена").unwrap();
    let journal = dir.0.join("profiles.db-journal");
    fs::write(&journal, "журнал").unwrap();

    let (copy, date) = last_backup(&dir.db()).unwrap();
    assert_eq!(date, "2020-01-01");
    replace_damaged(&dir.db(), Some(&copy)).unwrap();
    let store = Store::open(&dir.db()).unwrap();
    assert_eq!(store.profile(p).unwrap().name, "Основной");
    drop(store);
    assert!(copy.exists() && !journal.exists());
    let kept = || {
        let entries = fs::read_dir(&dir.0).unwrap();
        let names = entries.map(|e| e.unwrap().file_name().into_string().unwrap());
        names.filter(|n| n.contains("damaged")).count()
    };
    assert_eq!(kept(), 2, "database and journal");

    // No copies: start over.
    fs::remove_dir_all(&folder).unwrap();
    assert!(last_backup(&dir.db()).is_none());
    replace_damaged(&dir.db(), None).unwrap();
    assert!(
        Store::open(&dir.db())
            .unwrap()
            .profiles()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn copies_of_every_kind_are_limited() {
    let (dir, mut store, p, _markers) = setup();
    for _ in 0..7 {
        store.clear_profile(p).unwrap();
    }
    assert_eq!(dir.backups().len(), BACKUPS);
}

#[test]
fn playthroughs_follow_the_cycle_of_the_save() {
    let dir = Dir::new();
    let mut store = Store::open(&dir.db()).unwrap();
    let p = store.create_profile("А", 0).unwrap();
    let shown = |store: &Store| store.current_playthrough(p).unwrap().shown();

    // First sight of a save already at NG+2: just the number, no archive.
    assert_eq!(store.see_cycle(p, 2).unwrap(), Cycle::Same);
    assert_eq!(
        (shown(&store), store.playthroughs(p).unwrap().len()),
        (3, 1)
    );
    assert_eq!(store.see_cycle(p, 2).unwrap(), Cycle::Same);
    // An old save copy and a rollback create nothing.
    assert_eq!(store.see_cycle(p, 0).unwrap(), Cycle::Older);
    assert_eq!(
        (shown(&store), store.playthroughs(p).unwrap().len()),
        (3, 1)
    );

    assert_eq!(store.see_cycle(p, 3).unwrap(), Cycle::Advanced);
    let all = store.playthroughs(p).unwrap();
    assert_eq!(
        all.iter().map(Playthrough::shown).collect::<Vec<_>>(),
        [3, 4]
    );
    // One added by hand after this comes next in count, not second.
    assert_eq!(store.add_playthrough(p, None).unwrap().shown(), 5);

    // The cycle survives a profile copy and an export file.
    let copy = store
        .import_profile(&store.export_profile(p).unwrap())
        .unwrap();
    let cycles = |id| {
        let all = store.playthroughs(id).unwrap();
        all.iter().map(|p| p.cycle).collect::<Vec<_>>()
    };
    assert_eq!(cycles(copy), cycles(p));
    assert_eq!(cycles(p), [Some(2), Some(3), None]);
}

#[test]
fn clearing_a_profile_backs_up_first_and_keeps_the_archive() {
    let (dir, mut store, p, markers) = setup();
    store.daily_backup().unwrap();
    store.set_found(p, &markers, "a", Some(true)).unwrap();
    let old = store.current_playthrough(p).unwrap().id;
    store.add_playthrough(p, None).unwrap();
    store.set_found(p, &markers, "c", Some(true)).unwrap();
    store.set_annotation(p, "a", note("заметка")).unwrap();
    store.save_custom_marker(p, own_marker()).unwrap();
    // Databases from earlier versions lack the player marker field.
    let mut view: ViewState = serde_json::from_str(r#"{"hide_found":true}"#).unwrap();
    assert!(!view.hide_player);
    view.revealed.insert("a".into());
    view.opened_regions.insert("Лимгрейв".into());
    store.set_view(p, &view).unwrap();
    let other = store.create_profile("Второй", 0).unwrap();
    store.set_found(other, &markers, "c", Some(true)).unwrap();

    // The copy failed: there's a file where the folder should be.
    let folder = std::mem::replace(&mut store.backup_dir, dir.db().join("нет"));
    assert!(store.clear_profile(p).is_err());
    assert_eq!(status(&store, p, &markers, "c"), Status::Manual(true));
    store.backup_dir = folder;

    let save = SaveBinding {
        path: "ER0000.sl2".into(),
        slot: 0,
    };
    store.bind_save(p, &save, &SaveData::default()).unwrap();
    assert!(matches!(
        store.clear_profile(p),
        Err(Error::Invalid("clear_bound", _))
    ));
    store.unbind_save(p).unwrap();

    store.clear_profile(p).unwrap();
    assert_eq!(status(&store, p, &markers, "c"), Status::Unknown);
    assert!(store.annotations(p).unwrap().is_empty());
    assert!(store.custom_markers(p).unwrap().is_empty());
    let view = store.profile(p).unwrap().view;
    assert!(view.hide_found && view.revealed.is_empty() && view.opened_regions.is_empty());
    assert!(!store.undo(p).unwrap());
    let archive = store.marks(old).unwrap();
    assert_eq!(
        archive.status(markers.get("a").unwrap()),
        Status::Manual(true)
    );
    assert_eq!(status(&store, other, &markers, "c"), Status::Manual(true));

    // The copy is complete and doesn't push out the daily ones.
    store.daily_backup().unwrap();
    let backups = dir.backups();
    assert_eq!(backups.len(), 2);
    let copy = Store::open(&dir.0.join("backups").join(&backups[0])).unwrap();
    assert_eq!(status(&copy, p, &markers, "c"), Status::Manual(true));
}
