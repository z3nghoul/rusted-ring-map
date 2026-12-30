//! Watches the bound save: reads it at startup and after every write by the game.

use std::{
    ffi::OsStr,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::Duration,
};

use async_channel::Sender;
use gpui_kit::*;
use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};
use tracker_core::SaveBinding;
use tracker_save::{BlockTable, Error, Save};

use crate::{
    i18n::{self, t},
    tracker::{SaveRead, Tracker},
};

/// The game writes a save in several steps: wait until there are no new writes for this long.
const PAUSE: Duration = Duration::from_millis(1500);
/// No save folder, nothing to watch: check whether it has appeared.
const RETRY: Duration = Duration::from_secs(30);

pub struct SaveWatch {
    tracker: Entity<Tracker>,
    /// Profile, binding number and the watched save.
    target: (i64, u64, Option<SaveBinding>),
    /// Replacing or dropping the task stops the watching.
    task: Option<Task<()>>,
    _subscription: Subscription,
}

impl SaveWatch {
    pub fn new(tracker: Entity<Tracker>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            _subscription: cx.observe(&tracker, |this, _, cx| this.follow(cx)),
            tracker,
            target: (0, 0, None),
            task: None,
        };
        this.follow(cx);
        this
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        let tracker = self.tracker.read(cx);
        let profile = &tracker.profile;
        if (self.target.0, self.target.1, &self.target.2)
            == (profile.id, tracker.bindings, &profile.save)
        {
            return;
        }
        self.target = (profile.id, tracker.bindings, profile.save.clone());
        self.task = self.target.2.clone().map(|save| self.watch(save, cx));
    }

    fn watch(&self, save: SaveBinding, cx: &mut Context<Self>) -> Task<()> {
        let path = PathBuf::from(save.path);
        let slot = save.slot;
        cx.spawn(async move |this, cx| {
            let (sender, changes) = async_channel::bounded(1);
            let mut last_error = None;
            loop {
                // Watch first, then read: a write during the read isn't lost.
                let watcher = watch_file(&path, sender.clone());
                let file = path.clone();
                let read = cx.background_spawn(async move { read(&file, slot) }).await;
                let error = read.as_ref().err().cloned();
                // A message the user dismissed isn't shown again on every attempt.
                if error.is_none() || error != last_error {
                    let updated = this.update(cx, |this, cx| {
                        this.tracker.update(cx, |tracker, cx| {
                            tracker.update_from_save(read);
                            cx.notify();
                        });
                    });
                    if updated.is_err() {
                        return;
                    }
                }
                last_error = error;

                if watcher.is_err() {
                    cx.background_executor().timer(RETRY).await;
                    continue;
                }
                if changes.recv().await.is_err() {
                    return;
                }
                loop {
                    cx.background_executor().timer(PAUSE).await;
                    if changes.try_recv().is_err() {
                        break;
                    }
                }
            }
        })
    }
}

/// Watches the folder, not the file: the file may be deleted or swapped.
fn watch_file(path: &Path, sender: Sender<()>) -> notify::Result<RecommendedWatcher> {
    let name = path.file_name().unwrap_or_default().to_os_string();
    let folder = path.parent().unwrap_or(Path::new("")).to_path_buf();
    let ours = {
        let folder = folder.clone();
        move |changed: &PathBuf| {
            *changed == folder
                || changed
                    .file_name()
                    .is_some_and(|n: &OsStr| n.eq_ignore_ascii_case(&name))
        }
    };
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // An error means events may have been lost: also a reason to reread.
        if event.map_or(true, |e| e.need_rescan() || e.paths.iter().any(&ours)) {
            // The queue is full: a reread is already requested.
            sender.try_send(()).ok();
        }
    })?;
    watcher.watch(&folder, RecursiveMode::NonRecursive)?;
    Ok(watcher)
}

fn read(path: &Path, slot: u8) -> Result<SaveRead, SharedString> {
    let save = tracker_save::read(path).map_err(|e| match e {
        Error::Io(e) if e.kind() == ErrorKind::NotFound => t!("save.error.missing"),
        e => i18n::save_error(&e),
    })?;
    flags(&save, slot)
}

/// A character's flags and the table to look them up in.
pub fn flags(save: &Save, slot: u8) -> Result<SaveRead, SharedString> {
    let flags = save.flags(slot).map_err(|e| i18n::save_error(&e))?;
    let character = save.characters.iter().find(|c| c.slot == slot).cloned();
    Ok(SaveRead {
        flags,
        table: block_table(&crate::folders::data())?,
        character,
    })
}

/// The table lies next to the markers.
fn block_table(data: &Path) -> Result<BlockTable, SharedString> {
    let table = BlockTable::load(&data.join("flag_blocks.json"));
    table.map_err(|e| t!("save.no_table", detail = i18n::save_error(&e)))
}

#[cfg(test)]
mod tests {
    use super::block_table;

    #[test]
    fn table_is_read_from_the_data_folder() {
        let folder = std::env::temp_dir().join(format!("rrm-blocks-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert!(block_table(&folder).is_err());
        std::fs::write(folder.join("flag_blocks.json"), r#"{"0":0}"#).unwrap();
        assert!(block_table(&folder).is_ok());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
