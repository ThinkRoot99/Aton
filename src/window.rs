// SPDX-License-Identifier: GPL-3.0-or-later
//! Fereastra: lista de notițe în stânga, locul de scris în dreapta. Totul merge și cu mouse-ul
//! (butoane, clic dreapta, fișiere trase), și numai din tastatură (vezi on_key).

use crate::i18n::{quote, t};
use crate::markdown::{Highlighter, links_in_line};
use crate::store::{NoteView, Store};
use crate::text::{file_stem_for, find_matches, plain_text, search_terms};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime};

/// Cât așteaptă salvarea după ultima literă.
#[cfg(debug_assertions)]
#[path = "proba.rs"]
mod proba;

const SAVE_DELAY: Duration = Duration::from_millis(300);

const CSS: &str = "
.note-row { padding: 10px 14px; border-radius: 8px; margin: 3px 6px; }
.note-row:hover { background-color: alpha(@window_fg_color, 0.05); }
.note-row:selected { background-color: alpha(@accent_color, 0.15); }
.note-editor { font-size: 1.05rem; line-height: 1.6; background: transparent; }
.note-editor text { background: transparent; }
.snippet-label { opacity: 0.7; font-size: 0.88rem; }
.time-label { opacity: 0.5; font-size: 0.8rem; }
.pin-badge { color: @accent_color; }
.placeholder-label { font-size: 1.05rem; opacity: 0.45; }
";

/// Un rând din listă și ce arată el.
struct RowInfo {
    id: u32,
    pinned: bool,
    row: gtk::ListBoxRow,
    pin: gtk::Image,
    title: gtk::Label,
    snippet: gtk::Label,
    time: gtk::Label,
}

#[derive(Default)]
struct State {
    active: Option<u32>,
    loading: bool,
    save_source: Option<glib::SourceId>,
    highlight_source: Option<glib::SourceId>,
    rescan_source: Option<glib::SourceId>,
    dirty_lines: Option<(i32, i32)>,
    save_failed: bool,
    save_error_toast: Option<adw::Toast>,
    close_anyway: bool,
    pending_deletes: Vec<u32>,
    terms: Vec<String>,
    rows: Vec<RowInfo>,
    monitor: Option<gio::FileMonitor>,
}

pub struct Ui {
    pub window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    search: gtk::SearchEntry,
    list: gtk::ListBox,
    list_stack: gtk::Stack,
    empty: adw::StatusPage,
    empty_button: gtk::Button,
    pin_button: gtk::Button,
    text_view: gtk::TextView,
    buffer: gtk::TextBuffer,
    placeholder: gtk::Label,
    match_tag: gtk::TextTag,
    md: Highlighter,
    store: RefCell<Store>,
    st: RefCell<State>,
}

fn label(text: &str) -> String {
    crate::i18n::keys(text)
}

fn format_time(time: SystemTime) -> String {
    let secs = time.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (Ok(dt), Ok(now)) = (glib::DateTime::from_unix_local(secs as i64), glib::DateTime::now_local()) else { return String::new() };
    let day = |d: &glib::DateTime| (d.year(), d.day_of_year());
    let hm = dt.format("%H:%M").map(|s| s.to_string()).unwrap_or_default();
    if day(&dt) == day(&now) {
        format!("{}, {hm}", t("Azi", "Today"))
    } else if now.add_days(-1).is_ok_and(|y| day(&y) == day(&dt)) {
        format!("{}, {hm}", t("Ieri", "Yesterday"))
    } else {
        dt.format(t("%d.%m.%Y", "%Y-%m-%d")).map(|s| s.to_string()).unwrap_or_default()
    }
}

/// Bucata de text de sub titlu: la căutare, cea în care apare ce ai căutat.
fn snippet_for(body: &str, terms: &[String]) -> String {
    let mut part = String::new();
    let mut cut = false;
    if let Some(&(start, _)) = find_matches(body, terms).first() {
        // de la începutul rândului, dacă e aproape; altfel cu 25 de litere înainte
        let chars: Vec<char> = body.chars().collect();
        let line_start = chars[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let begin = if start - line_start <= 25 { line_start } else { start - 25 };
        part = chars[begin..].iter().take(200).collect();
        cut = begin > 0;
    }
    if part.is_empty() {
        part = body.chars().take(200).collect();
    }
    // semnele Markdown se scot înainte de „…”, ca „- ” de la începutul rândului să fie recunoscut
    let text = plain_text(&part).split_whitespace().collect::<Vec<_>>().join(" ");
    if cut { format!("…{text}") } else { text }
}

fn file_filters() -> gio::ListStore {
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    let both = gtk::FileFilter::new();
    both.set_name(Some(t("Text și Markdown", "Text and Markdown")));
    let md = gtk::FileFilter::new();
    md.set_name(Some("Markdown (.md)"));
    let txt = gtk::FileFilter::new();
    txt.set_name(Some(t("Text (.txt)", "Text (.txt)")));
    for f in [&both, &md] {
        f.add_suffix("md");
        f.add_suffix("markdown");
        f.add_mime_type("text/markdown");
    }
    for f in [&both, &txt] {
        f.add_suffix("txt");
        f.add_mime_type("text/plain");
    }
    for f in [both, md, txt] {
        filters.append(&f);
    }
    filters
}

impl Ui {
    pub fn build(app: &adw::Application, folder: PathBuf) -> Rc<Ui> {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(CSS);
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        }

        let window = adw::ApplicationWindow::builder().application(app).title("Aton").default_width(980).default_height(660).build();
        let toasts = adw::ToastOverlay::new();
        window.set_content(Some(&toasts));
        let paned = gtk::Paned::builder().orientation(gtk::Orientation::Horizontal).position(200).resize_start_child(false).shrink_start_child(false).shrink_end_child(false).build();
        toasts.set_child(Some(&paned));

        // ---------- stânga: lista ----------
        let sidebar = adw::ToolbarView::new();
        sidebar.set_size_request(170, -1);
        paned.set_start_child(Some(&sidebar));
        let header = adw::HeaderBar::builder().show_title(false).show_end_title_buttons(false).build();
        let new_button = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text(label(t("Notiță nouă (Ctrl+N)", "New note (Ctrl+N)"))).action_name("win.new-note").build();
        new_button.add_css_class("suggested-action");
        header.pack_start(&new_button);
        let menu = gio::Menu::new();
        let section = gio::Menu::new();
        section.append(Some(t("Notiță nouă", "New Note")), Some("win.new-note"));
        section.append(Some(t("Adaugă din fișiere…", "Add from Files…")), Some("win.import"));
        section.append(Some(t("Deschide dosarul cu notițe", "Open the Notes Folder")), Some("win.open-folder"));
        menu.append_section(None, &section);
        let section = gio::Menu::new();
        section.append(Some(t("Scurtături de la tastatură", "Keyboard Shortcuts")), Some("win.shortcuts"));
        section.append(Some(t("Despre Aton", "About Aton")), Some("win.about"));
        menu.append_section(None, &section);
        let menu_button = gtk::MenuButton::builder().icon_name("open-menu-symbolic").tooltip_text(t("Meniu (F10)", "Menu (F10)")).menu_model(&menu).primary(true).build();
        header.pack_end(&menu_button);
        sidebar.add_top_bar(&header);

        let search = gtk::SearchEntry::builder()
            .placeholder_text(label(t("Caută (Ctrl+F)", "Search (Ctrl+F)")))
            .search_delay(150)
            .margin_start(10)
            .margin_end(10)
            .margin_top(8)
            .margin_bottom(8)
            .build();
        sidebar.add_top_bar(&search);

        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Single).build();
        list.add_css_class("navigation-sidebar");
        list.update_property(&[gtk::accessible::Property::Label(t("Notițe", "Notes"))]);
        // dacă scrii ceva când ești în listă, scrisul merge în căutare
        search.set_key_capture_widget(Some(&list));
        let empty = adw::StatusPage::new();
        empty.add_css_class("compact");
        let empty_button = gtk::Button::builder().halign(gtk::Align::Center).build();
        empty_button.add_css_class("pill");
        empty_button.add_css_class("suggested-action");
        empty.set_child(Some(&empty_button));
        let list_stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
        list_stack.add_named(&list, Some("list"));
        list_stack.add_named(&empty, Some("empty"));
        let list_scroll = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&list_stack).build();
        sidebar.set_content(Some(&list_scroll));

        // ---------- dreapta: locul de scris ----------
        let editor = adw::ToolbarView::new();
        editor.set_size_request(320, -1);
        paned.set_end_child(Some(&editor));
        let header = adw::HeaderBar::builder().show_title(false).build();
        let pin_button = gtk::Button::builder().icon_name("view-pin-symbolic").action_name("win.pin").build();
        header.pack_start(&pin_button);
        for (icon, action, tip) in [
            ("edit-copy-symbolic", "win.copy", t("Copiază toată notița (Ctrl+Shift+C)", "Copy the whole note (Ctrl+Shift+C)")),
            ("document-save-as-symbolic", "win.export", t("Salvează o copie ca fișier (Ctrl+Shift+S)", "Save a copy as a file (Ctrl+Shift+S)")),
            ("user-trash-symbolic", "win.delete", t("Șterge notița (Ctrl+D)", "Delete the note (Ctrl+D)")),
        ] {
            header.pack_end(&gtk::Button::builder().icon_name(icon).action_name(action).tooltip_text(label(tip)).build());
        }
        editor.add_top_bar(&header);

        let text_view = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .left_margin(28)
            .right_margin(28)
            .top_margin(20)
            .bottom_margin(28)
            .pixels_below_lines(2)
            .build();
        text_view.add_css_class("note-editor");
        text_view.update_property(&[gtk::accessible::Property::Label(t("Notița", "The note"))]);
        // în meniul cu clic dreapta al textului: Anulează și Refă
        let extra = gio::Menu::new();
        extra.append(Some(t("Anulează", "Undo")), Some("text.undo"));
        extra.append(Some(t("Refă", "Redo")), Some("text.redo"));
        text_view.set_extra_menu(Some(&extra));
        let buffer = text_view.buffer();
        let md = Highlighter::new(&buffer);
        // evidențierea căutării e făcută ultima, ca să se vadă peste celelalte
        let match_tag = gtk::TextTag::builder().name("search-match").background_rgba(&gdk::RGBA::new(0.965, 0.827, 0.176, 0.45)).build();
        buffer.tag_table().add(&match_tag);
        let text_scroll = gtk::ScrolledWindow::builder().vexpand(true).hexpand(true).child(&text_view).build();
        let placeholder = gtk::Label::builder()
            .label(t("Scrie aici. Primul rând e titlul.", "Write here. The first line is the title."))
            .halign(gtk::Align::Start)
            .valign(gtk::Align::Start)
            .margin_start(30)
            .margin_top(20)
            .can_target(false)
            .build();
        placeholder.add_css_class("placeholder-label");
        let overlay = gtk::Overlay::builder().child(&text_scroll).build();
        overlay.add_overlay(&placeholder);
        editor.set_content(Some(&overlay));

        let ui = Rc::new(Ui {
            window,
            toasts,
            search,
            list,
            list_stack,
            empty,
            empty_button,
            pin_button,
            text_view,
            buffer,
            placeholder,
            match_tag,
            md,
            store: RefCell::new(Store::open(folder)),
            st: RefCell::new(State::default()),
        });
        ui.setup_actions();
        ui.connect_signals();
        ui.watch_folder();
        ui.refresh(None);
        #[cfg(debug_assertions)]
        proba::probe(&ui);
        ui
    }

    // ---------- acțiunile (butoane, meniuri, taste) ----------

    fn setup_actions(self: &Rc<Self>) {
        type Action = fn(&Rc<Ui>);
        let actions: [(&str, Action); 10] = [
            ("new-note", Ui::new_note),
            ("import", Ui::import_dialog),
            ("open-folder", Ui::open_folder),
            ("shortcuts", Ui::show_shortcuts),
            ("about", Ui::show_about),
            ("pin", Ui::toggle_pin),
            ("copy", Ui::copy_note),
            ("export", Ui::export_dialog),
            ("delete", Ui::delete_note),
            ("note-menu", Ui::selected_row_menu),
        ];
        for (name, f) in actions {
            let action = gio::SimpleAction::new(name, None);
            let ui = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(ui) = ui.upgrade() {
                    f(&ui);
                }
            });
            self.window.add_action(&action);
        }
    }

    fn set_note_actions_enabled(&self, enabled: bool) {
        for name in ["pin", "copy", "export", "delete"] {
            if let Some(a) = self.window.lookup_action(name).and_downcast::<gio::SimpleAction>() {
                a.set_enabled(enabled);
            }
        }
    }

    fn connect_signals(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        macro_rules! ui {
            () => {{
                let w = weak.clone();
                move || w.upgrade()
            }};
        }

        let get = ui!();
        self.window.connect_close_request(move |_| get().map_or(glib::Propagation::Proceed, |ui| ui.on_close()));
        let get = ui!();
        // când treci în altă fereastră, ce ai scris se salvează pe loc
        self.window.connect_is_active_notify(move |w| {
            if !w.is_active()
                && let Some(ui) = get()
            {
                ui.flush_save();
            }
        });

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let get = ui!();
        keys.connect_key_pressed(move |_, key, _, mods| get().map_or(glib::Propagation::Proceed, |ui| ui.on_key(key, mods)));
        self.window.add_controller(keys);

        let get = ui!();
        self.search.connect_search_changed(move |_| {
            if let Some(ui) = get() {
                let active = ui.st.borrow().active;
                ui.refresh(active);
            }
        });
        let get = ui!();
        self.search.connect_activate(move |_| {
            if let Some(ui) = get() {
                ui.open_from_search();
            }
        });
        let get = ui!();
        self.search.connect_stop_search(move |s| {
            // Esc: întâi golește căutarea, apoi duce în listă
            if !s.text().is_empty() {
                s.set_text("");
            } else if let Some(ui) = get() {
                ui.focus_list();
            }
        });
        let down = gtk::EventControllerKey::new();
        down.set_propagation_phase(gtk::PropagationPhase::Capture);
        let get = ui!();
        down.connect_key_pressed(move |_, key, _, _| {
            if matches!(key, gdk::Key::Down | gdk::Key::KP_Down)
                && let Some(ui) = get()
            {
                ui.focus_list();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.search.add_controller(down);

        let get = ui!();
        self.list.connect_row_selected(move |_, row| {
            if let (Some(ui), Some(row)) = (get(), row) {
                ui.on_row_selected(row);
            }
        });
        let get = ui!();
        self.list.connect_row_activated(move |_, _| {
            if let Some(ui) = get() {
                ui.focus_editor();
            }
        });
        let list_keys = gtk::EventControllerKey::new();
        let get = ui!();
        list_keys.connect_key_pressed(move |_, key, _, mods| {
            let Some(ui) = get() else { return glib::Propagation::Proceed };
            match key {
                gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::Right => ui.focus_editor(),
                gdk::Key::Delete | gdk::Key::KP_Delete => ui.delete_note(),
                gdk::Key::Menu => ui.selected_row_menu(),
                gdk::Key::F10 if mods.contains(gdk::ModifierType::SHIFT_MASK) => ui.selected_row_menu(),
                gdk::Key::Escape if !ui.search.text().is_empty() => ui.search.set_text(""),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        self.list.add_controller(list_keys);
        // clic dreapta (sau apăsare lungă pe ecran tactil) pe o notiță: meniul ei
        let right = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
        let get = ui!();
        right.connect_pressed(move |_, _, x, y| {
            if let Some(ui) = get() {
                ui.row_menu_at(x, y);
            }
        });
        self.list.add_controller(right);
        let long = gtk::GestureLongPress::builder().touch_only(true).build();
        let get = ui!();
        long.connect_pressed(move |_, x, y| {
            if let Some(ui) = get() {
                ui.row_menu_at(x, y);
            }
        });
        self.list.add_controller(long);

        let get = ui!();
        self.empty_button.connect_clicked(move |_| {
            if let Some(ui) = get() {
                if ui.search.text().is_empty() { ui.new_note() } else { ui.search.set_text("") }
            }
        });

        let text_keys = gtk::EventControllerKey::new();
        text_keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let get = ui!();
        text_keys.connect_key_pressed(move |_, key, _, mods| {
            if key == gdk::Key::Escape
                && (mods & gtk::accelerator_get_default_mod_mask()).is_empty()
                && let Some(ui) = get()
            {
                ui.focus_list();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.text_view.add_controller(text_keys);
        // Ctrl+clic pe o legătură o deschide
        let click = gtk::GestureClick::builder().button(gdk::BUTTON_PRIMARY).build();
        let get = ui!();
        click.connect_released(move |g, _, x, y| {
            if crate::i18n::primary(g.current_event_state())
                && let Some(ui) = get()
            {
                ui.open_link_at(x, y);
            }
        });
        self.text_view.add_controller(click);

        let get = ui!();
        self.buffer.connect_insert_text(move |_, iter, text| {
            if let Some(ui) = get() {
                let line = iter.line();
                ui.mark_dirty(line, line + text.matches('\n').count() as i32);
            }
        });
        let get = ui!();
        self.buffer.connect_delete_range(move |_, start, _| {
            if let Some(ui) = get() {
                ui.mark_dirty(start.line(), start.line());
            }
        });
        let get = ui!();
        self.buffer.connect_changed(move |b| {
            if let Some(ui) = get() {
                ui.on_changed(b);
            }
        });

        // fișierele text sau Markdown trase pe fereastră devin notițe
        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        drop.set_propagation_phase(gtk::PropagationPhase::Capture);
        let get = ui!();
        drop.connect_drop(move |_, value, _, _| {
            if let (Some(ui), Ok(files)) = (get(), value.get::<gdk::FileList>()) {
                ui.open_files(files.files());
            }
            true
        });
        self.window.add_controller(drop);
    }

    // ---------- tastatura ----------

    fn focus_is_editable(&self) -> bool {
        gtk::prelude::GtkWindowExt::focus(&self.window).is_some_and(|w| w.is::<gtk::Text>() || w.is::<gtk::TextView>())
    }

    fn on_key(self: &Rc<Self>, key: gdk::Key, state: gdk::ModifierType) -> glib::Propagation {
        if self.window.visible_dialog().is_some() {
            return glib::Propagation::Proceed; // „Despre” sau scurtăturile sunt deschise; tastele sunt ale lor
        }
        let mods = state & gtk::accelerator_get_default_mod_mask();
        let ctrl = crate::i18n::primary(mods) && !mods.contains(gdk::ModifierType::ALT_MASK);
        let shift = mods.contains(gdk::ModifierType::SHIFT_MASK);
        let alt_only = mods == gdk::ModifierType::ALT_MASK;
        let lower = key.to_lower();

        let step = match key {
            gdk::Key::Up | gdk::Key::KP_Up if alt_only => -1,
            gdk::Key::Down | gdk::Key::KP_Down if alt_only => 1,
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up if ctrl && !shift => -1,
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down if ctrl && !shift => 1,
            _ => 0,
        };
        if step != 0 {
            self.navigate(step);
            return glib::Propagation::Stop;
        }
        if !ctrl {
            return glib::Propagation::Proceed;
        }
        match (lower, shift) {
            (gdk::Key::n, false) => self.new_note(),
            (gdk::Key::f, false) => self.focus_search(),
            (gdk::Key::l, false) => self.focus_list(),
            (gdk::Key::p, false) => self.toggle_pin(),
            (gdk::Key::d, false) => self.delete_note(),
            (gdk::Key::o, false) => self.import_dialog(),
            (gdk::Key::q | gdk::Key::w, false) => self.window.close(),
            (gdk::Key::z, false) if !self.focus_is_editable() && !self.st.borrow().pending_deletes.is_empty() => {
                let id = *self.st.borrow().pending_deletes.last().expect("nu e goală");
                self.undo_delete(id);
            }
            (gdk::Key::c, true) => self.copy_note(),
            (gdk::Key::s, true) => self.export_dialog(),
            (gdk::Key::question | gdk::Key::slash, _) => self.show_shortcuts(),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    }

    fn focus_search(&self) {
        self.search.grab_focus();
        self.search.select_region(0, -1);
    }

    fn focus_list(&self) {
        match self.list.selected_row() {
            Some(row) => {
                row.grab_focus();
            }
            None => {
                self.search.grab_focus();
            }
        }
    }

    fn list_has_focus(&self) -> bool {
        gtk::prelude::GtkWindowExt::focus(&self.window).is_some_and(|w| w == *self.list.upcast_ref::<gtk::Widget>() || w.is_ancestor(&self.list))
    }

    /// Din listă în notiță: la primul loc găsit dacă ai căutat ceva, altfel la sfârșitul titlului.
    fn focus_editor(&self) {
        if self.st.borrow().active.is_none() {
            return;
        }
        self.text_view.grab_focus();
        let iter = self.first_match().unwrap_or_else(|| {
            let mut i = self.buffer.start_iter();
            i.forward_to_line_end();
            i
        });
        self.buffer.place_cursor(&iter);
        self.text_view.scroll_to_mark(&self.buffer.get_insert(), 0.2, false, 0.0, 0.0);
    }

    fn open_from_search(&self) {
        if self.list.selected_row().is_none()
            && let Some(first) = self.list.row_at_index(0)
        {
            self.list.select_row(Some(&first));
        }
        self.focus_editor();
    }

    fn navigate(&self, step: i32) {
        let target = match self.list.selected_row() {
            None => self.list.row_at_index(0),
            Some(row) => {
                let index = row.index() + step;
                if index >= 0 { self.list.row_at_index(index) } else { None }
            }
        };
        if let Some(target) = target {
            let had_focus = self.list_has_focus();
            self.list.select_row(Some(&target));
            if had_focus {
                target.grab_focus();
            }
        }
    }

    // ---------- mouse-ul ----------

    fn row_menu_at(self: &Rc<Self>, x: f64, y: f64) {
        if let Some(row) = self.list.row_at_y(y as i32) {
            self.show_row_menu(&row, Some((x, y)));
        }
    }

    fn selected_row_menu(self: &Rc<Self>) {
        if let Some(row) = self.list.selected_row() {
            self.show_row_menu(&row, None);
        }
    }

    fn show_row_menu(self: &Rc<Self>, row: &gtk::ListBoxRow, point: Option<(f64, f64)>) {
        self.list.select_row(Some(row));
        let pinned = self.st.borrow().rows.get(row.index() as usize).is_some_and(|r| r.pinned);
        let menu = gio::Menu::new();
        menu.append(Some(if pinned { t("Nu mai fixa sus", "Unpin") } else { t("Fixează sus", "Pin to the Top") }), Some("win.pin"));
        menu.append(Some(t("Copiază notița", "Copy the Note")), Some("win.copy"));
        menu.append(Some(t("Salvează o copie ca fișier…", "Save a Copy as a File…")), Some("win.export"));
        let section = gio::Menu::new();
        section.append(Some(t("Șterge", "Delete")), Some("win.delete"));
        menu.append_section(None, &section);
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        popover.set_has_arrow(false);
        popover.set_parent(&self.list);
        let (x, y) = point.unwrap_or_else(|| {
            row.compute_bounds(&self.list).map_or((40.0, 20.0), |b| (f64::from(b.x()) + 40.0, f64::from(b.y() + b.height() / 2.0)))
        });
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.connect_closed(|p| {
            let p = p.clone();
            glib::idle_add_local_once(move || p.unparent());
        });
        popover.popup();
    }

    fn open_link_at(&self, x: f64, y: f64) {
        let (bx, by) = self.text_view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
        let Some(iter) = self.text_view.iter_at_location(bx, by) else { return };
        let mut start = iter;
        start.set_line_offset(0);
        let mut end = iter;
        if !end.ends_line() {
            end.forward_to_line_end();
        }
        let chars: Vec<char> = self.buffer.text(&start, &end, true).chars().collect();
        let col = iter.line_offset() as usize;
        if let Some((_, _, url)) = links_in_line(&chars).into_iter().find(|(a, b, _)| *a <= col && col <= *b) {
            gtk::UriLauncher::new(&url).launch(Some(&self.window), gio::Cancellable::NONE, |_| {});
        }
    }

    // ---------- lista ----------

    pub fn refresh(self: &Rc<Self>, select: Option<u32>) {
        self.flush_save();
        let query = self.search.text().to_string();
        let terms = search_terms(&query);
        let notes = self.store.borrow_mut().notes(&query);
        let had_focus = self.list_has_focus();
        self.st.borrow_mut().terms = terms.clone();
        self.st.borrow_mut().rows.clear();
        self.list.remove_all();

        if notes.is_empty() {
            if terms.is_empty() {
                self.empty.set_icon_name(Some("document-edit-symbolic"));
                self.empty.set_title(t("Nicio notiță", "No notes"));
                self.empty.set_description(Some(&label(t("Apasă pe butonul de mai jos, pe + sau Ctrl+N.", "Press the button below, + or Ctrl+N."))));
                self.empty_button.set_label(t("Scrie o notiță", "Write a note"));
            } else {
                self.empty.set_icon_name(Some("edit-find-symbolic"));
                self.empty.set_title(t("Nimic găsit", "Nothing found"));
                self.empty.set_description(Some(t("Nicio notiță nu are tot ce ai căutat.", "No note has everything you searched for.")));
                self.empty_button.set_label(t("Golește căutarea", "Clear the search"));
            }
            self.list_stack.set_visible_child_name("empty");
            self.leave_note();
            self.show_note(None, false);
            if had_focus {
                self.search.grab_focus();
            }
            return;
        }

        self.list_stack.set_visible_child_name("list");
        let mut target = None;
        for note in &notes {
            let info = self.make_row(note, &terms);
            self.list.append(&info.row);
            if Some(note.id) == select {
                target = Some(info.row.clone());
            }
            self.st.borrow_mut().rows.push(info);
        }
        let target = target.or_else(|| self.list.row_at_index(0));
        if let Some(target) = target {
            self.list.select_row(Some(&target));
            if had_focus {
                target.grab_focus();
            }
        }
    }

    fn make_row(self: &Rc<Self>, note: &NoteView, terms: &[String]) -> RowInfo {
        let pin = gtk::Image::from_icon_name("view-pin-symbolic");
        pin.add_css_class("pin-badge");
        pin.set_tooltip_text(Some(t("Fixată sus", "Pinned to the top")));
        let title = gtk::Label::builder().halign(gtk::Align::Start).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
        title.add_css_class("heading");
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.append(&pin);
        top.append(&title);
        let snippet = gtk::Label::builder().halign(gtk::Align::Start).ellipsize(gtk::pango::EllipsizeMode::End).build();
        snippet.add_css_class("snippet-label");
        let time = gtk::Label::builder().halign(gtk::Align::End).build();
        time.add_css_class("time-label");
        let content = gtk::Box::new(gtk::Orientation::Vertical, 3);
        content.append(&top);
        content.append(&snippet);
        content.append(&time);
        let row = gtk::ListBoxRow::builder().child(&content).build();
        row.add_css_class("note-row");

        // o notiță trasă din listă (în managerul de fișiere sau alt program) lasă acolo o copie a fișierului
        let drag = gtk::DragSource::builder().actions(gdk::DragAction::COPY).build();
        let weak = Rc::downgrade(self);
        let id = note.id;
        drag.connect_prepare(move |_, _, _| {
            let ui = weak.upgrade()?;
            ui.flush_save();
            let path = ui.store.borrow().get(id)?.path?;
            let files = gdk::FileList::from_array(&[gio::File::for_path(path)]);
            Some(gdk::ContentProvider::for_value(&files.to_value()))
        });
        row.add_controller(drag);

        let info = RowInfo { id: note.id, pinned: note.pinned, row, pin, title, snippet, time };
        update_row(&info, note, terms);
        info
    }

    fn row_index(&self, id: u32) -> Option<usize> {
        self.st.borrow().rows.iter().position(|r| r.id == id)
    }

    fn on_row_selected(self: &Rc<Self>, row: &gtk::ListBoxRow) {
        let Some((id, pinned)) = self.st.borrow().rows.get(row.index() as usize).map(|r| (r.id, r.pinned)) else { return };
        if Some(id) == self.st.borrow().active {
            // aceeași notiță (după căutare sau fixare): cursorul rămâne unde era
            self.update_pin_button(pinned);
            self.highlight_matches();
            return;
        }
        self.leave_note();
        let note = self.store.borrow().get(id);
        self.show_note(note, false);
    }

    /// Înainte de a pleca de pe o notiță: se salvează, iar dacă e goală dispare din listă.
    fn leave_note(&self) {
        let Some(old) = self.st.borrow().active else { return };
        self.flush_save();
        if self.store.borrow_mut().finish(old)
            && let Some(i) = self.row_index(old)
        {
            let row = self.st.borrow().rows[i].row.clone();
            if self.list.selected_row().as_ref() != Some(&row) {
                self.st.borrow_mut().rows.remove(i);
                self.list.remove(&row);
            }
        }
    }

    /// Arată notița în dreapta; fără notiță, locul de scris e gol și oprit.
    fn show_note(&self, note: Option<NoteView>, keep_cursor: bool) {
        let cursor = self.buffer.iter_at_mark(&self.buffer.get_insert()).offset();
        {
            let mut st = self.st.borrow_mut();
            st.loading = true;
            st.active = note.as_ref().map(|n| n.id);
        }
        // încărcarea nu intră în „Anulează” (Ctrl+Z): altfel Ctrl+Z ar aduce textul notiței de dinainte
        self.buffer.begin_irreversible_action();
        self.buffer.set_text(note.as_ref().map_or("", |n| n.content.as_str()));
        self.buffer.end_irreversible_action();
        let iter = if keep_cursor { self.buffer.iter_at_offset(cursor) } else { self.buffer.start_iter() };
        self.buffer.place_cursor(&iter);
        {
            let mut st = self.st.borrow_mut();
            st.loading = false;
            st.dirty_lines = None;
        }
        let has = note.is_some();
        self.text_view.set_sensitive(has);
        self.set_note_actions_enabled(has);
        self.update_pin_button(note.as_ref().is_some_and(|n| n.pinned));
        self.placeholder.set_visible(note.as_ref().is_some_and(|n| n.content.is_empty()));
        self.md.highlight_all();
        self.highlight_matches();
        if let Some(it) = self.first_match() {
            let tv = self.text_view.clone();
            let mark = self.buffer.create_mark(None, &it, true);
            glib::idle_add_local_once(move || {
                tv.scroll_to_mark(&mark, 0.2, false, 0.0, 0.0);
            });
        }
    }

    fn highlight_matches(&self) {
        let (start, end) = self.buffer.bounds();
        self.buffer.remove_tag(&self.match_tag, &start, &end);
        let terms = self.st.borrow().terms.clone();
        if terms.is_empty() || self.st.borrow().active.is_none() {
            return;
        }
        for (a, b) in find_matches(&self.buffer_text(), &terms) {
            let (a, b) = (self.buffer.iter_at_offset(a as i32), self.buffer.iter_at_offset(b as i32));
            self.buffer.apply_tag(&self.match_tag, &a, &b);
        }
    }

    fn first_match(&self) -> Option<gtk::TextIter> {
        let mut it = self.buffer.start_iter();
        (it.has_tag(&self.match_tag) || it.forward_to_tag_toggle(Some(&self.match_tag))).then_some(it)
    }

    fn update_pin_button(&self, pinned: bool) {
        if pinned {
            self.pin_button.add_css_class("suggested-action");
            self.pin_button.set_tooltip_text(Some(&label(t("Nu mai fixa notița sus (Ctrl+P)", "Unpin the note (Ctrl+P)"))));
        } else {
            self.pin_button.remove_css_class("suggested-action");
            self.pin_button.set_tooltip_text(Some(&label(t("Fixează notița sus (Ctrl+P)", "Pin the note to the top (Ctrl+P)"))));
        }
    }

    // ---------- salvarea automată ----------

    fn buffer_text(&self) -> String {
        let (a, b) = self.buffer.bounds();
        self.buffer.text(&a, &b, true).to_string()
    }

    fn mark_dirty(&self, first: i32, last: i32) {
        let mut st = self.st.borrow_mut();
        st.dirty_lines = Some(st.dirty_lines.map_or((first, last), |(a, b)| (a.min(first), b.max(last))));
    }

    fn on_changed(self: &Rc<Self>, buffer: &gtk::TextBuffer) {
        if self.st.borrow().highlight_source.is_none() {
            let weak = Rc::downgrade(self);
            let source = glib::idle_add_local_once(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.st.borrow_mut().highlight_source = None;
                    ui.rehighlight();
                }
            });
            self.st.borrow_mut().highlight_source = Some(source);
        }
        if self.st.borrow().loading || self.st.borrow().active.is_none() {
            return;
        }
        self.placeholder.set_visible(buffer.char_count() == 0);
        self.schedule_save(SAVE_DELAY);
    }

    fn rehighlight(&self) {
        let Some((first, last)) = self.st.borrow_mut().dirty_lines.take() else { return };
        let line_text = |n: i32| {
            let a = self.buffer.iter_at_line(n).unwrap_or_else(|| self.buffer.start_iter());
            let mut b = a;
            b.forward_to_line_end();
            self.buffer.text(&a, &b, true).to_string()
        };
        let touches_code = (first..=last + 1).any(|n| {
            let l = line_text(n);
            l.contains("```") || l.contains("~~~")
        });
        if touches_code || first <= 1 || self.buffer.char_count() < 20_000 {
            self.md.highlight_all(); // notiță mică sau un bloc de cod schimbat: totul din nou
        } else {
            self.md.highlight(first - 1, last + 1); // notiță mare: doar rândurile schimbate
        }
    }

    fn schedule_save(self: &Rc<Self>, delay: Duration) {
        if let Some(old) = self.st.borrow_mut().save_source.take() {
            old.remove();
        }
        let weak = Rc::downgrade(self);
        let source = glib::timeout_add_local_once(delay, move || {
            if let Some(ui) = weak.upgrade() {
                ui.st.borrow_mut().save_source = None;
                ui.save_now();
            }
        });
        self.st.borrow_mut().save_source = Some(source);
    }

    /// Salvează pe loc ce așteaptă să fie salvat. Întoarce false dacă salvarea n-a mers.
    pub fn flush_save(&self) -> bool {
        let pending = self.st.borrow_mut().save_source.take();
        match pending {
            Some(source) => {
                source.remove();
                self.save_now()
            }
            None => !self.st.borrow().save_failed,
        }
    }

    fn save_now(&self) -> bool {
        let Some(id) = self.st.borrow().active else { return true };
        let text = self.buffer_text();
        let result = self.store.borrow_mut().update(id, &text);
        if result.is_err() {
            // se încearcă iar peste 2 secunde; textul rămâne pe ecran
            self.st.borrow_mut().save_failed = true;
            if self.st.borrow().save_error_toast.is_none() {
                let toast = self.toast(t("Notița nu s-a putut salva. Încerc din nou…", "The note could not be saved. Trying again…"), 0);
                self.st.borrow_mut().save_error_toast = Some(toast);
            }
            let ui = UI_WEAK.with(|w| w.borrow().clone());
            let source = glib::timeout_add_local_once(Duration::from_secs(2), move || {
                if let Some(ui) = ui.and_then(|w| w.upgrade()) {
                    ui.st.borrow_mut().save_source = None;
                    ui.save_now();
                }
            });
            self.st.borrow_mut().save_source = Some(source);
            return false;
        }
        let recovered = std::mem::take(&mut self.st.borrow_mut().save_failed);
        if recovered {
            self.st.borrow_mut().close_anyway = false;
            let toast = self.st.borrow_mut().save_error_toast.take();
            if let Some(toast) = toast {
                toast.dismiss();
            }
            self.toast(t("Notița s-a salvat", "The note was saved"), 3);
        }
        // rândul din listă se schimbă pe loc, fără să se refacă toată lista
        if let Some(note) = self.store.borrow().get(id) {
            let st = self.st.borrow();
            if let Some(info) = st.rows.iter().find(|r| r.id == id) {
                update_row(info, &note, &st.terms);
            }
        }
        true
    }

    fn on_close(&self) -> glib::Propagation {
        if !self.flush_save() && !self.st.borrow().close_anyway {
            // salvarea n-a mers: fereastra rămâne deschisă, ca textul să nu se piardă
            self.st.borrow_mut().close_anyway = true;
            self.toast(
                &label(t(
                    "Notița nu s-a putut salva. Copiaz-o (Ctrl+Shift+C) sau mai închide o dată ca să ieși oricum.",
                    "The note could not be saved. Copy it (Ctrl+Shift+C) or close again to quit anyway.",
                )),
                0,
            );
            return glib::Propagation::Stop;
        }
        if let Some(id) = self.st.borrow().active {
            self.store.borrow_mut().finish(id);
        }
        let pending = std::mem::take(&mut self.st.borrow_mut().pending_deletes);
        for id in pending {
            self.store.borrow_mut().commit_delete(id);
        }
        glib::Propagation::Proceed
    }

    // ---------- schimbări venite din afară (sincronizare, alt program) ----------

    fn watch_folder(self: &Rc<Self>) {
        UI_WEAK.with(|w| *w.borrow_mut() = Some(Rc::downgrade(self)));
        let folder = gio::File::for_path(&self.store.borrow().folder);
        let Ok(monitor) = folder.monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) else { return };
        let weak = Rc::downgrade(self);
        monitor.connect_changed(move |_, _, _, _| {
            let Some(ui) = weak.upgrade() else { return };
            if let Some(old) = ui.st.borrow_mut().rescan_source.take() {
                old.remove();
            }
            let w = Rc::downgrade(&ui);
            let source = glib::timeout_add_local_once(Duration::from_millis(400), move || {
                if let Some(ui) = w.upgrade() {
                    ui.st.borrow_mut().rescan_source = None;
                    ui.rescan();
                }
            });
            ui.st.borrow_mut().rescan_source = Some(source);
        });
        self.st.borrow_mut().monitor = Some(monitor);
    }

    pub fn rescan(self: &Rc<Self>) {
        let (active, dirty) = {
            let st = self.st.borrow();
            (st.active, st.save_source.is_some())
        };
        let result = self.store.borrow_mut().rescan(active, dirty);
        if !result.changed {
            return;
        }
        if result.active_content.is_some() {
            let note = active.and_then(|id| self.store.borrow().get(id));
            self.show_note(note, true);
        }
        if result.active_gone {
            self.st.borrow_mut().active = None;
        }
        let active = self.st.borrow().active;
        self.refresh(active);
    }

    // ---------- acțiuni ----------

    fn toast(&self, text: &str, timeout: u32) -> adw::Toast {
        let toast = adw::Toast::new(text);
        toast.set_timeout(timeout);
        self.toasts.add_toast(toast.clone());
        toast
    }

    fn new_note(self: &Rc<Self>) {
        let active = self.st.borrow().active;
        if let Some(id) = active
            && self.store.borrow().get(id).is_some_and(|n| n.path.is_none())
            && self.buffer_text().trim().is_empty()
        {
            self.text_view.grab_focus(); // notița nouă și goală e deja aici
            return;
        }
        self.leave_note();
        let id = self.store.borrow_mut().create();
        self.search.set_text("");
        self.refresh(Some(id));
        self.text_view.grab_focus();
    }

    fn toggle_pin(self: &Rc<Self>) {
        let Some(id) = self.st.borrow().active else { return };
        if !self.flush_save() {
            return;
        }
        if self.store.borrow_mut().toggle_pin(id).is_none() {
            self.toast(t("Scrie ceva în notiță ca s-o poți fixa", "Write something in the note to pin it"), 3);
            return;
        }
        self.refresh(Some(id));
    }

    fn delete_note(self: &Rc<Self>) {
        let Some(id) = self.st.borrow().active else { return };
        if !self.flush_save() {
            return;
        }
        let Some(note) = self.store.borrow().get(id) else { return };
        let can_undo = self.store.borrow_mut().delete(id);
        self.st.borrow_mut().active = None;
        self.refresh(None);
        self.focus_list();
        if !can_undo {
            return; // o notiță nouă și goală pur și simplu dispare
        }
        self.st.borrow_mut().pending_deletes.push(id);
        let toast = adw::Toast::new(&format!("{} {}", t("Ai șters", "Deleted"), quote(&note.title)));
        toast.set_button_label(Some(t("Anulează", "Undo")));
        toast.set_timeout(6);
        let weak = Rc::downgrade(self);
        toast.connect_button_clicked(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.undo_delete(id);
            }
        });
        let weak = Rc::downgrade(self);
        // fișierul merge la coș abia când nu mai poți anula
        toast.connect_dismissed(move |_| {
            if let Some(ui) = weak.upgrade() {
                ui.commit_delete(id);
            }
        });
        self.toasts.add_toast(toast);
    }

    fn commit_delete(&self, id: u32) {
        let pending = {
            let mut st = self.st.borrow_mut();
            let found = st.pending_deletes.iter().position(|&p| p == id);
            found.map(|i| st.pending_deletes.remove(i))
        };
        if pending.is_some() {
            self.store.borrow_mut().commit_delete(id);
        }
    }

    fn undo_delete(self: &Rc<Self>, id: u32) {
        if !self.store.borrow_mut().restore(id) {
            return;
        }
        self.st.borrow_mut().pending_deletes.retain(|&p| p != id);
        self.search.set_text("");
        self.refresh(Some(id));
        self.focus_list();
    }

    fn copy_note(self: &Rc<Self>) {
        if self.st.borrow().active.is_none() {
            return;
        }
        let text = self.buffer_text();
        if !text.trim().is_empty() {
            self.window.clipboard().set_text(&text);
            self.toast(t("Ai copiat notița", "Note copied"), 3);
        }
    }

    fn open_folder(self: &Rc<Self>) {
        let folder = gio::File::for_path(&self.store.borrow().folder);
        gtk::FileLauncher::new(Some(&folder)).launch(Some(&self.window), gio::Cancellable::NONE, |_| {});
    }

    fn export_dialog(self: &Rc<Self>) {
        let Some(id) = self.st.borrow().active else { return };
        if !self.flush_save() {
            return;
        }
        let Some(note) = self.store.borrow().get(id).filter(|n| !n.content.trim().is_empty()) else { return };
        let dialog = gtk::FileDialog::builder()
            .title(t("Salvează o copie a notiței", "Save a Copy of the Note"))
            .initial_name(format!("{}.md", file_stem_for(&note.title)))
            .filters(&file_filters())
            .build();
        let weak = Rc::downgrade(self);
        dialog.save(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let (Some(ui), Ok(file)) = (weak.upgrade(), result) else { return };
            let Some(path) = file.path() else { return };
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            match ui.store.borrow().export(id, &path) {
                Ok(()) => ui.toast(&format!("{} {name}", t("Salvată în", "Saved to")), 3),
                Err(_) => ui.toast(t("Nu am putut salva fișierul", "Could not save the file"), 4),
            };
        });
    }

    fn import_dialog(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder().title(t("Adaugă notițe din fișiere", "Add Notes from Files")).filters(&file_filters()).build();
        let weak = Rc::downgrade(self);
        dialog.open_multiple(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let (Some(ui), Ok(model)) = (weak.upgrade(), result) else { return };
            let files = (0..model.n_items()).filter_map(|i| model.item(i).and_downcast::<gio::File>()).collect();
            ui.open_files(files);
        });
    }

    /// Fișierele din dosarul notițelor se deschid; celelalte intră în Aton ca o copie.
    pub fn open_files(self: &Rc<Self>, files: Vec<gio::File>) {
        self.flush_save();
        let folder = std::fs::canonicalize(&self.store.borrow().folder).ok();
        let (mut added, mut skipped, mut last) = (Vec::new(), Vec::new(), None);
        for file in files {
            let Some(path) = file.path() else {
                skipped.push(file.basename().map(|b| b.display().to_string()).unwrap_or_default());
                continue;
            };
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let inside = path.parent().and_then(|p| std::fs::canonicalize(p).ok()) == folder;
            match self.store.borrow_mut().import(&path) {
                Some(id) => {
                    if !inside {
                        added.push(name);
                    }
                    last = Some(id);
                }
                None => skipped.push(name),
            }
        }
        if last.is_some() {
            self.search.set_text("");
            self.refresh(last);
            self.focus_list();
        }
        let mut message = match added.len() {
            0 => String::new(),
            1 => format!("{} {}", t("Ai adăugat", "Added"), added[0]),
            n => format!("{} {n} {}", t("Ai adăugat", "Added"), t("fișiere", "files")),
        };
        if !skipped.is_empty() {
            let names = skipped.iter().take(3).cloned().collect::<Vec<_>>().join(", ") + if skipped.len() > 3 { "…" } else { "" };
            let reason = if skipped.len() > 1 {
                t("nu sunt text sau sunt prea mari", "they are not text or are too big")
            } else {
                t("nu e text sau e prea mare", "it is not text or is too big")
            };
            if !message.is_empty() {
                message.push_str(". ");
            }
            message.push_str(&format!("{} {names}: {reason}.", t("Nu am adăugat", "Not added")));
        }
        if !message.is_empty() {
            self.toast(&message, 5);
        }
    }

    // ---------- scurtături și „Despre” ----------

    fn show_shortcuts(self: &Rc<Self>) {
        let dialog = adw::ShortcutsDialog::new();
        let groups: [(&str, &[(&str, &str)]); 3] = [
            (
                t("Notițe", "Notes"),
                &[
                    (t("Notiță nouă (primul rând e titlul)", "New note (the first line is the title)"), "<Primary>n"),
                    (t("Fixează notița sus sau nu", "Pin or unpin the note"), "<Primary>p"),
                    (t("Șterge notița", "Delete the note"), "<Primary>d"),
                    (t("Șterge notița (în listă)", "Delete the note (in the list)"), "Delete"),
                    (t("Adu înapoi notița ștearsă (în listă)", "Bring back the deleted note (in the list)"), "<Primary>z"),
                    (t("Copiază toată notița", "Copy the whole note"), "<Primary><Shift>c"),
                    (t("Salvează o copie ca fișier .md sau .txt", "Save a copy as a .md or .txt file"), "<Primary><Shift>s"),
                    (t("Adaugă notițe din fișiere .md sau .txt", "Add notes from .md or .txt files"), "<Primary>o"),
                ],
            ),
            (
                t("Mutare", "Moving around"),
                &[
                    (t("Notița de deasupra sau de dedesubt", "The note above or below"), "<Alt>Up <Alt>Down"),
                    (t("La fel, de oriunde", "The same, from anywhere"), "<Primary>Page_Up <Primary>Page_Down"),
                    (t("Caută", "Search"), "<Primary>f"),
                    (t("Lista de notițe", "The list of notes"), "<Primary>l"),
                    (t("Din listă sau din căutare, în notiță", "From the list or the search into the note"), "Return"),
                    (t("Din notiță în listă; în căutare, golește căutarea", "From the note to the list; in the search, clear it"), "Escape"),
                ],
            ),
            (
                t("Aplicația", "Application"),
                &[
                    (t("Meniul", "Menu"), "F10"),
                    (t("Meniul notiței (în listă)", "The note's menu (in the list)"), "Menu <Shift>F10"),
                    (t("Scurtăturile acestea", "These shortcuts"), "<Primary>question"),
                    (t("Închide Aton", "Quit Aton"), "<Primary>q"),
                ],
            ),
        ];
        for (title, items) in groups {
            let section = adw::ShortcutsSection::new(Some(title));
            for (text, accel) in items {
                section.add(adw::ShortcutsItem::new(text, accel));
            }
            dialog.add(section);
        }
        dialog.present(Some(&self.window));
    }

    fn show_about(self: &Rc<Self>) {
        let about = adw::AboutDialog::builder()
            .application_name("Aton")
            .application_icon(crate::APP_ID)
            .version(env!("CARGO_PKG_VERSION"))
            .developer_name("ThinkRoot")
            .comments(t(
                "Notițe rapide, scrise și găsite ușor. Fiecare notiță e un fișier Markdown în dosarul Aton din Documente. Construit de Claude AI, testat de ThinkRoot.",
                "Quick notes, easy to write and easy to find. Every note is a Markdown file in the Aton folder in your Documents. Built by Claude AI, tested by ThinkRoot.",
            ))
            .license_type(gtk::License::Gpl30)
            .build();
        about.present(Some(&self.window));
    }
}

fn update_row(info: &RowInfo, note: &NoteView, terms: &[String]) {
    info.pin.set_visible(note.pinned);
    info.title.set_text(&note.title);
    info.row.update_property(&[gtk::accessible::Property::Label(&note.title)]);
    let snippet = snippet_for(&note.body, terms);
    info.snippet.set_visible(!snippet.is_empty());
    info.snippet.set_text(&snippet);
    info.time.set_text(&format_time(note.modified));
}

thread_local! {
    /// Fereastra, pentru reîncercarea salvării (care pornește dintr-un loc fără Rc<Ui>).
    static UI_WEAK: RefCell<Option<std::rc::Weak<Ui>>> = const { RefCell::new(None) };
}
