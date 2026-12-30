//! Profiles: the list in "Settings" and the dialog that edits everything about a profile.

use std::{
    cell::Cell,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, WindowExt as _,
    button::ButtonVariants as _,
    input::{Input, InputEvent, InputState},
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use tracker_core::SaveBinding;

use super::{LeftPanel, settings::block};
use crate::{
    color_picker::ColorPicker,
    i18n::t,
    save_picker,
    tracker::{Known, Tracker},
    ui::{self, caption, chip, small},
};

/// The dialog is no wider than this.
const WIDTH: f32 = 440.;

impl LeftPanel {
    pub(super) fn profile_block(&self, cx: &mut Context<Self>) -> Div {
        let tracker = self.tracker.read(cx);
        let current = tracker.profile.id;
        let profiles = tracker.profiles.clone();
        let archive = tracker.archive.clone();
        let orphans = tracker.orphans;
        let list = profiles.into_iter().map(|p| {
            let on = p.id == current;
            let id = p.id;
            let edit = ui::button(("edit-profile", id as u64))
                .ghost()
                .icon(ui::glyph(IconName::Pencil).text_color(cx.theme().muted_foreground))
                .size(px(26.))
                .px(px(0.))
                .mr(px(-4.))
                .tooltip(t!("profile.edit"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    // Otherwise the click would also switch profiles.
                    cx.stop_propagation();
                    edit_profile(this.tracker.clone(), Some(id), window, cx);
                }));
            ui::row(("profile", id as u64), cx)
                .role(Role::Button)
                .aria_selected(on)
                .child(dot(p.color))
                .child(div().flex_1().min_w_0().truncate().child(p.name))
                .when(on, |row| row.child(ui::glyph(IconName::Check)))
                .child(edit)
                .when(!on, |row| {
                    row.on_click(Self::act(cx, move |t| t.switch_profile(id)))
                })
        });
        let list: Vec<_> = list.collect();
        let theme = cx.theme();
        let (muted, text) = (theme.muted_foreground, theme.foreground);
        let create = div()
            .id("create-profile")
            .role(Role::Button)
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .h(px(34.))
            .mt(px(6.))
            .rounded(px(6.))
            .relative()
            .text_color(muted)
            .cursor_pointer()
            .hover(|row| row.text_color(text))
            .child(ui::dashed(muted.opacity(0.45)))
            .child(ui::glyph(IconName::Plus))
            .child(t!("profile.new"))
            .on_click(cx.listener(|this, _, window, cx| {
                edit_profile(this.tracker.clone(), None, window, cx);
            }));
        block(t!("set.profile"), cx)
            .children(list)
            .child(create)
            .children(archive.into_iter().map(|(number, found)| {
                small(t!("profile.archive", number = number, found = found), cx).mt(px(6.))
            }))
            .when(orphans > 0, |block| {
                block.child(small(t!("profile.orphans", count = orphans), cx).mt(px(6.)))
            })
    }
}

/// "ER0000.sl2 · slot 1".
pub(super) fn save_line(save: Option<&SaveBinding>) -> SharedString {
    let Some(save) = save else {
        return t!("char.nosave");
    };
    // File name only: the full path contains the SteamID.
    let file = Path::new(&save.path).file_name().unwrap_or_default();
    t!(
        "char.slot",
        file = file.to_string_lossy(),
        slot = save.slot + 1
    )
}

fn dot(color: u32) -> Div {
    div()
        .size(px(12.))
        .flex_none()
        .rounded_full()
        .bg(rgb(color))
}

/// Profile dialog; without an id it creates a new one.
fn edit_profile(tracker: Entity<Tracker>, id: Option<i64>, window: &mut Window, cx: &mut App) {
    let editor = cx.new(|cx| ProfileEditor::new(tracker, id, window, cx));
    let title = match id {
        Some(_) => t!("profile.edit"),
        None => t!("profile.new"),
    };
    window.open_dialog(cx, move |dialog, window, _| {
        dialog
            .title(title.clone())
            .w(px(WIDTH))
            .margin_top((window.viewport_size().height * 0.14).round())
            .child(editor.clone())
    });
}

/// What happens to the profile's character on "Done".
enum Bind {
    Keep,
    Unbind,
    To(SaveBinding, Known),
}

struct ProfileEditor {
    tracker: Entity<Tracker>,
    id: Option<i64>,
    name: Entity<InputState>,
    picker: Entity<ColorPicker>,
    bind: Bind,
    _subscription: Subscription,
}

impl ProfileEditor {
    fn new(
        tracker: Entity<Tracker>,
        id: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let read = tracker.read(cx);
        let profile = read.profiles.iter().find(|p| Some(p.id) == id);
        let (name, color) = match profile {
            Some(profile) => (profile.name.clone(), profile.color),
            None => (String::new(), read.next_color()),
        };
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("profile.name_placeholder"))
                .default_value(name)
        });
        name.update(cx, |name, cx| name.focus(window, cx));
        Self {
            _subscription: cx.subscribe_in(&name, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.apply(window, cx);
                }
            }),
            picker: cx.new(|cx| ColorPicker::new(color, window, cx)),
            bind: Bind::Keep,
            tracker,
            id,
            name,
        }
    }

    /// Closes the dialog and changes the app.
    fn finish(
        &self,
        change: impl FnOnce(&mut Tracker),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.close_dialog(cx);
        change_tracker(&self.tracker, change, cx);
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_string();
        if name.is_empty() {
            self.name.update(cx, |name, cx| name.focus(window, cx));
            return;
        }
        let (id, color) = (self.id, self.picker.read(cx).color());
        let bind = std::mem::replace(&mut self.bind, Bind::Keep);
        let change = move |t: &mut Tracker| {
            let before = t.profile.id;
            let id = match id {
                Some(id) => {
                    t.update_profile(id, &name, color);
                    id
                }
                None => {
                    t.create_profile(&name, color);
                    // It wasn't created: don't bind the character to the previous profile.
                    if t.profile.id == before {
                        return;
                    }
                    t.profile.id
                }
            };
            match bind {
                Bind::Keep => {}
                Bind::Unbind => t.unbind_profile(id),
                Bind::To(save, known) => t.bind_profile(id, &save, known),
            }
        };
        self.finish(change, window, cx);
    }

    /// Asks on top of this dialog; agreeing closes both.
    fn confirm(
        &self,
        [question, detail, yes]: [SharedString; 3],
        change: impl FnOnce(&mut Tracker) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tracker = self.tracker.clone();
        let change = Rc::new(Cell::new(Some(change)));
        window.open_dialog(cx, move |dialog, window, _| {
            let (tracker, change) = (tracker.clone(), change.clone());
            let yes = ui::button("dialog-yes")
                .primary()
                .label(yes.clone())
                .on_click(move |_, window, cx| {
                    window.close_all_dialogs(cx);
                    if let Some(change) = change.take() {
                        change_tracker(&tracker, change, cx);
                    }
                });
            dialog
                .title(question.clone())
                .w(px(WIDTH))
                .margin_top((window.viewport_size().height * 0.36).round())
                .child(div().mt(px(6.)).child(detail.clone()))
                .child(buttons(yes))
        });
    }

    fn export(&mut self, id: i64, cx: &mut Context<Self>) {
        // A profile name may contain characters that aren't allowed in file names.
        let name = self.name.read(cx).value();
        let name = name.replace(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c), "_");
        let folder = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_default();
        let path = cx.prompt_for_new_path(&folder.join("Documents"), Some(&format!("{name}.json")));
        let tracker = self.tracker.clone();
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(path))) = path.await {
                cx.update(|cx| change_tracker(&tracker, |t| t.export_profile(id, &path), cx));
            }
        })
        .detach();
    }

    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await
                && let Some(path) = paths.first()
            {
                this.update_in(cx, |this, window, cx| {
                    this.finish(|t| t.import_profile(path), window, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    /// The save character: a profile either has one or doesn't.
    fn character(&self, cx: &mut Context<Self>) -> Div {
        let tracker = self.tracker.read(cx);
        let profile = tracker.profiles.iter().find(|p| Some(p.id) == self.id);
        let saved = profile.and_then(|p| p.save.as_ref());
        // Another profile's character name is unknown until its save has been read.
        let open = self.id == Some(tracker.profile.id);
        let (save, character) = match &self.bind {
            Bind::Keep => (saved, tracker.character.as_ref().filter(|_| open)),
            Bind::Unbind => (None, None),
            Bind::To(save, known) => (Some(save), known.character.as_ref()),
        };
        let bound = save.is_some();
        let line = small(save_line(save), cx);
        let name = character.map(|c| {
            let level = t!("char.level", level = c.level);
            div().truncate().child(format!("{} · {level}", c.name))
        });
        let pick = chip("pick-save", t!("set.pick"), false, cx).on_click(cx.listener(
            |this, _, window, cx| {
                let editor = cx.weak_entity();
                let picked = move |save, known, cx: &mut App| {
                    editor
                        .update(cx, |this, cx| {
                            this.bind = Bind::To(save, known);
                            cx.notify();
                        })
                        .ok();
                };
                save_picker::open(this.tracker.clone(), this.id, picked, window, cx);
            },
        ));
        let unbind = bound.then(|| {
            chip("unbind-save", t!("save.unbind"), false, cx).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.bind = Bind::Unbind;
                    cx.notify();
                },
            ))
        });
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .child(div().flex_1().min_w_0().children(name).child(line))
            .child(pick)
            .children(unbind)
    }

    /// What else can be done with an existing profile.
    fn actions(&self, id: i64, cx: &mut Context<Self>) -> Div {
        let tracker = self.tracker.read(cx);
        let profile = tracker.profiles.iter().find(|p| p.id == id);
        let bound = profile.is_some_and(|p| p.save.is_some());
        let name = profile.map(|p| p.name.clone()).unwrap_or_default();
        let old = name.clone();
        let copy = chip("copy", t!("profile.copy"), false, cx).on_click(cx.listener(
            move |this, _, window, cx| {
                let name = format!("{old} 2");
                this.finish(move |t| t.copy_profile(id, &name), window, cx);
            },
        ));
        let export = chip("export", t!("profile.export"), false, cx)
            .on_click(cx.listener(move |this, _, _, cx| this.export(id, cx)));
        let old = name.clone();
        let clear = chip("clear", t!("profile.clear"), false, cx)
            .when(bound, |chip| chip.tooltip(t!("profile.clear_no")))
            .on_click(cx.listener(move |this, _, window, cx| {
                let texts = [
                    t!("profile.clear_question", name = old),
                    t!("profile.clear_detail"),
                    t!("profile.clear"),
                ];
                this.confirm(texts, move |t| t.clear_profile(id), window, cx);
            }));
        let delete = chip("delete", t!("profile.delete"), false, cx)
            .text_color(cx.theme().danger)
            .on_click(cx.listener(move |this, _, window, cx| {
                let texts = [
                    t!("profile.delete_question", name = name),
                    t!("profile.delete_detail"),
                    t!("profile.delete"),
                ];
                this.confirm(texts, move |t| t.delete_profile(id), window, cx);
            }));
        div()
            .flex()
            .gap(px(5.))
            .child(copy)
            .child(export)
            .child(ui::disabled(clear, bound, cx))
            .child(delete)
    }
}

impl Render for ProfileEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let actions = match self.id {
            Some(id) => self.actions(id, cx),
            // A file adds one more profile, so it's here rather than among the existing ones.
            None => div().flex().child(
                chip("import", t!("profile.import_file"), false, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.import(window, cx))),
            ),
        };
        let done = ui::button("profile-done")
            .primary()
            .label(match self.id {
                Some(_) => t!("app.ok"),
                None => t!("profile.create"),
            })
            .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx)));
        div()
            .child(caption(t!("marker.name"), cx).mt(px(4.)))
            .child(Input::new(&self.name).bg(ui::field(cx)))
            .child(caption(t!("marker.color"), cx).mb(px(6.)))
            .child(self.picker.clone())
            .child(caption(t!("save.title_short"), cx))
            .child(self.character(cx))
            .child(
                div()
                    .mt(px(16.))
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(actions),
            )
            .child(buttons(done))
    }
}

fn change_tracker(tracker: &Entity<Tracker>, change: impl FnOnce(&mut Tracker), cx: &mut App) {
    tracker.update(cx, |tracker, cx| {
        change(tracker);
        cx.notify();
    });
}

/// "Cancel" and the main button at the bottom of the dialog.
fn buttons(main: impl IntoElement) -> Div {
    let cancel = ui::button("dialog-no")
        .label(t!("app.cancel"))
        .on_click(|_, window, cx| window.close_dialog(cx));
    div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .mt(px(16.))
        .child(cancel)
        .child(main)
}
