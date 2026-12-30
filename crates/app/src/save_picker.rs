//! Dialog for picking a save and a character.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::SystemTime,
};

use gpui_kit::component::{
    ActiveTheme, Disableable as _, WindowExt as _, button::ButtonVariants as _,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use tracker_core::SaveBinding;
use tracker_save::Save;

use crate::{
    i18n::{self, t},
    save_watch,
    tracker::{Known, Tracker},
    ui::{self, caption, small},
};

struct Opened {
    path: PathBuf,
    age: SharedString,
    save: tracker_save::Result<Save>,
}

/// The picked character and the marker flags it will bring.
struct Choice {
    file: usize,
    slot: u8,
    known: Result<Known, SharedString>,
}

/// What to do with the picked character.
type Picked = Rc<dyn Fn(SaveBinding, Known, &mut App)>;

pub struct SavePicker {
    tracker: Entity<Tracker>,
    /// The profile being picked for; a new one doesn't exist yet.
    profile: Option<i64>,
    picked: Picked,
    files: Vec<Opened>,
    loading: bool,
    choice: Option<Choice>,
}

/// Opens the dialog and starts looking for saves.
pub fn open(
    tracker: Entity<Tracker>,
    profile: Option<i64>,
    picked: impl Fn(SaveBinding, Known, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let folder = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("EldenRing");
    let picker = cx.new(|cx| {
        let mut picker = SavePicker {
            tracker,
            profile,
            picked: Rc::new(picked),
            files: vec![],
            loading: false,
            choice: None,
        };
        picker.load(
            move || {
                tracker_save::find(&folder)
                    .into_iter()
                    .map(|f| f.path)
                    .collect()
            },
            cx,
        );
        picker
    });
    window.open_dialog(cx, move |dialog, window, _| {
        dialog
            .title(t!("save.title"))
            .w(px(440.))
            .margin_top((window.viewport_size().height * 0.14).round())
            .child(picker.clone())
    });
}

impl SavePicker {
    /// Reads files in the background: each is about 28 MB.
    fn load(
        &mut self,
        paths: impl FnOnce() -> Vec<PathBuf> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.loading = true;
        let files = cx.background_spawn(async move {
            let open = |path: PathBuf| Opened {
                age: age(&path),
                save: tracker_save::read(&path),
                path,
            };
            paths().into_iter().map(open).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let files = files.await;
            this.update(cx, |this, cx| {
                this.loading = false;
                for file in files {
                    if !this.files.iter().any(|f| f.path == file.path) {
                        this.files.push(file);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn choose_file(&mut self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                this.update(cx, |this, cx| {
                    this.load(move || paths, cx);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    fn choose(&mut self, file: usize, slot: u8, cx: &mut Context<Self>) {
        let Ok(save) = &self.files[file].save else {
            return;
        };
        let known = save_watch::flags(save, slot).map(|read| {
            let tracker = self.tracker.read(cx);
            tracker.known(&read)
        });
        self.choice = Some(Choice { file, slot, known });
        cx.notify();
    }

    fn apply(&mut self, _: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Choice {
            file,
            slot,
            known: Ok(known),
        }) = self.choice.take()
        else {
            return;
        };
        let binding = SaveBinding {
            path: self.files[file].path.to_string_lossy().into_owned(),
            slot,
        };
        window.close_dialog(cx);
        (self.picked)(binding, known, cx);
    }

    fn file(&self, i: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let file = &self.files[i];
        let theme = cx.theme();
        let name = file.path.file_name().unwrap_or_default().to_string_lossy();
        // Don't show the full path: it contains the SteamID.
        let header = caption(format!("{name} · {}", file.age), cx);
        let list = div().child(header);
        match &file.save {
            Err(e) => list.child(div().text_color(theme.danger).child(i18n::save_error(e))),
            Ok(save) if save.characters.is_empty() => list.child(t!("save.no_characters")),
            Ok(save) => {
                let chosen = self.choice.as_ref().map(|c| (c.file, c.slot));
                list.children(save.characters.iter().map(|c| {
                    let slot = c.slot;
                    let on = chosen == Some((i, slot));
                    let level = t!("char.level", level = c.level);
                    let slot_name = t!("save.slot", slot = slot + 1);
                    ui::row(("character", i * 100 + slot as usize), cx)
                        .role(Role::Button)
                        .aria_selected(on)
                        .when(on, |row| row.bg(theme.accent))
                        .child(div().flex_1().min_w_0().truncate().child(c.name.clone()))
                        .child(small(format!("{level} · {slot_name}"), cx))
                        .on_click(cx.listener(move |this, _, _, cx| this.choose(i, slot, cx)))
                }))
            }
        }
    }
}

impl Render for SavePicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let files: Vec<_> = (0..self.files.len())
            .map(|i| self.file(i, cx).into_any_element())
            .collect();
        let empty = files.is_empty();
        let choice = self.choice.as_ref().map(|choice| match &choice.known {
            Err(e) => div().text_color(cx.theme().danger).child(e.clone()),
            Ok(known) => {
                let (found, unknown) = self.tracker.read(cx).preview(known, self.profile);
                small(t!("save.preview", found = found, unknown = unknown), cx)
            }
        });
        let ready = self.choice.as_ref().is_some_and(|c| c.known.is_ok());
        let bind = ui::button("bind-save")
            .primary()
            .label(t!("save.bind"))
            .on_click(cx.listener(Self::apply));
        div()
            .child(
                div()
                    .id("saves")
                    // The row highlight is wider than the text.
                    .mx(px(-8.))
                    .px(px(8.))
                    .max_h(px(420.))
                    .overflow_y_scroll()
                    .children(files),
            )
            .when(self.loading, |list| list.child(t!("save.loading")))
            .when(empty && !self.loading, |list| {
                list.child(t!("save.nothing_found"))
            })
            // There's always room for the summary, so the dialog doesn't jump on selection.
            .child(div().mt(px(12.)).min_h(px(18.)).children(choice))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .mt(px(12.))
                    .child(
                        ui::button("choose-save")
                            .label(t!("save.choose_file"))
                            .on_click(cx.listener(Self::choose_file)),
                    )
                    .child(div().flex_1())
                    .child(
                        ui::button("save-cancel")
                            .label(t!("app.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(bind.disabled(!ready)),
            )
    }
}

/// How long ago the file was written.
fn age(path: &Path) -> SharedString {
    let modified = std::fs::metadata(path).and_then(|m| m.modified());
    let passed = modified.map(|time| SystemTime::now().duration_since(time).unwrap_or_default());
    match passed.map(|p| p.as_secs() / 60) {
        Err(_) => "".into(),
        Ok(minutes @ 0..60) => t!("save.age_minutes", count = minutes),
        Ok(minutes @ 60..2880) => t!("save.age_hours", count = minutes / 60),
        Ok(minutes) => t!("save.age_days", count = minutes / 1440),
    }
}
