// SPDX-License-Identifier: GPL-3.0-or-later
//! Aton: notițe rapide, scrise și găsite ușor. Fiecare notiță e un fișier Markdown.

mod i18n;
mod integrare;
mod markdown;
mod store;
mod text;
mod window;

use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);

/// Identitatea aplicației instalate (Flatpak, AppImage).
const APP_ID: &str = "io.github.ThinkRoot99.Aton";
/// Identitatea variantei de dezvoltare: rulează alături de Aton instalat, fără să-l atingă.
const APP_ID_DEVEL: &str = "io.github.ThinkRoot99.Aton.Devel";

thread_local! {
    static UI: RefCell<Option<Rc<window::Ui>>> = const { RefCell::new(None) };
}

fn main() -> glib::ExitCode {
    let package = is_package();
    let folder = notes_folder(package);

    // Ca AppImage, Aton își pune singur lansatorul în meniul de aplicații.
    integrare::appimage();
    let app = adw::Application::builder()
        .application_id(if package { APP_ID } else { APP_ID_DEVEL })
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .register_session(true)
        .build();
    app.connect_startup(|app| {
        gtk::Window::set_default_icon_name(APP_ID);
        // la oprirea calculatorului sau la ieșirea din sesiune, ce s-a scris se salvează
        app.connect_query_end(|_| save_all());
        // la oprirea cerută de sistem (SIGTERM, SIGINT, SIGHUP): semnalul doar ridică un steag,
        // iar Aton îl vede în cel mult 100 ms, salvează și se închide
        extern "C" fn on_signal(_: libc::c_int) {
            STOP.store(true, Ordering::SeqCst);
        }
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            // SAFETY: funcția doar scrie într-un AtomicBool, ce e voie într-un semnal
            unsafe { libc::signal(signal, on_signal as *const () as libc::sighandler_t) };
        }
        let app = app.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            if STOP.load(Ordering::SeqCst) {
                save_all();
                app.quit();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    });
    let f = folder.clone();
    app.connect_activate(move |app| {
        present(app, &f);
    });
    app.connect_open(move |app, files, _| {
        // „Deschide cu Aton” din managerul de fișiere
        let ui = present(app, &folder);
        ui.open_files(files.to_vec());
    });
    app.run()
}

/// Fereastra: o singură, adusă în față la a doua pornire.
fn present(app: &adw::Application, folder: &std::path::Path) -> Rc<window::Ui> {
    let ui = UI.with(|u| u.borrow().clone()).unwrap_or_else(|| {
        let ui = window::Ui::build(app, folder.to_path_buf());
        UI.with(|u| *u.borrow_mut() = Some(ui.clone()));
        ui
    });
    ui.window.present();
    ui
}

fn save_all() {
    if let Some(ui) = UI.with(|u| u.borrow().clone()) {
        ui.flush_save();
    }
}

/// Varianta finală: construită cu ATON_PACHET=1 (rețetele Flatpak și AppImage), rulată în Flatpak sau ca AppImage.
/// Orice altă compilare din sursă e varianta de dezvoltare, cu notițele ei, separate.
pub fn is_package() -> bool {
    option_env!("ATON_PACHET").is_some_and(|v| !v.is_empty())
        || std::path::Path::new("/.flatpak-info").exists()
        || std::env::var_os("APPIMAGE").is_some_and(|v| !v.is_empty())
}

/// Unde stau notițele: dosarul Aton din Documente pentru varianta finală; pentru varianta de dezvoltare,
/// ATON_DIR sau ~/.local/share/aton-dezvoltare, ca probele să nu atingă niciodată notițele adevărate.
fn notes_folder(package: bool) -> PathBuf {
    if let Some(d) = std::env::var_os("ATON_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    if package { store::default_folder() } else { glib::user_data_dir().join("aton-dezvoltare") }
}
