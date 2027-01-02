// No console window in release; debug keeps it for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bench;
mod color_picker;
mod demo;
mod folders;
mod i18n;
mod icons;
mod left_panel;
mod map_view;
mod right_panel;
mod save_picker;
mod save_watch;
mod shell;
mod steam;
mod tiles;
mod tracker;
mod ui;
mod updates;
mod window_place;
mod workspace;

use std::path::Path;

use gpui_kit::component::{ThemeMode, TitleBar};
use gpui_kit::*;
use tracker_core::{Categories, MarkerSet, Result, Store};

use crate::{
    i18n::t,
    shell::{Shell, Trouble},
    tracker::Tracker,
};

const APP_NAME: &str = "Rusted Ring Map";
/// This gives about 10,000 markers on the surface alone.
const BENCH_MARKERS: usize = 14_300;

fn main() {
    let bench = std::env::args().any(|arg| arg == "--bench");
    let bench_dir = bench.then(|| {
        std::env::temp_dir().join(format!("rusted-ring-map-bench-{}", std::process::id()))
    });
    let folder = bench_dir.clone().unwrap_or_else(folders::own);

    let problems = i18n::load_folder(&folder.join("locales"));
    let data = folders::data();
    // Held until `main` returns.
    let lock = folders::lock(&folder);
    if lock.is_ok() {
        tracker_extract::restore(&data).ok();
        tracker_extract::clean(&data).ok();
    }
    if let Ok(base) = Store::open(&folder.join(folders::BASE))
        && let Ok(Some(language)) = base.setting("language")
    {
        i18n::set_language(&language);
    }
    let tracker = match &lock {
        Err(folders::AlreadyOpen) => Err(Trouble::AlreadyOpen),
        Ok(_) => open_tracker(&folder, &data, bench).map_err(Trouble::Base),
    };
    let tracker = tracker.map(|mut tracker| {
        if let Some(problem) = problems.into_iter().next() {
            tracker.error = Some(problem);
        }
        tracker
    });

    gpui_kit::application()
        .with_assets(ui::AppAssets)
        // On a Mac programs outlive their window, but this one has nothing to do without it.
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            gpui_kit::init(cx);
            workspace::bind_keys(cx);
            if cfg!(target_os = "macos") {
                let quit = MenuItem::action(format!("Quit {APP_NAME}"), workspace::Quit);
                cx.set_menus([Menu::new(APP_NAME).items([quit])]);
            }
            let theme = tracker.as_ref().ok().and_then(|t| t.setting("theme"));
            match theme.as_deref() {
                Some("light") => ui::set_theme(ThemeMode::Light, cx),
                // The map itself is dark, so the window is dark by default too.
                _ => ui::set_theme(ThemeMode::Dark, cx),
            }

            let (bounds, display_id) = window_place::restore(tracker.as_ref().ok(), cx);
            let options = WindowOptions {
                window_bounds: Some(bounds),
                display_id,
                titlebar: Some(TitlebarOptions {
                    title: Some(APP_NAME.into()),
                    // The app draws the title bar itself, see `Shell`.
                    ..TitleBar::title_bar_options()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Shell::new(tracker, folder, data, bench, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    if let Some(dir) = bench_dir {
        std::fs::remove_dir_all(dir).ok();
    }
}

/// Game markers; empty until the map is prepared. The ordinary
/// benchmark uses test ones: their number must stay the same.
fn load_markers(data: &Path, bench: bool, categories: &Categories) -> Result<MarkerSet> {
    if bench && !bench::real() {
        MarkerSet::from_data(demo::markers(BENCH_MARKERS, categories))
    } else if folders::has_map(data) {
        let mut markers = tracker_core::MarkerData::read(data, &i18n::current())?;
        i18n::translate_map(&mut markers);
        MarkerSet::from_data(markers)
    } else {
        Ok(MarkerSet::default())
    }
}

fn open_tracker(folder: &Path, data: &Path, bench: bool) -> Result<Tracker> {
    std::fs::create_dir_all(folder)?;
    let categories = Categories::builtin();
    let (markers, problem) = match load_markers(data, bench, &categories) {
        Ok(markers) => (markers, None),
        // The user's marks matter more: the database opens even without game markers.
        Err(e) => (MarkerSet::default(), Some(i18n::error(&e))),
    };
    // With no markers at all every quest is missing some; that case has its own message.
    let quests_hidden = !markers.all().is_empty() && !markers.quest_problems().is_empty();
    let mut tracker = Tracker::open(&folder.join(folders::BASE), markers, categories)?;
    if quests_hidden {
        tracker.error = Some(t!("error.quests"));
    }
    if let Some(detail) = problem {
        tracker.error = Some(t!("error.game_data", detail = detail));
    }
    if bench {
        tracker.change_view(|view| {
            view.show_spoilers = true;
            view.show_renewables = bench::real();
            view.hidden_categories.clear();
        });
    }
    Ok(tracker)
}
