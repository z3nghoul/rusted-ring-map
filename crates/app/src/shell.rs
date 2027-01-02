//! What is in the window now: the map, or its preparation from the game files.

use std::path::{Path, PathBuf};

use gpui_kit::component::{ActiveTheme, TitleBar, button::ButtonVariants as _, select::Select};
use gpui_kit::prelude::*;
use gpui_kit::*;
use tracker_extract::{Failure, Reason, Step};

use crate::{
    folders,
    i18n::{self, t},
    steam,
    tracker::Tracker,
    ui, updates,
    workspace::{PrepareMap, Quit, Workspace},
};

/// Game folder the map was prepared from last time.
const GAME_FOLDER: &str = "game_folder";

/// Why the window opened with neither a map nor preparation.
pub enum Trouble {
    AlreadyOpen,
    Base(tracker_core::Error),
}

enum Content {
    /// Title and detail.
    Failed(SharedString, SharedString),
    /// The database file is corrupt. Holds the last intact copy and its date.
    Damaged(Option<(PathBuf, String)>),
    Map(Entity<Workspace>),
    Setup(Setup),
}

#[derive(Debug)]
enum Setup {
    /// The game wasn't found or the wrong folder was picked.
    NoGame(SharedString),
    /// Unpacking a ready map.
    Importing,
    /// Preparation steps and the index of the current one.
    Working(Vec<Step>, usize),
    Failed(Failure),
}

pub struct Shell {
    content: Content,
    /// Folder with the database.
    folder: PathBuf,
    /// Folder with the map.
    data: PathBuf,
    game: Option<PathBuf>,
    language: Entity<ui::LanguageList>,
    _language: Subscription,
    bench: bool,
    /// The user hasn't said yet whether to look for new versions.
    ask_updates: bool,
    /// The data is old: offer to prepare it again.
    task: Option<Task<()>>,
}

impl Shell {
    pub fn new(
        tracker: Result<Tracker, Trouble>,
        folder: PathBuf,
        data: PathBuf,
        bench: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // To show the first run where Steam would have found the game.
        let lost = std::env::var_os("RUSTED_RING_MAP_NO_STEAM").is_some();
        let last = tracker.as_ref().ok().and_then(|t| t.setting(GAME_FOLDER));
        let asks = |t: &Tracker| t.updates.is_none();
        let ask_updates = !bench && tracker.as_ref().is_ok_and(asks);
        let last = last.map(PathBuf::from).filter(|game| steam::is_game(game));
        let (language, follow) = ui::language_list(Self::set_language, window, cx);
        let mut this = Self {
            language,
            _language: follow,
            content: Content::Setup(Setup::NoGame(t!("setup.no_game"))),
            folder,
            data,
            game: last.or_else(|| {
                if bench || lost {
                    None
                } else {
                    steam::find_game()
                }
            }),
            bench,
            ask_updates,
            task: None,
        };
        this.start(tracker, window, cx);
        this
    }

    fn start(
        &mut self,
        tracker: Result<Tracker, Trouble>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match tracker {
            Err(trouble) => self.fail(trouble),
            Ok(tracker) if self.bench || self.has_map() => self.show_map(tracker, window, cx),
            Ok(tracker) => {
                // The prepared map will open the database again.
                drop(tracker);
                self.prepare(window, cx);
            }
        }
        cx.notify();
    }

    fn fail(&mut self, trouble: Trouble) {
        self.content = match trouble {
            Trouble::AlreadyOpen => {
                Content::Failed(t!("app.already_open"), t!("app.already_open_hint"))
            }
            Trouble::Base(e) if e.is_damaged_base() => {
                Content::Damaged(tracker_core::last_backup(&self.folder.join(folders::BASE)))
            }
            Trouble::Base(e) => Content::Failed(t!("app.open_failed"), i18n::error(&e)),
        };
    }

    /// Puts the last backup in place of the corrupt database, or starts a new one without it.
    fn replace_base(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Content::Damaged(copy) = &self.content else {
            return;
        };
        let copy = copy.as_ref().map(|(path, _)| path.as_path());
        let base = self.folder.join(folders::BASE);
        let mut tracker = tracker_core::replace_damaged(&base, copy)
            .and_then(|()| crate::open_tracker(&self.folder, &self.data, false));
        // The corrupt database couldn't tell us the language.
        if let Ok(t) = &mut tracker
            && let Some(language) = t.setting("language")
        {
            ui::apply_language(&language, cx);
            t.change_language(&language);
        }
        self.start(tracker.map_err(Trouble::Base), window, cx);
    }

    fn has_map(&self) -> bool {
        folders::has_map(&self.data)
    }

    fn show_map(&mut self, tracker: Tracker, window: &mut Window, cx: &mut Context<Self>) {
        let bench = self.bench;
        // The markers didn't load: without preparation the map would stay empty.
        let outdated = tracker.has_no_map();
        let data = self.data.clone();
        let map = cx.new(|cx| Workspace::new(tracker, &data, bench, window, cx));
        map.update(cx, |map, _| map.outdated = outdated);
        self.content = Content::Map(map.clone());
        self.task = None;
        if !bench && !outdated {
            let game = self.game.clone();
            let check = async move { tracker_extract::is_outdated(&data, game.as_deref()) };
            let check = cx.background_spawn(check);
            let map = map.downgrade();
            self.task = Some(cx.spawn(async move |_, cx| {
                let outdated = check.await;
                map.update(cx, |map, cx| {
                    map.outdated = outdated;
                    cx.notify();
                })
                .ok();
            }));
        }
        cx.notify();
    }

    fn open_map(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match crate::open_tracker(&self.folder, &self.data, false) {
            Ok(mut tracker) => {
                if let Some(game) = &self.game {
                    tracker.set_setting(GAME_FOLDER, &game.to_string_lossy());
                }
                self.show_map(tracker, window, cx);
            }
            Err(e) => self.fail(Trouble::Base(e)),
        }
        cx.notify();
    }

    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Content::Map(map) = &self.content {
            map.update(cx, |map, cx| map.save(cx));
        }
        cx.notify();
        let Some(game) = self.game.clone() else {
            self.content = Content::Setup(Setup::NoGame(t!("setup.no_game")));
            return;
        };
        let all = Step::all(&game);
        self.content = Content::Setup(Setup::Working(all.clone(), 0));
        let (sender, steps) = async_channel::unbounded();
        let data = self.data.clone();
        let work = cx.background_spawn(async move {
            let step = |step| _ = sender.try_send(step);
            tracker_extract::prepare(&game, &data, &step)
        });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            // The sender lives inside the work: when it ends, so do the steps.
            while let Ok(step) = steps.recv().await {
                this.update(cx, |this, cx| {
                    let done = all.iter().position(|s| *s == step).unwrap_or(0);
                    this.content = Content::Setup(Setup::Working(all.clone(), done));
                    cx.notify();
                })
                .ok();
            }
            let done = work.await;
            this.update_in(cx, |this, window, cx| this.finish(done, window, cx))
                .ok();
        }));
    }

    fn finish(&mut self, done: Result<(), Failure>, window: &mut Window, cx: &mut Context<Self>) {
        match done {
            Ok(()) => self.open_map(window, cx),
            Err(failure) => {
                self.content = Content::Setup(Setup::Failed(failure));
                cx.notify();
            }
        }
    }

    fn choose_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await
                && let Some(archive) = paths.into_iter().next()
            {
                this.update_in(cx, |this, window, cx| this.import(archive, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    fn import(&mut self, archive: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.content = Content::Setup(Setup::Importing);
        cx.notify();
        let data = self.data.clone();
        let work = cx.background_spawn(async move { tracker_extract::import(&archive, &data) });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let done = work.await;
            this.update_in(cx, |this, window, cx| this.finish(done, window, cx))
                .ok();
        }));
    }

    fn choose_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await
                && let Some(folder) = paths.first().and_then(|file| file.parent())
            {
                this.update_in(cx, |this, window, cx| this.use_game(folder, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    fn use_game(&mut self, folder: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let missing = tracker_extract::missing(folder);
        if missing.is_empty() {
            self.game = Some(folder.into());
            self.prepare(window, cx);
        } else {
            let text = t!("setup.wrong_game", files = missing.join(", "));
            self.content = Content::Setup(Setup::NoGame(text));
            cx.notify();
        }
    }

    fn act(
        act: fn(&mut Self, &mut Window, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, window, cx| act(this, window, cx))
    }

    fn setup(&self, setup: &Setup, cx: &mut Context<Self>) -> Div {
        let choose = ui::button("choose")
            .label(t!("setup.choose"))
            .on_click(Self::act(Self::choose_game, cx));
        let import = ui::button("import")
            .label(t!("setup.import"))
            .on_click(Self::act(Self::choose_archive, cx));
        let back = self.has_map().then(|| {
            ui::button("back")
                .label(t!("setup.back"))
                .on_click(Self::act(Self::open_map, cx))
        });
        let buttons = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(px(8.))
            .mt(px(18.));
        let text = |text: SharedString| div().mt(px(10.)).child(text);
        let screen = div().text_center().child(
            div()
                .text_size(px(17.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(t!("setup.title")),
        );
        let screen = match setup {
            // There is no Elden Ring for the Mac: nothing to look for.
            Setup::NoGame(_) if cfg!(target_os = "macos") => screen
                .child(text(t!("setup.import_hint")))
                .child(buttons.child(import.primary()).children(back)),
            Setup::NoGame(why) => screen
                .child(text(why.clone()))
                .child(ui::small(t!("setup.import_hint"), cx).mt(px(10.)))
                .child(buttons.child(choose.primary()).child(import).children(back)),
            Setup::Importing => screen.child(text(t!("setup.importing"))),
            Setup::Working(steps, done) => {
                let (done, total) = (*done, steps.len());
                let name = match steps[done] {
                    Step::Markers => t!("setup.markers"),
                    Step::Surface => t!("setup.surface"),
                    Step::Underground => t!("setup.underground"),
                    Step::Dlc => t!("setup.dlc"),
                    Step::Icons => t!("setup.icons"),
                };
                screen
                    .child(text(t!("setup.working")))
                    .child(progress(done, total, cx))
                    .child(t!(
                        "setup.step",
                        number = done + 1,
                        total = total,
                        name = name
                    ))
            }
            Setup::Failed(failure) => {
                let why = match failure.reason {
                    Reason::Busy => t!("setup.failed.busy"),
                    Reason::NoSpace => t!("setup.failed.space"),
                    Reason::NoAccess => t!("setup.failed.access"),
                    Reason::Game => t!("setup.failed.game"),
                    Reason::Archive => t!("setup.failed.archive"),
                    Reason::Version => t!("setup.failed.version"),
                };
                // Without the game only an import could have failed.
                let retry = self.game.is_some().then(|| {
                    ui::button("retry")
                        .primary()
                        .label(t!("setup.retry"))
                        .on_click(Self::act(Self::prepare, cx))
                });
                screen
                    .child(text(why))
                    .child(ui::small(failure.detail.clone(), cx).mt(px(10.)))
                    .child(
                        buttons
                            .children(retry)
                            .when(cfg!(windows), |buttons| buttons.child(choose))
                            .child(import)
                            .children(back),
                    )
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(20.))
            .line_height(relative(1.4))
            .child(screen.w(px(460.)).max_w_full())
            // Settings aren't reachable before the map, so the language is picked here too.
            .child(
                div()
                    .w(px(150.))
                    .mt(px(32.))
                    .child(Select::new(&self.language)),
            )
            .children(ui::translation_notice(cx))
            .children(self.ask_updates.then(|| Self::updates_question(cx)))
    }

    /// Asked while the map is being prepared. Left without an answer, it's asked again on the map.
    fn updates_question(cx: &mut Context<Self>) -> Div {
        let answer = |id, label, on: bool, cx: &mut Context<Self>| {
            let click = cx.listener(move |this, _, _, cx| this.answer_updates(on, cx));
            ui::button(id).label(label).on_click(click)
        };
        let buttons = div()
            .flex()
            .justify_center()
            .gap(px(8.))
            .mt(px(12.))
            .child(answer("updates-yes", t!("updates.yes"), true, cx))
            .child(answer("updates-no", t!("updates.no"), false, cx));
        div()
            .w(px(460.))
            .max_w_full()
            .mt(px(32.))
            .pt(px(20.))
            .border_t_1()
            .border_color(cx.theme().border)
            .text_center()
            .child(t!("updates.question"))
            .child(ui::small(t!("updates.hint"), cx).mt(px(6.)))
            .child(buttons)
    }

    fn answer_updates(&mut self, on: bool, cx: &mut Context<Self>) {
        self.ask_updates = false;
        self.remember(updates::SETTING, if on { "on" } else { "off" });
        cx.notify();
    }

    /// The map isn't open yet, so the database is free.
    fn remember(&self, key: &str, value: &str) {
        let base = tracker_core::Store::open(&self.folder.join(folders::BASE));
        base.and_then(|mut base| base.set_setting(key, value)).ok();
    }

    fn set_language(&mut self, code: &str, _: &mut Window, cx: &mut Context<Self>) {
        ui::apply_language(code, cx);
        self.remember("language", code);
        if let Content::Setup(Setup::NoGame(why)) = &mut self.content {
            *why = t!("setup.no_game");
        }
        cx.refresh_windows();
    }
}

/// Progress bar: steps done out of all.
fn progress(done: usize, total: usize, cx: &App) -> Div {
    let part = done as f32 / total as f32;
    div()
        .mx_auto()
        .my(px(16.))
        .w(px(360.))
        .h(px(6.))
        .rounded_full()
        .bg(cx.theme().accent)
        .child(
            div()
                .h_full()
                .w(relative(part))
                .rounded_full()
                .bg(cx.theme().foreground),
        )
}

/// A message in the middle of an empty window.
fn message(title: SharedString) -> Div {
    div()
        .flex()
        .flex_col()
        .size_full()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .p(px(20.))
        .child(div().text_size(px(17.)).child(title))
}

/// Width of the three window buttons.
const BUTTONS: f32 = 3. * 34.;

impl Render for Shell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.content {
            Content::Failed(title, detail) => message(title.clone())
                .child(detail.clone())
                .into_any_element(),
            Content::Damaged(copy) => {
                let (hint, label) = match copy {
                    Some((_, date)) => (
                        t!("base.damaged_hint", date = date),
                        t!("base.restore", date = date),
                    ),
                    None => (t!("base.damaged_no_copy"), t!("base.new")),
                };
                let act = ui::button("replace-base")
                    .primary()
                    .label(label)
                    .on_click(Self::act(Self::replace_base, cx));
                let folder = self.folder.clone();
                let show = ui::button("base-folder")
                    .label(t!("base.folder"))
                    .on_click(move |_, _, cx| cx.reveal_path(&folder));
                message(t!("base.damaged"))
                    .child(div().w(px(460.)).max_w_full().text_center().child(hint))
                    .child(div().flex().gap(px(8.)).mt(px(12.)).child(act).child(show))
                    .into_any_element()
            }
            Content::Setup(setup) => self.setup(setup, cx).into_any_element(),
            Content::Map(map) => map.clone().into_any_element(),
        };
        let theme = cx.theme();
        div()
            .on_action(cx.listener(|this, _: &PrepareMap, window, cx| this.prepare(window, cx)))
            .on_action(cx.listener(|this, _: &Quit, window, cx| {
                if let Content::Map(map) = &this.content {
                    map.update(cx, |map, cx| map.close(window, cx));
                }
                cx.quit();
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                TitleBar::new().h(px(ui::TITLE)).child(
                    // The window buttons take space on the right; without the padding the name
                    // would be off centre.
                    div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        // On a Mac they are on the left, and the bar leaves room for them.
                        .map(|name| match cfg!(target_os = "macos") {
                            true => name.pr(px(80.)),
                            false => name.pl(px(BUTTONS - 12.)),
                        })
                        .text_size(px(12.))
                        .child(img(ui::APP_ICON).size(px(16.)))
                        .child(crate::APP_NAME),
                ),
            )
            .child(div().flex_1().min_h_0().child(content))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gpui_kit::{
        AppContext as _, Entity, TestAppContext, VisualTestContext, base::Root, px, size,
    };
    use tracker_core::Categories;

    use super::{Content, Setup, Shell};
    use crate::workspace::bind_keys;

    fn open(home: &Path, cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
        });
        let (folder, data) = (home.join("base"), home.join("data"));
        let mut content = None;
        let window = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
            let view = cx.new(|cx| {
                let (language, follow) = crate::ui::language_list(Shell::set_language, window, cx);
                Shell {
                    language,
                    _language: follow,
                    content: Content::Setup(Setup::NoGame("".into())),
                    folder,
                    data,
                    game: None,
                    bench: false,
                    ask_updates: true,
                    task: None,
                }
            });
            content = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        let cx = VisualTestContext::from_window(window.into(), cx);
        (content.unwrap(), cx)
    }

    #[gpui_kit::test]
    fn damaged_base_is_replaced_by_its_copy(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("rrm-damaged-{}", std::process::id()));
        std::fs::remove_dir_all(&home).ok();
        let (base, data) = (home.join("base/profiles.db"), home.join("data"));
        std::fs::create_dir_all(&data).unwrap();
        let markers = crate::demo::markers(50, &Categories::builtin());
        let markers = serde_json::to_vec(&markers).unwrap();
        std::fs::write(data.join("markers.json"), markers).unwrap();
        let open_base = || crate::open_tracker(&home.join("base"), &data, false);
        let mut tracker = open_base().unwrap();
        tracker.update_profile(tracker.profile.id, "Прежний", 0);
        drop(tracker);
        let copies = home.join("base/backups");
        let today = std::fs::read_dir(&copies).unwrap().next().unwrap().unwrap();
        std::fs::copy(&base, today.path()).unwrap();
        std::fs::write(&base, "испорчена").unwrap();

        let (view, mut cx) = open(&home, cx);
        let cx = &mut cx;
        cx.executor().allow_parking();
        let error = open_base().err().map(super::Trouble::Base).unwrap();
        view.update_in(cx, |this, window, cx| this.start(Err(error), window, cx));
        view.update_in(cx, |this, window, cx| {
            assert!(matches!(&this.content, Content::Damaged(Some(_))));
            this.replace_base(window, cx);
            assert!(matches!(this.content, Content::Map(_)));
        });
        cx.run_until_parked();
        view.update(cx, |this, _| {
            this.content = Content::Setup(Setup::NoGame("".into()))
        });
        cx.run_until_parked();
        assert_eq!(open_base().unwrap().profile.name, "Прежний");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[gpui_kit::test]
    fn failed_preparation_keeps_the_map_and_frees_it(cx: &mut TestAppContext) {
        let home = std::env::temp_dir().join(format!("rrm-shell-{}", std::process::id()));
        std::fs::remove_dir_all(&home).ok();
        let (game, data) = (home.join("game"), home.join("data"));
        std::fs::create_dir_all(&game).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let (view, mut cx) = open(&home, cx);
        let cx = &mut cx;
        cx.executor().allow_parking();
        let no_game = |view: &Shell| match &view.content {
            Content::Setup(Setup::NoGame(text)) => text.to_string(),
            _ => panic!("does not ask for the game"),
        };

        view.update_in(cx, |this, window, cx| this.use_game(&game, window, cx));
        assert!(
            view.update(cx, |this, _| no_game(this))
                .contains("regulation.bin")
        );

        // The answer given before the map is there waits for it in the database.
        std::fs::create_dir_all(home.join("base")).unwrap();
        view.update(cx, |this, cx| this.answer_updates(false, cx));
        assert!(!view.update(cx, |this, _| this.ask_updates));

        let markers = crate::demo::markers(50, &Categories::builtin());
        std::fs::write(
            data.join("markers.json"),
            serde_json::to_vec(&markers).unwrap(),
        )
        .unwrap();
        view.update_in(cx, |this, window, cx| this.open_map(window, cx));
        let map = view.update(cx, |this, _| match &this.content {
            Content::Map(map) => map.downgrade(),
            _ => panic!("the map did not open"),
        });
        cx.run_until_parked();
        assert!(
            map.upgrade().unwrap().update(cx, |map, _| map.outdated),
            "no manifest.json"
        );
        let answer = map.upgrade().unwrap();
        assert_eq!(answer.update(cx, |map, cx| map.updates(cx)), Some(false));
        drop(answer);

        // All the files are there, but it's not the game.
        for name in tracker_extract::missing(&game) {
            std::fs::write(game.join(name), "не игра").unwrap();
        }
        view.update_in(cx, |this, window, cx| this.use_game(&game, window, cx));
        cx.run_until_parked();
        let failed = |view: &Shell| matches!(view.content, Content::Setup(Setup::Failed(_)));
        assert!(view.update(cx, |this, _| failed(this)));
        assert!(
            map.upgrade().is_none(),
            "the old map still holds the files and the database"
        );
        assert!(data.join("markers.json").is_file());

        view.update_in(cx, |this, window, cx| this.open_map(window, cx));
        assert!(view.update(cx, |this, _| matches!(this.content, Content::Map(_))));
        // An open map holds the database: close it first, or the folder stays.
        cx.run_until_parked();
        view.update(cx, |this, _| {
            this.content = Content::Setup(Setup::NoGame("".into()))
        });
        cx.run_until_parked();
        std::fs::remove_dir_all(&home).unwrap();
    }
}
