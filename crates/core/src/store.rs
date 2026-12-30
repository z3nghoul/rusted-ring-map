//! Profiles and progress in SQLite.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
};

use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use serde::{Deserialize, Serialize};

use crate::{EDITION_FLAG, Error, Layer, Marker, MarkerSet, Result, map::Camera};

/// Number of the first schema, the one the first
/// release starts with. Each later migration adds one.
const FIRST_SCHEMA: usize = 5;

/// Never change a released migration, only add new ones.
const MIGRATIONS: &[&str] = &[
    "
    CREATE TABLE profile (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        color INTEGER NOT NULL,
        created_at INTEGER NOT NULL,
        save_path TEXT,
        save_slot INTEGER,
        view TEXT NOT NULL
    );
    CREATE TABLE playthrough (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        profile_id INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
        number INTEGER NOT NULL,
        created_at INTEGER NOT NULL,
        -- Game cycle the bound save showed: 0 in the first playthrough.
        cycle INTEGER,
        UNIQUE (profile_id, number)
    );
    CREATE TABLE mark (
        playthrough_id INTEGER NOT NULL REFERENCES playthrough(id) ON DELETE CASCADE,
        marker_id TEXT NOT NULL,
        found INTEGER NOT NULL,
        PRIMARY KEY (playthrough_id, marker_id)
    ) WITHOUT ROWID;
    CREATE TABLE save_flag (
        playthrough_id INTEGER NOT NULL REFERENCES playthrough(id) ON DELETE CASCADE,
        flag INTEGER NOT NULL,
        is_set INTEGER NOT NULL,
        PRIMARY KEY (playthrough_id, flag)
    ) WITHOUT ROWID;
    CREATE TABLE annotation (
        profile_id INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
        marker_id TEXT NOT NULL,
        favorite INTEGER NOT NULL,
        note TEXT NOT NULL,
        PRIMARY KEY (profile_id, marker_id)
    ) WITHOUT ROWID;
    CREATE TABLE custom_marker (
        profile_id INTEGER NOT NULL REFERENCES profile(id) ON DELETE CASCADE,
        id TEXT NOT NULL,
        data TEXT NOT NULL,
        PRIMARY KEY (profile_id, id)
    ) WITHOUT ROWID;
    CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
    CREATE TABLE save_object (
        playthrough_id INTEGER NOT NULL REFERENCES playthrough(id) ON DELETE CASCADE,
        marker_id TEXT NOT NULL,
        PRIMARY KEY (playthrough_id, marker_id)
    ) WITHOUT ROWID;
    -- Manual marks for purchases (`buy:<flag>` -> 0 or 1) and quest steps (`quest:<step>`).
    CREATE TABLE choice (
        playthrough_id INTEGER NOT NULL REFERENCES playthrough(id) ON DELETE CASCADE,
        key TEXT NOT NULL,
        value INTEGER NOT NULL,
        PRIMARY KEY (playthrough_id, key)
    ) WITHOUT ROWID;
",
    // Character name: the same slot may get a different one. An unbound save stays on record so the
    // character is recognised when bound again.
    "ALTER TABLE profile ADD COLUMN save_name TEXT;
     ALTER TABLE profile ADD COLUMN save_bound INTEGER NOT NULL DEFAULT 1;",
];

/// How many latest copies of each kind are kept.
const BACKUPS: usize = 5;
const DAILY: &str = "daily-";
const CLEAR: &str = "clear-";
const SCHEMA: &str = "schema-";
const UNDO_LIMIT: usize = 100;
const EXPORT_FORMAT: &str = "rusted-ring-map-profile";
const EXPORT_VERSION: u32 = 1;
const CUSTOM_PREFIX: &str = "custom:";

/// The place on the map to return to.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Viewpoint {
    pub center: [f64; 2],
    pub zoom: f64,
}

impl Default for Viewpoint {
    fn default() -> Self {
        let camera = Camera::default();
        Self {
            center: camera.center,
            zoom: camera.zoom,
        }
    }
}

/// Filters, spoiler settings and map positions.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewState {
    pub hidden_categories: BTreeSet<String>,
    pub hide_found: bool,
    pub only_favorites: bool,
    /// The "missable only" filter.
    pub only_missable: bool,
    /// The master "show everything" switch.
    pub show_spoilers: bool,
    pub show_renewables: bool,
    /// Regions opened by the user, not by save data.
    pub opened_regions: BTreeSet<String>,
    /// Is the player marker hidden? It isn't a category, so "Hide all" leaves it alone.
    pub hide_player: bool,
    /// Ids of markers revealed with the "show" button.
    pub revealed: BTreeSet<String>,
    pub dlc: bool,
    pub underground: bool,
    pub base_view: Viewpoint,
    pub dlc_view: Viewpoint,
}

impl ViewState {
    pub fn layer(&self) -> Layer {
        match (self.dlc, self.underground) {
            (true, _) => Layer::Dlc,
            (false, true) => Layer::Underground,
            (false, false) => Layer::Surface,
        }
    }

    pub fn set_layer(&mut self, layer: Layer) {
        self.dlc = layer == Layer::Dlc;
        if !self.dlc {
            self.underground = layer == Layer::Underground;
        }
    }

    /// Position of the current map. Surface and underground share one.
    pub fn viewpoint(&mut self) -> &mut Viewpoint {
        if self.dlc {
            &mut self.dlc_view
        } else {
            &mut self.base_view
        }
    }
}

/// A character in a save file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveBinding {
    pub path: String,
    pub slot: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    /// 0xRRGGBB
    pub color: u32,
    /// Unix seconds.
    pub created_at: i64,
    pub save: Option<SaveBinding>,
    /// Character name from the bound save; `None` until the save has been read.
    pub save_name: Option<String>,
    pub view: ViewState,
}

/// What the save says about the character's marks.
#[derive(Clone, Debug, Default)]
pub struct SaveData {
    pub name: Option<String>,
    pub cycle: Option<u32>,
    pub flags: Vec<(u32, bool)>,
    pub objects: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playthrough {
    pub id: i64,
    /// Ordinal number within the profile; it decides which one is current.
    pub number: u32,
    pub created_at: i64,
    /// Game cycle from the save. `None`: no save seen yet.
    pub cycle: Option<u32>,
}

impl Playthrough {
    /// Number shown to the user: 1 for the first, 2 for NG+.
    /// The save knows it better than the profile's count does.
    pub fn shown(&self) -> u32 {
        self.cycle.map_or(self.number, |c| c.saturating_add(1))
    }
}

/// What the save's cycle means for the current playthrough.
#[derive(Debug, PartialEq)]
pub enum Cycle {
    /// Same cycle: the save can be applied.
    Same,
    /// The player started a new one: the old playthrough was archived and a new one begun.
    Advanced,
    /// A save from an earlier cycle (an old copy): don't apply it.
    Older,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Manual(bool),
    Save(bool),
    Unknown,
}

impl Status {
    pub fn found(self) -> bool {
        matches!(self, Self::Manual(true) | Self::Save(true))
    }
}

/// Marks of one playthrough.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub manual: HashMap<String, bool>,
    pub save_flags: HashMap<u32, bool>,
    /// Markers without a flag that the save shows as collected.
    /// The rest have no data, which isn't the same as "not found".
    pub save_objects: BTreeSet<String>,
    /// Manual marks about characters and purchases.
    pub choices: HashMap<String, u8>,
}

impl Marks {
    /// The save shows there's no Tarnished Edition. The game sets the flag on
    /// loading a character, so for one not played in a long time it may be outdated.
    pub fn lacks_edition(&self) -> bool {
        self.save_flags.get(&EDITION_FLAG) == Some(&false)
    }

    /// The game clears the flag of things that vanish after an event (graces
    /// of the old capital). Drop such clears so what was found stays found.
    pub fn keep_found(&self, markers: &MarkerSet, flags: &mut Vec<(u32, bool)>) {
        let new: HashMap<u32, bool> = flags.iter().copied().collect();
        let happened = |flag| new.get(&flag).or(self.save_flags.get(&flag)) == Some(&true);
        let lost: BTreeSet<u32> = markers
            .all()
            .iter()
            .filter(|m| m.until.as_ref().is_some_and(|u| happened(u.flag)))
            .filter_map(|m| m.flag)
            .collect();
        flags.retain(|(flag, set)| {
            *set || !lost.contains(flag) || self.save_flags.get(flag) != Some(&true)
        });
    }

    /// A manual decision beats the save.
    pub fn status(&self, marker: &Marker) -> Status {
        if let Some(&found) = self.manual.get(&marker.id) {
            return Status::Manual(found);
        }
        match marker.flag.and_then(|f| self.save_flags.get(&f)) {
            Some(&found) => Status::Save(found),
            None if self.save_objects.contains(&marker.id) => Status::Save(true),
            None => Status::Unknown,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Annotation {
    pub favorite: bool,
    pub note: String,
}

/// One reversible change: values before and after.
#[derive(Clone)]
enum Edit {
    Mark {
        playthrough: i64,
        marker: String,
        before: Option<bool>,
        after: Option<bool>,
    },
    Choice {
        playthrough: i64,
        key: String,
        before: Option<u8>,
        after: Option<u8>,
    },
    Annotation {
        marker: String,
        before: Annotation,
        after: Annotation,
    },
    Custom {
        id: String,
        before: Option<Box<Marker>>,
        after: Option<Box<Marker>>,
    },
}

impl Edit {
    fn changes(&self) -> bool {
        match self {
            Self::Mark { before, after, .. } => before != after,
            Self::Choice { before, after, .. } => before != after,
            Self::Annotation { before, after, .. } => before != after,
            Self::Custom { before, after, .. } => before != after,
        }
    }

    fn write(&self, tx: &Transaction, profile: i64, undo: bool) -> Result<()> {
        match self {
            Self::Mark {
                playthrough,
                marker,
                before,
                after,
            } => {
                match if undo { before } else { after } {
                    Some(found) => tx.execute(
                        "INSERT OR REPLACE INTO mark VALUES (?, ?, ?)",
                        params![playthrough, marker, found],
                    )?,
                    None => tx.execute(
                        "DELETE FROM mark WHERE playthrough_id = ? AND marker_id = ?",
                        params![playthrough, marker],
                    )?,
                };
            }
            Self::Choice {
                playthrough,
                key,
                before,
                after,
            } => {
                match if undo { before } else { after } {
                    Some(value) => tx.execute(
                        "INSERT OR REPLACE INTO choice VALUES (?, ?, ?)",
                        params![playthrough, key, value],
                    )?,
                    None => tx.execute(
                        "DELETE FROM choice WHERE playthrough_id = ? AND key = ?",
                        params![playthrough, key],
                    )?,
                };
            }
            Self::Annotation {
                marker,
                before,
                after,
            } => {
                let value = if undo { before } else { after };
                if *value == Annotation::default() {
                    tx.execute(
                        "DELETE FROM annotation WHERE profile_id = ? AND marker_id = ?",
                        params![profile, marker],
                    )?;
                } else {
                    tx.execute(
                        "INSERT OR REPLACE INTO annotation VALUES (?, ?, ?, ?)",
                        params![profile, marker, value.favorite, value.note],
                    )?;
                }
            }
            Self::Custom { id, before, after } => {
                match if undo { before } else { after } {
                    Some(marker) => tx.execute(
                        "INSERT OR REPLACE INTO custom_marker VALUES (?, ?, ?)",
                        params![profile, id, serde_json::to_string(marker)?],
                    )?,
                    None => tx.execute(
                        "DELETE FROM custom_marker WHERE profile_id = ? AND id = ?",
                        params![profile, id],
                    )?,
                };
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct History {
    undo: Vec<Vec<Edit>>,
    redo: Vec<Vec<Edit>>,
}

/// The export file. The save binding is left out on purpose: the path contains the SteamID.
#[derive(Serialize, Deserialize)]
struct Export {
    format: String,
    version: u32,
    name: String,
    color: u32,
    created_at: i64,
    view: ViewState,
    playthroughs: Vec<ExportPlaythrough>,
    annotations: BTreeMap<String, Annotation>,
    custom_markers: Vec<Marker>,
}

#[derive(Serialize, Deserialize)]
struct ExportPlaythrough {
    number: u32,
    created_at: i64,
    marks: BTreeMap<String, bool>,
    save_flags: BTreeMap<u32, bool>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    save_objects: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    choices: BTreeMap<String, u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cycle: Option<u32>,
}

pub struct Store {
    conn: Connection,
    backup_dir: PathBuf,
    /// Undo lasts until the app closes, separately for each profile.
    history: HashMap<i64, History>,
}

impl Store {
    /// Opens or creates the database. Copies it to `backups` next to the file before migrating.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with(path, MIGRATIONS)
    }

    fn open_with(path: &Path, migrations: &[&str]) -> Result<Self> {
        let dir = path.parent().unwrap_or(Path::new(""));
        fs::create_dir_all(dir)?;
        let backup_dir = dir.join("backups");
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "foreign_keys", true)?;

        let version: u32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let version = version as usize;
        let newest = FIRST_SCHEMA + migrations.len() - 1;
        if version > newest {
            return Err(Error::NewerSchema(version));
        }
        // How many migrations have been applied.
        let done = match version {
            0 => 0,
            1..FIRST_SCHEMA => return Err(Error::Invalid("schema", version.to_string())),
            _ => version - FIRST_SCHEMA + 1,
        };
        if version < newest {
            if version > 0 {
                let stamp: String =
                    conn.query_row("SELECT strftime('%Y%m%d-%H%M%f', 'now')", [], |r| r.get(0))?;
                backup(
                    &conn,
                    &backup_dir.join(format!("{SCHEMA}{stamp}-{version}.db")),
                )?;
                prune(&backup_dir, SCHEMA)?;
            }
            let tx = conn.transaction()?;
            for sql in &migrations[done..] {
                tx.execute_batch(sql)?;
            }
            tx.pragma_update(None, "user_version", newest as u32)?;
            tx.commit()?;
        }
        Ok(Self {
            conn,
            backup_dir,
            history: HashMap::new(),
        })
    }

    /// A copy for today if there isn't one yet; the last 5 are kept. Call at startup
    /// after `open`: a failure here must not get in the way of using the database.
    pub fn daily_backup(&self) -> Result<()> {
        let today: String = self
            .conn
            .query_row("SELECT date('now', 'localtime')", [], |r| r.get(0))?;
        let target = self.backup_dir.join(format!("{DAILY}{today}.db"));
        if !target.exists() {
            backup(&self.conn, &target)?;
        }
        prune(&self.backup_dir, DAILY)
    }

    /// Erases the current playthrough's marks, favourites, notes and own
    /// markers. Earlier playthroughs, name, colour and filters stay. The
    /// database is copied first; without a copy nothing is erased.
    pub fn clear_profile(&mut self, id: i64) -> Result<()> {
        let mut profile = self.profile(id)?;
        if profile.save.is_some() {
            return Err(Error::Invalid("clear_bound", String::new()));
        }
        let playthrough = self.current_playthrough(id)?.id;
        let stamp: String =
            self.conn
                .query_row("SELECT strftime('%Y%m%d-%H%M%f', 'now')", [], |r| r.get(0))?;
        backup(
            &self.conn,
            &self.backup_dir.join(format!("{CLEAR}{stamp}.db")),
        )?;
        prune(&self.backup_dir, CLEAR)?;
        profile.view.revealed.clear();
        profile.view.opened_regions.clear();
        let tx = self.conn.transaction()?;
        for table in ["mark", "save_flag", "save_object", "choice"] {
            let sql = format!("DELETE FROM {table} WHERE playthrough_id = ?");
            tx.execute(&sql, [playthrough])?;
        }
        for table in ["annotation", "custom_marker"] {
            tx.execute(&format!("DELETE FROM {table} WHERE profile_id = ?"), [id])?;
        }
        tx.execute(
            "UPDATE profile SET view = ? WHERE id = ?",
            params![serde_json::to_string(&profile.view)?, id],
        )?;
        tx.commit()?;
        // The old history would bring the erased data back piece by piece.
        self.history.remove(&id);
        Ok(())
    }

    /// An app setting, shared by all profiles.
    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM setting WHERE key = ?", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&mut self, key: &str, value: &str) -> Result<()> {
        self.conn
            .execute("INSERT OR REPLACE INTO setting VALUES (?, ?)", [key, value])?;
        Ok(())
    }

    // Profiles

    pub fn profiles(&self) -> Result<Vec<Profile>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, color, created_at, save_path, save_slot, view, save_name, save_bound
             FROM profile ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            let path: Option<String> = r.get(4)?;
            let slot: Option<u8> = r.get(5)?;
            let view: String = r.get(6)?;
            let bound: bool = r.get(8)?;
            let name: Option<String> = r.get(7)?;
            Ok(Profile {
                id: r.get(0)?,
                name: r.get(1)?,
                color: r.get(2)?,
                created_at: r.get(3)?,
                save: path
                    .zip(slot)
                    .filter(|_| bound)
                    .map(|(path, slot)| SaveBinding { path, slot }),
                save_name: name.filter(|_| bound),
                // Broken filters are no reason to lose a profile.
                view: serde_json::from_str(&view).unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn profile(&self, id: i64) -> Result<Profile> {
        self.profiles()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or(Error::NotFound("profile"))
    }

    pub fn create_profile(&mut self, name: &str, color: u32) -> Result<i64> {
        let created_at = self.now()?;
        self.insert_profile(
            &Export {
                format: EXPORT_FORMAT.into(),
                version: EXPORT_VERSION,
                name: name.into(),
                color,
                created_at,
                view: ViewState::default(),
                playthroughs: vec![ExportPlaythrough {
                    number: 1,
                    created_at,
                    marks: BTreeMap::new(),
                    save_flags: BTreeMap::new(),
                    save_objects: BTreeSet::new(),
                    choices: BTreeMap::new(),
                    cycle: None,
                }],
                annotations: BTreeMap::new(),
                custom_markers: vec![],
            },
            None,
        )
    }

    pub fn update_profile(&mut self, id: i64, name: &str, color: u32) -> Result<()> {
        let name = valid_name(name)?;
        found(self.conn.execute(
            "UPDATE profile SET name = ?, color = ? WHERE id = ?",
            params![name, color, id],
        )?)
    }

    pub fn set_view(&mut self, id: i64, view: &ViewState) -> Result<()> {
        found(self.conn.execute(
            "UPDATE profile SET view = ? WHERE id = ?",
            params![serde_json::to_string(view)?, id],
        )?)
    }

    /// Binds a character. `true`: it's the same one as before, even if it was unbound. Its
    /// marks stay, and the caller applies `data` like an ordinary save read. For a different
    /// character the old save's marks are replaced by `data` right away; manual ones stay.
    pub fn bind_save(&mut self, id: i64, save: &SaveBinding, data: &SaveData) -> Result<bool> {
        let same = self.is_same_character(id, save, data.name.as_deref())?;
        let playthrough = self.current_playthrough(id)?.id;
        // All in one transaction: a bound profile without marks is worse than an unbound one.
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE profile SET save_path = ?, save_slot = ?, save_bound = 1,
             save_name = coalesce(?, save_name) WHERE id = ?",
            params![save.path, save.slot, data.name, id],
        )?;
        if !same {
            tx.execute(
                "UPDATE profile SET save_name = ? WHERE id = ?",
                params![data.name, id],
            )?;
            tx.execute(
                "UPDATE playthrough SET cycle = ? WHERE id = ?",
                params![data.cycle, playthrough],
            )?;
            for table in ["save_flag", "save_object"] {
                let sql = format!("DELETE FROM {table} WHERE playthrough_id = ?");
                tx.execute(&sql, [playthrough])?;
            }
            write_flags(&tx, playthrough, &data.flags)?;
            write_objects(&tx, playthrough, &data.objects)?;
        }
        tx.commit()?;
        Ok(same)
    }

    /// Same file and slot as last time, and the name isn't different. The file may
    /// have moved: then the old one is gone and the file and character names match.
    fn is_same_character(&self, id: i64, save: &SaveBinding, name: Option<&str>) -> Result<bool> {
        type Row = (Option<String>, Option<u8>, Option<String>);
        let (path, slot, old_name): Row = self.conn.query_row(
            "SELECT save_path, save_slot, save_name FROM profile WHERE id = ?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let Some(path) = path.filter(|_| slot == Some(save.slot)) else {
            return Ok(false);
        };
        let old_name = old_name.as_deref();
        if path == save.path {
            return Ok(old_name.is_none() || name.is_none() || old_name == name);
        }
        let (old, new) = (Path::new(&path), Path::new(&save.path));
        let moved = old.file_name() == new.file_name() && !old.exists();
        Ok(moved && name.is_some() && old_name == name)
    }

    /// Marks taken from the save stay.
    pub fn unbind_save(&mut self, id: i64) -> Result<()> {
        let sql = "UPDATE profile SET save_bound = 0 WHERE id = ?";
        found(self.conn.execute(sql, [id])?)
    }

    pub fn set_save_name(&mut self, id: i64, name: &str) -> Result<()> {
        let sql = "UPDATE profile SET save_name = ? WHERE id = ?";
        found(self.conn.execute(sql, params![name, id])?)
    }

    /// A copy with all playthroughs, notes, own markers and the save binding.
    pub fn copy_profile(&mut self, id: i64, name: &str) -> Result<i64> {
        let from = self.profile(id)?;
        let mut export = self.export(id)?;
        export.name = name.into();
        export.created_at = self.now()?;
        let save = from.save.as_ref();
        self.insert_profile(&export, save.map(|save| (save, from.save_name.as_deref())))
    }

    /// Deletes for good; the UI asks for confirmation.
    pub fn delete_profile(&mut self, id: i64) -> Result<()> {
        found(
            self.conn
                .execute("DELETE FROM profile WHERE id = ?", [id])?,
        )?;
        self.history.remove(&id);
        Ok(())
    }

    pub fn export_profile(&self, id: i64) -> Result<String> {
        Ok(serde_json::to_string_pretty(&self.export(id)?)?)
    }

    /// Always creates a new profile. On any error the database is unchanged.
    pub fn import_profile(&mut self, json: &str) -> Result<i64> {
        let export: Export = serde_json::from_str(json)?;
        if export.format != EXPORT_FORMAT {
            return Err(Error::Invalid("not_a_profile", String::new()));
        }
        if export.version != EXPORT_VERSION {
            return Err(Error::Invalid("file_version", export.version.to_string()));
        }
        if export.playthroughs.is_empty() {
            return Err(Error::Invalid("no_playthroughs", String::new()));
        }
        if let Some(m) = export
            .custom_markers
            .iter()
            .find(|m| !m.id.starts_with(CUSTOM_PREFIX))
        {
            return Err(Error::Invalid("foreign_custom_id", m.id.clone()));
        }
        self.insert_profile(&export, None)
    }

    // Playthroughs

    /// All playthroughs: the last one is current, the rest are archived.
    pub fn playthroughs(&self, profile: i64) -> Result<Vec<Playthrough>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, number, created_at, cycle FROM playthrough WHERE profile_id = ?
             ORDER BY number",
        )?;
        let rows = stmt.query_map([profile], |r| {
            Ok(Playthrough {
                id: r.get(0)?,
                number: r.get(1)?,
                created_at: r.get(2)?,
                cycle: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn current_playthrough(&self, profile: i64) -> Result<Playthrough> {
        self.playthroughs(profile)?
            .pop()
            .ok_or(Error::NotFound("profile"))
    }

    /// A new playthrough with no marks (NG+). Undo history is dropped so the archive can't change.
    fn add_playthrough(&mut self, profile: i64, cycle: Option<u32>) -> Result<Playthrough> {
        let current = self.current_playthrough(profile)?;
        // The number grows and never falls behind the shown
        // one: after a save in NG+2 the next is fourth.
        let after_cycle = cycle.map_or(0, |c| c.saturating_add(1));
        let number = current.shown().saturating_add(1).max(after_cycle);
        let number = number.max(current.number + 1);
        self.conn.execute(
            "INSERT INTO playthrough (profile_id, number, created_at, cycle) VALUES (?, ?, ?, ?)",
            params![profile, number, self.now()?, cycle],
        )?;
        self.history.remove(&profile);
        self.current_playthrough(profile)
    }

    /// Checks the save's cycle against the current playthrough, before its marks are applied.
    pub fn see_cycle(&mut self, profile: i64, cycle: u32) -> Result<Cycle> {
        match self.current_playthrough(profile)?.cycle {
            None => {
                let playthrough = self.current_playthrough(profile)?.id;
                self.conn.execute(
                    "UPDATE playthrough SET cycle = ? WHERE id = ?",
                    params![cycle, playthrough],
                )?;
            }
            Some(known) if cycle > known => {
                self.add_playthrough(profile, Some(cycle))?;
                return Ok(Cycle::Advanced);
            }
            Some(known) if cycle < known => return Ok(Cycle::Older),
            Some(_) => {}
        }
        Ok(Cycle::Same)
    }

    // Marks

    pub fn marks(&self, playthrough: i64) -> Result<Marks> {
        let mut objects = self
            .conn
            .prepare("SELECT marker_id FROM save_object WHERE playthrough_id = ?")?;
        let objects = objects.query_map([playthrough], |r| r.get(0))?;
        let mut choices = self
            .conn
            .prepare("SELECT key, value FROM choice WHERE playthrough_id = ?")?;
        let choices = choices.query_map([playthrough], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(Marks {
            manual: self.pairs(
                "SELECT marker_id, found FROM mark WHERE playthrough_id = ?",
                playthrough,
            )?,
            save_flags: self.pairs(
                "SELECT flag, is_set FROM save_flag WHERE playthrough_id = ?",
                playthrough,
            )?,
            save_objects: objects.collect::<rusqlite::Result<_>>()?,
            choices: choices.collect::<rusqlite::Result<_>>()?,
        })
    }

    /// Manual mark about a character or purchase; `None` goes back to the save data.
    pub fn set_choice(&mut self, profile: i64, key: &str, value: Option<u8>) -> Result<()> {
        let playthrough = self.current_playthrough(profile)?.id;
        let before = self.marks(playthrough)?.choices.remove(key);
        self.apply(
            profile,
            vec![Edit::Choice {
                playthrough,
                key: key.into(),
                before,
                after: value,
            }],
        )
    }

    /// Manual mark in the current playthrough, applied to all markers with the same flag.
    /// `None` goes back to the save data.
    pub fn set_found(
        &mut self,
        profile: i64,
        markers: &MarkerSet,
        id: &str,
        value: Option<bool>,
    ) -> Result<()> {
        let playthrough = self.current_playthrough(profile)?.id;
        let mut manual = self.marks(playthrough)?.manual;
        let edits = markers
            .group(id)
            .into_iter()
            .map(|id| Edit::Mark {
                playthrough,
                marker: id.into(),
                before: manual.remove(id),
                after: value,
            })
            .collect();
        self.apply(profile, edits)
    }

    /// Flags from the save for the current playthrough. Don't
    /// pass unknown flags: their previous values are kept.
    pub fn update_save_flags(&mut self, profile: i64, flags: &[(u32, bool)]) -> Result<()> {
        let playthrough = self.current_playthrough(profile)?.id;
        let tx = self.conn.transaction()?;
        write_flags(&tx, playthrough, flags)?;
        Ok(tx.commit()?)
    }

    /// Collected flagless things from the save for the current playthrough.
    /// A missing entry clears nothing, even if all are missing: the list may
    /// have failed to read. A new playthrough is told apart by the cycle.
    pub fn update_save_objects(&mut self, profile: i64, objects: &BTreeSet<String>) -> Result<()> {
        let playthrough = self.current_playthrough(profile)?.id;
        let tx = self.conn.transaction()?;
        write_objects(&tx, playthrough, objects)?;
        Ok(tx.commit()?)
    }

    // Notes, favourites, own markers

    pub fn annotations(&self, profile: i64) -> Result<BTreeMap<String, Annotation>> {
        let mut stmt = self
            .conn
            .prepare("SELECT marker_id, favorite, note FROM annotation WHERE profile_id = ?")?;
        let rows = stmt.query_map([profile], |r| {
            Ok((
                r.get(0)?,
                Annotation {
                    favorite: r.get(1)?,
                    note: r.get(2)?,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn set_annotation(&mut self, profile: i64, id: &str, value: Annotation) -> Result<()> {
        let before = self.annotations(profile)?.remove(id).unwrap_or_default();
        self.apply(
            profile,
            vec![Edit::Annotation {
                marker: id.into(),
                before,
                after: value,
            }],
        )
    }

    /// Like `annotations`, but whatever is written on any
    /// sign of one arena belongs to their shared marker.
    pub fn shown_annotations(
        &self,
        profile: i64,
        markers: &MarkerSet,
    ) -> Result<BTreeMap<String, Annotation>> {
        let mut all = self.annotations(profile)?;
        for group in &markers.sign_groups {
            let Some((&shown, others)) = markers
                .arena_signs(group[0])
                .and_then(<[usize]>::split_first)
            else {
                continue;
            };
            for &i in others {
                let Some(other) = all.remove(&markers.all()[i].id) else {
                    continue;
                };
                let value = all.entry(markers.all()[shown].id.clone()).or_default();
                value.favorite |= other.favorite;
                if !value.note.is_empty() && !other.note.is_empty() {
                    value.note += "\n";
                }
                value.note += &other.note;
            }
        }
        Ok(all)
    }

    /// Changes what `shown_annotations` returned: the other signs' records are already merged into
    /// `value`, so they are removed. Undone in one step.
    pub fn set_shown_annotation(
        &mut self,
        profile: i64,
        markers: &MarkerSet,
        id: &str,
        value: Annotation,
    ) -> Result<()> {
        let mut saved = self.annotations(profile)?;
        let mut edits = vec![Edit::Annotation {
            marker: id.into(),
            before: saved.remove(id).unwrap_or_default(),
            after: value,
        }];
        let arena = markers.position(id).and_then(|i| markers.arena_signs(i));
        for &i in arena.unwrap_or_default() {
            let other = &markers.all()[i].id;
            if let Some(before) = saved.remove(other) {
                edits.push(Edit::Annotation {
                    marker: other.clone(),
                    before,
                    after: Annotation::default(),
                });
            }
        }
        self.apply(profile, edits)
    }

    pub fn custom_markers(&self, profile: i64) -> Result<Vec<Marker>> {
        let mut stmt = self
            .conn
            .prepare("SELECT data FROM custom_marker WHERE profile_id = ? ORDER BY id")?;
        let rows = stmt.query_map([profile], |r| r.get::<_, String>(0))?;
        rows.map(|data| Ok(serde_json::from_str(&data?)?)).collect()
    }

    /// An empty `id` creates a marker, an existing one updates it. Returns the `id`.
    pub fn save_custom_marker(&mut self, profile: i64, mut marker: Marker) -> Result<String> {
        let before = if marker.id.is_empty() {
            let hex: String = self
                .conn
                .query_row("SELECT lower(hex(randomblob(8)))", [], |r| r.get(0))?;
            marker.id = format!("{CUSTOM_PREFIX}{hex}");
            None
        } else {
            Some(Box::new(self.custom_marker(profile, &marker.id)?))
        };
        if !marker.pos.iter().all(|c| c.is_finite()) {
            return Err(Error::Invalid("marker_position", String::new()));
        }
        marker.flag = None;
        let id = marker.id.clone();
        self.apply(
            profile,
            vec![Edit::Custom {
                id: id.clone(),
                before,
                after: Some(Box::new(marker)),
            }],
        )?;
        Ok(id)
    }

    /// Removes the marker with its note and its marks in all playthroughs; undo brings it all back.
    pub fn delete_custom_marker(&mut self, profile: i64, id: &str) -> Result<()> {
        let marker = self.custom_marker(profile, id)?;
        let mut edits = vec![Edit::Custom {
            id: id.into(),
            before: Some(Box::new(marker)),
            after: None,
        }];
        edits.push(Edit::Annotation {
            marker: id.into(),
            before: self.annotations(profile)?.remove(id).unwrap_or_default(),
            after: Annotation::default(),
        });
        for p in self.playthroughs(profile)? {
            edits.push(Edit::Mark {
                playthrough: p.id,
                marker: id.into(),
                before: self.marks(p.id)?.manual.remove(id),
                after: None,
            });
        }
        self.apply(profile, edits)
    }

    /// Ids with marks or notes that no longer exist among game or own markers.
    pub fn orphans(&self, profile: i64, markers: &MarkerSet) -> Result<BTreeSet<String>> {
        let playthrough = self.current_playthrough(profile)?.id;
        let mut ids: BTreeSet<String> = self.marks(playthrough)?.manual.into_keys().collect();
        ids.extend(self.annotations(profile)?.into_keys());
        ids.retain(|id| markers.get(id).is_none());
        for own in self.custom_markers(profile)? {
            ids.remove(&own.id);
        }
        Ok(ids)
    }

    // Undo

    /// `false` if there's nothing to undo.
    pub fn undo(&mut self, profile: i64) -> Result<bool> {
        self.step(profile, true)
    }

    /// `false` if there's nothing to redo.
    pub fn redo(&mut self, profile: i64) -> Result<bool> {
        self.step(profile, false)
    }

    fn step(&mut self, profile: i64, undo: bool) -> Result<bool> {
        let Some(history) = self.history.get_mut(&profile) else {
            return Ok(false);
        };
        let (from, to) = if undo {
            (&mut history.undo, &mut history.redo)
        } else {
            (&mut history.redo, &mut history.undo)
        };
        let Some(edits) = from.last() else {
            return Ok(false);
        };
        write_all(&mut self.conn, profile, edits, undo)?;
        // Move history only after a successful write.
        to.extend(from.pop());
        Ok(true)
    }

    fn apply(&mut self, profile: i64, mut edits: Vec<Edit>) -> Result<()> {
        edits.retain(Edit::changes);
        if edits.is_empty() {
            return Ok(());
        }
        write_all(&mut self.conn, profile, &edits, false)?;
        let history = self.history.entry(profile).or_default();
        history.redo.clear();
        history.undo.push(edits);
        if history.undo.len() > UNDO_LIMIT {
            history.undo.remove(0);
        }
        Ok(())
    }

    // Internal

    fn now(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT unixepoch()", [], |r| r.get(0))?)
    }

    fn pairs<K: rusqlite::types::FromSql + std::hash::Hash + Eq>(
        &self,
        sql: &str,
        id: i64,
    ) -> Result<HashMap<K, bool>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn custom_marker(&self, profile: i64, id: &str) -> Result<Marker> {
        let data: Option<String> = self
            .conn
            .query_row(
                "SELECT data FROM custom_marker WHERE profile_id = ? AND id = ?",
                params![profile, id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(serde_json::from_str(
            &data.ok_or(Error::NotFound("custom_marker"))?,
        )?)
    }

    fn export(&self, id: i64) -> Result<Export> {
        let profile = self.profile(id)?;
        let mut playthroughs = vec![];
        for p in self.playthroughs(id)? {
            let marks = self.marks(p.id)?;
            playthroughs.push(ExportPlaythrough {
                number: p.number,
                created_at: p.created_at,
                marks: marks.manual.into_iter().collect(),
                save_flags: marks.save_flags.into_iter().collect(),
                save_objects: marks.save_objects,
                choices: marks.choices.into_iter().collect(),
                cycle: p.cycle,
            });
        }
        Ok(Export {
            format: EXPORT_FORMAT.into(),
            version: EXPORT_VERSION,
            name: profile.name,
            color: profile.color,
            created_at: profile.created_at,
            view: profile.view,
            playthroughs,
            annotations: self.annotations(id)?,
            custom_markers: self.custom_markers(id)?,
        })
    }

    fn insert_profile(
        &mut self,
        export: &Export,
        save: Option<(&SaveBinding, Option<&str>)>,
    ) -> Result<i64> {
        let name = valid_name(&export.name)?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO profile (name, color, created_at, save_path, save_slot, save_name, view)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![
                name,
                export.color,
                export.created_at,
                save.map(|(s, _)| &s.path),
                save.map(|(s, _)| s.slot),
                save.and_then(|(_, name)| name),
                serde_json::to_string(&export.view)?
            ],
        )?;
        let id = tx.last_insert_rowid();
        for p in &export.playthroughs {
            tx.execute(
                "INSERT INTO playthrough (profile_id, number, created_at, cycle)
                 VALUES (?, ?, ?, ?)",
                params![id, p.number, p.created_at, p.cycle],
            )?;
            let playthrough = tx.last_insert_rowid();
            let mut mark = tx.prepare_cached("INSERT INTO mark VALUES (?, ?, ?)")?;
            for (marker, found) in &p.marks {
                mark.execute(params![playthrough, marker, found])?;
            }
            let flags: Vec<_> = p.save_flags.iter().map(|(&f, &set)| (f, set)).collect();
            write_flags(&tx, playthrough, &flags)?;
            for (key, value) in &p.choices {
                tx.execute(
                    "INSERT INTO choice VALUES (?, ?, ?)",
                    params![playthrough, key, value],
                )?;
            }
            write_objects(&tx, playthrough, &p.save_objects)?;
        }
        for (marker, a) in &export.annotations {
            tx.execute(
                "INSERT INTO annotation VALUES (?, ?, ?, ?)",
                params![id, marker, a.favorite, a.note],
            )?;
        }
        for m in &export.custom_markers {
            tx.execute(
                "INSERT INTO custom_marker VALUES (?, ?, ?)",
                params![id, m.id, serde_json::to_string(m)?],
            )?;
        }
        tx.commit()?;
        Ok(id)
    }
}

fn write_flags(tx: &Transaction, playthrough: i64, flags: &[(u32, bool)]) -> Result<()> {
    let mut stmt = tx.prepare_cached("INSERT OR REPLACE INTO save_flag VALUES (?, ?, ?)")?;
    for (flag, is_set) in flags {
        stmt.execute(params![playthrough, flag, is_set])?;
    }
    Ok(())
}

fn write_objects(tx: &Transaction, playthrough: i64, objects: &BTreeSet<String>) -> Result<()> {
    let mut stmt = tx.prepare_cached("INSERT OR IGNORE INTO save_object VALUES (?, ?)")?;
    for id in objects {
        stmt.execute(params![playthrough, id])?;
    }
    Ok(())
}

fn write_all(conn: &mut Connection, profile: i64, edits: &[Edit], undo: bool) -> Result<()> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for edit in edits {
        edit.write(&tx, profile, undo)?;
    }
    Ok(tx.commit()?)
}

/// Copies of one kind, newest first.
fn backups(dir: &Path, kind: &str) -> Result<Vec<PathBuf>> {
    let mut all = vec![];
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with(kind) && name.ends_with(".db") {
            all.push(path);
        }
    }
    all.sort();
    all.reverse();
    Ok(all)
}

fn prune(dir: &Path, kind: &str) -> Result<()> {
    for old in backups(dir, kind)?.iter().skip(BACKUPS) {
        fs::remove_file(old)?;
    }
    Ok(())
}

/// The latest intact daily backup and its date.
pub fn last_backup(base: &Path) -> Option<(PathBuf, String)> {
    let dir = base.parent()?.join("backups");
    let whole = |path: &PathBuf| {
        let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
        let check = conn.pragma_query_value(None, "quick_check", |r| r.get::<_, String>(0));
        (check.ok()? == "ok").then_some(())
    };
    let mut all = backups(&dir, DAILY).ok()?.into_iter();
    let copy = all.find(|path| whole(path).is_some())?;
    let date = copy.file_stem()?.to_str()?.strip_prefix(DAILY)?.to_string();
    Some((copy, date))
}

/// Puts a copy in place of the damaged database; without a copy it just clears the way for a new
/// one. The damaged file is kept next to it under another name in case something can be recovered.
pub fn replace_damaged(base: &Path, copy: Option<&Path>) -> Result<()> {
    let ready = base.with_extension("tmp");
    if let Some(copy) = copy {
        fs::copy(copy, &ready)?;
    }
    let now = std::time::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs();
    // The damaged database's journal doesn't match the new one, and SQLite would apply it anyway.
    for end in ["-wal", "-shm", "-journal", ""] {
        let part = |name: String| base.with_file_name(name + end);
        let name = |stem: &str| part(format!("{stem}.db"));
        let stem = base.file_stem().unwrap_or_default().to_string_lossy();
        let old = name(&stem);
        if old.exists() {
            fs::rename(old, name(&format!("{stem}-damaged-{now}")))?;
        }
    }
    if copy.is_some() {
        fs::rename(ready, base)?;
    }
    Ok(())
}

/// Writes to a temporary file and renames, so no truncated copy is left behind.
fn backup(conn: &Connection, target: &Path) -> Result<()> {
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = target.with_extension("tmp");
    if tmp.exists() {
        fs::remove_file(&tmp)?;
    }
    conn.execute("VACUUM INTO ?", [tmp.to_string_lossy()])?;
    Ok(fs::rename(&tmp, target)?)
}

fn valid_name(name: &str) -> Result<&str> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("empty_profile_name", String::new()));
    }
    Ok(name)
}

fn found(changed: usize) -> Result<()> {
    if changed == 0 {
        Err(Error::NotFound("profile"))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
