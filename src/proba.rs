// SPDX-License-Identifier: GPL-3.0-or-later
//! Doar la dezvoltare: probele fără ecran, pornite din variabile ATON_*.
//! ATON_TEST=1 încearcă pe rând ce face Aton (din tastatură, cu mouse-ul, cu fișierele) și scrie OK sau GREȘIT;
//! ATON_PNG=<fișier> face o captură a ferestrei și închide (ATON_ALEGE=<titlu> alege notița,
//! ATON_CAUTA=<text> caută, ATON_NOUA=1 face o notiță nouă, ATON_INTUNERIC=1 tema întunecată, ATON_MAXIM=1 fereastra pe tot ecranul, ATON_SCARA=2 captura de două ori mai mare).

use super::*;
use gtk::graphene;
use std::fs;

async fn wait(ms: u64) {
    glib::timeout_future(Duration::from_millis(ms)).await;
}

fn ok(name: &str, cond: bool) {
    println!("{} {name}", if cond { "OK    " } else { "GREȘIT" });
}

fn files(folder: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(folder)
        .map(|r| r.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn focus_name(ui: &Ui) -> String {
    gtk::prelude::GtkWindowExt::focus(&ui.window).map(|w| w.type_().name().to_string()).unwrap_or_default()
}

fn tags_at(ui: &Ui, offset: usize) -> Vec<String> {
    ui.buffer.iter_at_offset(offset as i32).tags().iter().filter_map(|t| t.name().map(|n| n.to_string())).collect()
}

fn titles(ui: &Ui) -> Vec<String> {
    ui.st.borrow().rows.iter().map(|r| r.title.text().to_string()).collect()
}

fn key(ui: &Rc<Ui>, key: gdk::Key, mods: gdk::ModifierType) {
    ui.on_key(key, mods);
}

fn select_title(ui: &Rc<Ui>, title: &str) {
    let row = ui.st.borrow().rows.iter().find(|r| r.title.text() == title).map(|r| r.row.clone());
    if let Some(row) = row {
        ui.list.select_row(Some(&row));
    }
}

pub(super) fn probe(ui: &Rc<Ui>) {
    if std::env::var_os("ATON_TEST").is_some() {
        let ui = ui.clone();
        glib::MainContext::default().spawn_local(async move { selftest(&ui).await });
        return;
    }
    let Some(png) = std::env::var_os("ATON_PNG") else { return };
    let ui = ui.clone();
    glib::MainContext::default().spawn_local(async move {
        if std::env::var_os("ATON_MAXIM").is_some() {
            ui.window.maximize();
        }
        if std::env::var_os("ATON_INTUNERIC").is_some() {
            adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
        }
        wait(500).await;
        if let Ok(q) = std::env::var("ATON_CAUTA") {
            ui.search.set_text(&q);
            wait(400).await;
            ui.open_from_search();
        }
        if let Ok(title) = std::env::var("ATON_ALEGE") {
            select_title(&ui, &title);
        }
        if std::env::var_os("ATON_NOUA").is_some() {
            ui.new_note();
        }
        wait(700).await;
        let (w, h) = (ui.window.width(), ui.window.height());
        let scale: f32 = std::env::var("ATON_SCARA").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
        let paintable = gtk::WidgetPaintable::new(Some(&ui.window));
        let snapshot = gtk::Snapshot::new();
        snapshot.scale(scale, scale);
        paintable.snapshot(&snapshot, f64::from(w), f64::from(h));
        if let (Some(node), Some(native)) = (snapshot.to_node(), ui.window.native()) {
            let rect = graphene::Rect::new(0.0, 0.0, w as f32 * scale, h as f32 * scale);
            let texture = native.renderer().expect("ecran").render_texture(node, Some(&rect));
            let _ = texture.save_to_png(png);
        }
        ui.window.close();
    });
}

async fn selftest(ui: &Rc<Ui>) {
    let ctrl = gdk::ModifierType::CONTROL_MASK;
    let alt = gdk::ModifierType::ALT_MASK;
    let none = gdk::ModifierType::empty();
    let folder = ui.store.borrow().folder.clone();
    wait(500).await;

    // notiță nouă: un singur loc de scris, fișierul apare abia cu text
    let n0 = files(&folder).len();
    key(ui, gdk::Key::n, ctrl);
    wait(50).await;
    ok("Ctrl+N: cursorul în text, fără fișier încă", focus_name(ui) == "GtkTextView" && files(&folder).len() == n0 && ui.placeholder.is_visible());
    ui.buffer.insert_at_cursor("Idei de cadouri\n- carte pentru **Ana**\n- *ceva* `cod`");
    wait(450).await;
    ok("primul rând e titlul, fișierul apare la salvare", files(&folder).contains(&"Idei de cadouri.md".to_string()) && titles(ui).contains(&"Idei de cadouri".to_string()) && !ui.placeholder.is_visible());
    let text = ui.buffer_text();
    let at = |s: &str| text.chars().count() - text[text.find(s).unwrap_or(0)..].chars().count();
    ok(
        "Markdown: titlu, listă, aldin, cursiv, cod",
        tags_at(ui, 0).contains(&"md-title".into())
            && tags_at(ui, at("- carte")).contains(&"md-list".into())
            && tags_at(ui, at("Ana")).contains(&"md-bold".into())
            && tags_at(ui, at("ceva")).contains(&"md-italic".into())
            && tags_at(ui, at("cod`")).contains(&"md-code".into())
    );

    // titlul schimbat: la plecare, fișierul se redenumește și rămâne fixat
    ui.buffer.set_text("Cadouri de Crăciun\n- carte");
    key(ui, gdk::Key::p, ctrl);
    wait(50).await;
    ok("Ctrl+P fixează sus", ui.st.borrow().rows.first().is_some_and(|r| r.pinned && r.title.text() == "Cadouri de Crăciun"));
    key(ui, gdk::Key::Down, alt);
    wait(50).await;
    let meta = fs::read_to_string(folder.join(".aton.json")).unwrap_or_default();
    ok(
        "la plecare, fișierul ia numele titlului și rămâne fixat",
        files(&folder).contains(&"Cadouri de Crăciun.md".to_string()) && !files(&folder).contains(&"Idei de cadouri.md".to_string()) && meta.contains("Cadouri de Crăciun.md")
    );

    // o notiță nouă lăsată goală dispare
    key(ui, gdk::Key::n, ctrl);
    wait(50).await;
    let rows = titles(ui).len();
    key(ui, gdk::Key::Down, alt);
    wait(50).await;
    ok("notița nouă lăsată goală dispare", titles(ui).len() == rows - 1);

    // Ctrl+Z după schimbarea notiței nu aduce textul celei de dinainte
    let before = ui.buffer_text();
    ui.buffer.undo();
    ok("Ctrl+Z nu aduce textul notiței de dinainte", ui.buffer_text() == before);

    // căutarea
    fs::write(folder.join("Vizită.md"), "Vizită la Ștefan\nmarți, strada Mureșului").ok();
    fs::write(folder.join("Cumpărături.md"), "Cumpărături\npâine și o carte pentru Ștefan").ok();
    wait(900).await;
    ui.search.set_text("STEFAN");
    wait(350).await;
    let found = titles(ui);
    ok("căutare fără diacritice: întâi fixate, apoi cu cuvântul în titlu", found.iter().position(|t| t == "Vizită la Ștefan") < found.iter().position(|t| t == "Cumpărături"));
    ui.search.set_text("mures strada");
    wait(350).await;
    ok("două cuvinte, în orice ordine", titles(ui) == ["Vizită la Ștefan"]);
    ui.search.grab_focus();
    ui.open_from_search();
    wait(50).await;
    let cursor = ui.buffer.iter_at_mark(&ui.buffer.get_insert()).offset() as usize;
    let t2 = ui.buffer_text();
    ok("Enter: în text, pe cuvântul găsit, evidențiat", focus_name(ui) == "GtkTextView" && cursor == t2.chars().count() - t2[t2.find("strada").unwrap_or(0)..].chars().count() && ui.first_match().is_some());
    ui.focus_list();
    wait(30).await;
    ok("Esc din text: în listă", ui.list_has_focus());
    ui.search.set_text("");
    wait(350).await;

    // mouse: clic dreapta, acțiunile butoanelor, notița trasă
    let row = ui.list.row_at_index(1).expect("al doilea rând");
    let y = row.compute_bounds(&ui.list).map_or(0.0, |b| f64::from(b.y()) + 10.0);
    ui.row_menu_at(20.0, y);
    wait(100).await;
    let popover = ui.list.last_child().and_downcast::<gtk::PopoverMenu>();
    ok("clic dreapta: alege notița și arată meniul ei", ui.list.selected_row().as_ref() == Some(&row) && popover.as_ref().is_some_and(|p| p.is_visible()));
    if let Some(p) = popover {
        p.popdown();
    }
    wait(50).await;
    ok("acțiunile notiței sunt active pentru butoane", ["pin", "copy", "export", "delete"].iter().all(|a| ui.window.lookup_action(a).is_some_and(|a| a.is_enabled())));
    let drag = row.observe_controllers().into_iter().filter_map(|c| c.ok().and_downcast::<gtk::DragSource>()).next();
    let provider = drag.and_then(|d| d.emit_by_name::<Option<gdk::ContentProvider>>("prepare", &[&1.0f64, &1.0f64]));
    ok("o notiță trasă din listă dă fișierul ei", provider.is_some_and(|p| p.formats().contains_type(gdk::FileList::static_type())));

    // ștergere amânată, anulare, coș
    fs::write(folder.join("De șters.md"), "De șters\nnimic important").ok();
    wait(900).await;
    select_title(ui, "De șters");
    wait(50).await;
    let id = ui.st.borrow().active.expect("notița aleasă");
    let path = ui.store.borrow().get(id).and_then(|n| n.path).expect("fișierul notiței");
    ui.focus_list();
    key(ui, gdk::Key::d, ctrl);
    wait(50).await;
    ok("Ctrl+D: ștearsă din listă, fișierul încă pe loc", ui.row_index(id).is_none() && path.exists() && ui.list_has_focus());
    key(ui, gdk::Key::z, ctrl);
    wait(50).await;
    ok("Ctrl+Z în listă o aduce înapoi", ui.row_index(id).is_some());
    ui.delete_note();
    ui.commit_delete(id);
    let trash = glib::user_data_dir().join("Trash/files");
    let in_trash = path.file_name().is_some_and(|n| trash.join(n).exists() || folder.join(".sterse").join(n).exists());
    ok("după ce nu mai poți anula, fișierul e la coș", !path.exists() && in_trash);

    // schimbări din afară
    fs::write(folder.join("Din telefon.md"), "# Din telefon\n\nscris pe laptop").ok();
    wait(1000).await;
    ok("un fișier nou apărut în dosar intră singur în listă", titles(ui).contains(&"Din telefon".to_string()));
    select_title(ui, "Din telefon");
    wait(50).await;
    fs::write(folder.join("Din telefon.md"), "# Din telefon\n\nschimbat în altă parte").ok();
    wait(1000).await;
    ok("notița deschisă, schimbată în altă parte, se reîncarcă", ui.buffer_text().contains("schimbat în altă parte"));
    ui.buffer.insert(&mut ui.buffer.end_iter(), " + aici");
    fs::write(folder.join("Din telefon.md"), "# Din telefon\n\nversiunea de pe laptop").ok();
    ui.rescan();
    wait(100).await;
    ok("schimbată în ambele locuri: apare o copie, nimic pierdut", files(&folder).iter().any(|f| f.contains("schimbată în altă parte") || f.contains("changed elsewhere")) && ui.buffer_text().ends_with(" + aici"));
    ui.flush_save();
    ok("…și ce ai scris aici rămâne în fișier", fs::read_to_string(folder.join("Din telefon.md")).unwrap_or_default().ends_with(" + aici"));

    // fișiere din afară („Deschide cu Aton”, trase pe fereastră)
    let outside = std::env::temp_dir().join(format!("aton-afara-{}", std::process::id()));
    let _ = fs::create_dir_all(&outside);
    fs::write(outside.join("plan.md"), "# Plan\n\npași").ok();
    let before = files(&folder).len();
    ui.open_files(vec![gio::File::for_path(outside.join("plan.md"))]);
    let active_title = |ui: &Ui| ui.st.borrow().active.and_then(|id| ui.store.borrow().get(id)).map(|n| n.title).unwrap_or_default();
    ok("deschis din afară: intră o copie", files(&folder).len() == before + 1 && active_title(ui) == "Plan");
    ui.open_files(vec![gio::File::for_path(outside.join("plan.md")), gio::File::for_path(folder.join("Cumpărături.md"))]);
    ok("deschis a doua oară sau din dosar: fără copii în plus", files(&folder).len() == before + 1 && active_title(ui) == "Cumpărături");
    let _ = fs::remove_dir_all(&outside);

    // salvarea nu merge: fereastra nu se închide; după ce merge iar, se salvează singur
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(&folder, fs::Permissions::from_mode(0o555));
    ui.buffer.insert(&mut ui.buffer.start_iter(), "X");
    ui.window.close();
    wait(100).await;
    ok("salvarea nu merge: fereastra rămâne deschisă", ui.window.is_visible());
    let _ = fs::set_permissions(&folder, fs::Permissions::from_mode(0o755));
    wait(2300).await;
    ok("după ce merge iar, se salvează singur", fs::read_to_string(folder.join("Cumpărături.md")).unwrap_or_default().starts_with('X'));

    // oprire cerută de sistem chiar după scris
    ui.buffer.insert(&mut ui.buffer.end_iter(), " ultima");
    println!("FISIER {}", folder.join("Cumpărături.md").display());
    // SAFETY: trimite procesului însuși semnalul de oprire, ca la închiderea calculatorului
    unsafe { libc::raise(libc::SIGTERM) };
    let _ = none;
}
