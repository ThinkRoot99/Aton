// SPDX-License-Identifier: GPL-3.0-or-later
//! Notițele: câte un fișier Markdown (sau text) într-un dosar. Primul rând al fiecărei notițe e titlul ei.
//! Ce e fixat sus stă în .aton.json, în același dosar, ca să meargă împreună la sincronizare.

use crate::i18n::t;
use crate::text::{decode_text, file_stem_for, fold, search_terms, split_title};
use gtk::{gio, glib, prelude::*};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const NOTE_SUFFIXES: [&str; 3] = ["md", "markdown", "txt"];
/// Un fișier mai mare nu e o notiță.
pub const MAX_NOTE_BYTES: u64 = 5 * 1024 * 1024;
const META_FILE: &str = ".aton.json";
const TRASH_FALLBACK: &str = ".sterse";

/// O notiță, cum o vede fereastra.
#[derive(Clone, Debug)]
pub struct NoteView {
    pub id: u32,
    pub title: String,
    pub body: String,
    pub content: String,
    pub pinned: bool,
    pub modified: SystemTime,
    pub path: Option<PathBuf>,
}

struct Note {
    id: u32,
    /// None: notiță nouă, încă fără text (fișierul apare abia când are ceva în el).
    path: Option<PathBuf>,
    content: String,
    modified: SystemTime,
    /// (data, mărimea) fișierului după ultima scriere sau citire: așa se văd schimbările din afară.
    stamp: (SystemTime, u64),
    deleted: bool,
    folded: Option<(String, String)>,
}

#[derive(Default, Debug)]
pub struct Rescan {
    pub changed: bool,
    /// Textul nou al notiței deschise, dacă s-a schimbat în altă parte.
    pub active_content: Option<String>,
    pub active_gone: bool,
}

pub struct Store {
    pub folder: PathBuf,
    notes: BTreeMap<u32, Note>,
    next_id: u32,
    pinned: Vec<String>,
}

/// Scrie printr-un fișier temporar: fișierul vechi rămâne întreg până când cel nou e gata pe disc.
fn atomic_write(path: &Path, text: &str) -> std::io::Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.aton-tmp"));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
        return result;
    }
    if let Some(dir) = path.parent()
        && let Ok(d) = fs::File::open(dir)
    {
        let _ = d.sync_all();
    }
    Ok(())
}

fn stamp_of(path: &Path) -> Option<(SystemTime, u64)> {
    let m = fs::metadata(path).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn is_note_file(path: &Path) -> bool {
    let hidden = path.file_name().is_none_or(|n| n.to_string_lossy().starts_with('.'));
    let suffix = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    !hidden && NOTE_SUFFIXES.contains(&suffix.as_str()) && path.is_file()
}

impl Store {
    /// Deschide dosarul (și îl face, cu o notiță de bun venit, dacă nu există).
    pub fn open(folder: PathBuf) -> Store {
        let new_folder = !folder.exists();
        let _ = fs::create_dir_all(&folder);
        let mut store = Store { folder, notes: BTreeMap::new(), next_id: 1, pinned: Vec::new() };
        store.read_meta();
        if new_folder {
            let name = format!("{}.md", t("Bun venit în Aton", "Welcome to Aton"));
            let _ = atomic_write(&store.folder.join(name), welcome());
        }
        store.rescan(None, false);
        store
    }

    // ---------- .aton.json ----------

    fn read_meta(&mut self) {
        let Ok(text) = fs::read_to_string(self.folder.join(META_FILE)) else { return };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return };
        if let Some(list) = value.get("fixate").and_then(|v| v.as_array()) {
            self.pinned = list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
        }
    }

    fn write_meta(&self) {
        // celelalte chei, dacă le-a pus altcineva, rămân cum erau
        let path = self.folder.join(META_FILE);
        let mut value = fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .filter(serde_json::Value::is_object)
            .unwrap_or_else(|| serde_json::json!({}));
        value["fixate"] = serde_json::json!(self.pinned);
        let text = serde_json::to_string_pretty(&value).unwrap_or_default() + "\n";
        let _ = atomic_write(&path, &text);
    }

    fn is_pinned(&self, note: &Note) -> bool {
        note.path.as_ref().and_then(|p| p.file_name()).is_some_and(|n| self.pinned.iter().any(|p| **p == *n.to_string_lossy()))
    }

    // ---------- dosarul ----------

    fn new_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id - 1
    }

    pub fn by_path(&self, path: &Path) -> Option<u32> {
        self.notes.values().find(|n| n.path.as_deref() == Some(path)).map(|n| n.id)
    }

    fn note_files(&self) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(&self.folder) else { return Vec::new() };
        entries.filter_map(Result::ok).map(|e| e.path()).filter(|p| is_note_file(p)).collect()
    }

    /// Citește ce s-a schimbat în dosar (prin sincronizare sau în alt program).
    pub fn rescan(&mut self, active: Option<u32>, active_dirty: bool) -> Rescan {
        let mut result = Rescan::default();
        let mut seen = Vec::new();
        for path in self.note_files() {
            let Some(stamp) = stamp_of(&path) else { continue };
            if stamp.1 > MAX_NOTE_BYTES {
                continue;
            }
            let id = self.by_path(&path);
            if let Some(id) = id {
                seen.push(id);
                if self.notes[&id].stamp == stamp {
                    continue;
                }
            }
            let Some(text) = fs::read(&path).ok().and_then(|raw| decode_text(&raw)) else { continue };
            let Some(id) = id else {
                let id = self.new_id();
                self.notes.insert(id, Note { id, path: Some(path), content: text, modified: stamp.0, stamp, deleted: false, folded: None });
                seen.push(id);
                result.changed = true;
                continue;
            };
            let note = self.notes.get_mut(&id).expect("notița văzută mai sus");
            note.stamp = stamp;
            note.modified = stamp.0;
            if text == note.content {
                continue;
            }
            result.changed = true;
            if Some(id) == active && active_dirty {
                // schimbată și aici, și în altă parte: ce e aici rămâne, cealaltă devine o notiță separată
                let fallback = note.path.as_ref().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let suffix = note.path.as_ref().and_then(|p| p.extension()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "md".into());
                self.write_conflict_copy(&text, &fallback, &suffix);
            } else {
                note.content = text.clone();
                note.folded = None;
                if Some(id) == active {
                    result.active_content = Some(text);
                }
            }
        }
        let gone: Vec<u32> = self
            .notes
            .values()
            .filter(|n| n.path.is_some() && !n.deleted && !seen.contains(&n.id))
            .filter(|n| !(Some(n.id) == active && active_dirty)) // salvarea care urmează îl scrie la loc
            .map(|n| n.id)
            .collect();
        for id in gone {
            self.notes.remove(&id);
            result.changed = true;
            if Some(id) == active {
                result.active_gone = true;
            }
        }
        result
    }

    fn write_conflict_copy(&mut self, text: &str, fallback_stem: &str, suffix: &str) {
        let title = split_title(text).0;
        let stem = format!(
            "{} ({})",
            file_stem_for(if title.is_empty() { fallback_stem } else { &title }),
            t("schimbată în altă parte", "changed elsewhere")
        );
        let path = self.free_path(&stem, suffix, None);
        if atomic_write(&path, text).is_ok()
            && let Some(stamp) = stamp_of(&path)
        {
            let id = self.new_id();
            self.notes.insert(id, Note { id, path: Some(path), content: text.to_string(), modified: stamp.0, stamp, deleted: false, folded: None });
        }
    }

    /// Un nume liber în dosar: „Titlu.md”, altfel „Titlu 2.md”, „Titlu 3.md”…
    fn free_path(&self, stem: &str, suffix: &str, current: Option<&Path>) -> PathBuf {
        let mut candidate = self.folder.join(format!("{stem}.{suffix}"));
        let mut n = 2;
        while candidate.exists() && Some(candidate.as_path()) != current {
            candidate = self.folder.join(format!("{stem} {n}.{suffix}"));
            n += 1;
        }
        candidate
    }

    // ---------- pentru listă ----------

    fn view(&self, note: &Note) -> NoteView {
        let (title, body) = split_title(&note.content);
        NoteView {
            id: note.id,
            title: if title.is_empty() { t("Notiță nouă", "New note").to_string() } else { title },
            body: body.to_string(),
            content: note.content.clone(),
            pinned: self.is_pinned(note),
            modified: note.modified,
            path: note.path.clone(),
        }
    }

    /// Cele fixate primele, apoi după data schimbării. La căutare rămân doar cele cu toate cuvintele,
    /// iar cele care le au în titlu vin înaintea celor care le au doar în text.
    pub fn notes(&mut self, search: &str) -> Vec<NoteView> {
        let terms = search_terms(search);
        for note in self.notes.values_mut() {
            if note.folded.is_none() && !terms.is_empty() {
                note.folded = Some((fold(&split_title(&note.content).0), fold(&note.content)));
            }
        }
        let mut found: Vec<(bool, bool, SystemTime, u32)> = self
            .notes
            .values()
            .filter(|n| !n.deleted)
            .filter_map(|n| {
                let pinned = self.is_pinned(n);
                if terms.is_empty() {
                    return Some((!pinned, false, n.modified, n.id));
                }
                let (title, content) = n.folded.as_ref()?;
                terms.iter().all(|t| content.contains(t.as_str())).then(|| (!pinned, !terms.iter().all(|t| title.contains(t.as_str())), n.modified, n.id))
            })
            .collect();
        found.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(b.2.cmp(&a.2)).then(b.3.cmp(&a.3)));
        found.into_iter().map(|(_, _, _, id)| self.view(&self.notes[&id])).collect()
    }

    pub fn get(&self, id: u32) -> Option<NoteView> {
        self.notes.get(&id).filter(|n| !n.deleted).map(|n| self.view(n))
    }

    // ---------- scriere ----------

    /// O notiță nouă; fișierul apare abia când are text.
    pub fn create(&mut self) -> u32 {
        let id = self.new_id();
        let now = SystemTime::now();
        self.notes.insert(id, Note { id, path: None, content: String::new(), modified: now, stamp: (now, 0), deleted: false, folded: None });
        id
    }

    /// Salvează textul notiței în fișierul ei (și face fișierul, la prima literă).
    pub fn update(&mut self, id: u32, content: &str) -> std::io::Result<()> {
        let free = {
            let Some(note) = self.notes.get(&id) else { return Ok(()) };
            if content == note.content && (note.path.is_some() || content.trim().is_empty()) {
                return Ok(());
            }
            if note.path.is_none() && content.trim().is_empty() {
                None
            } else if note.path.is_none() {
                Some(self.free_path(&file_stem_for(&split_title(content).0), "md", None))
            } else {
                note.path.clone()
            }
        };
        let note = self.notes.get_mut(&id).expect("notița există");
        let Some(path) = free else {
            note.content = content.to_string();
            return Ok(());
        };
        atomic_write(&path, content)?;
        let stamp = stamp_of(&path).unwrap_or((SystemTime::now(), content.len() as u64));
        note.path = Some(path);
        note.content = content.to_string();
        note.modified = stamp.0;
        note.stamp = stamp;
        note.folded = None;
        Ok(())
    }

    /// Când pleci de pe o notiță: cea goală dispare, iar fișierul ia numele după titlu.
    /// Întoarce true dacă notița a dispărut.
    pub fn finish(&mut self, id: u32) -> bool {
        let Some(note) = self.notes.get(&id) else { return false };
        if note.deleted {
            return false;
        }
        if note.content.trim().is_empty() {
            if let Some(p) = &note.path
                && fs::remove_file(p).is_err()
            {
                return false;
            }
            self.notes.remove(&id);
            return true;
        }
        let Some(path) = note.path.clone() else { return false };
        let wanted = file_stem_for(&split_title(&note.content).0);
        let current = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // „Titlu 2” e numele potrivit pentru „Titlu” când „Titlu” e deja luat
        let same = current == wanted || current.strip_prefix(&wanted).and_then(|r| r.strip_prefix(' ')).is_some_and(|n| n.parse::<u32>().is_ok());
        if same {
            return false;
        }
        let suffix = path.extension().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "md".into());
        let target = self.free_path(&wanted, &suffix, Some(&path));
        if fs::rename(&path, &target).is_err() {
            return false;
        }
        let old_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let new_name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(p) = self.pinned.iter_mut().find(|p| **p == old_name) {
            *p = new_name;
            self.write_meta();
        }
        let note = self.notes.get_mut(&id).expect("notița există");
        note.stamp = stamp_of(&target).unwrap_or(note.stamp);
        note.path = Some(target);
        false
    }

    /// Fixează sau nu notița; None dacă nu are încă fișier (deci nici text).
    pub fn toggle_pin(&mut self, id: u32) -> Option<bool> {
        let name = self.notes.get(&id)?.path.as_ref()?.file_name()?.to_string_lossy().into_owned();
        let pinned = if let Some(i) = self.pinned.iter().position(|p| *p == name) {
            self.pinned.remove(i);
            false
        } else {
            self.pinned.push(name);
            true
        };
        self.write_meta();
        Some(pinned)
    }

    /// Ascunde notița; fișierul merge la coș abia la commit_delete (după ce nu mai poți anula).
    /// Întoarce true dacă notița avea fișier (deci se poate anula).
    pub fn delete(&mut self, id: u32) -> bool {
        let Some(note) = self.notes.get_mut(&id) else { return false };
        if note.path.is_none() {
            self.notes.remove(&id);
            return false;
        }
        note.deleted = true;
        true
    }

    pub fn restore(&mut self, id: u32) -> bool {
        match self.notes.get_mut(&id) {
            Some(n) if n.deleted => {
                n.deleted = false;
                true
            }
            _ => false,
        }
    }

    /// Trimite fișierul notiței șterse la coșul sistemului (sau, unde nu există coș, în .sterse/).
    pub fn commit_delete(&mut self, id: u32) {
        if !self.notes.get(&id).is_some_and(|n| n.deleted) {
            return;
        }
        let Some(note) = self.notes.remove(&id) else { return };
        let Some(path) = note.path else { return };
        if !path.exists() {
            return;
        }
        if gio::File::for_path(&path).trash(gio::Cancellable::NONE).is_err() {
            let fallback = self.folder.join(TRASH_FALLBACK);
            let _ = fs::create_dir_all(&fallback);
            if let Some(name) = path.file_name() {
                let _ = fs::rename(&path, fallback.join(name));
            }
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(i) = self.pinned.iter().position(|p| *p == name) {
            self.pinned.remove(i);
            self.write_meta();
        }
    }

    // ---------- fișiere din afară ----------

    /// Pune în dosar o copie a unui fișier text sau Markdown și o întoarce ca notiță. Dacă fișierul
    /// e deja în dosar sau există deja o notiță identică, o întoarce pe aceea.
    pub fn import(&mut self, path: &Path) -> Option<u32> {
        let canonical_folder = fs::canonicalize(&self.folder).ok();
        if path.parent().and_then(|p| fs::canonicalize(p).ok()) == canonical_folder && canonical_folder.is_some() {
            self.rescan(None, false);
            return self.by_path(&self.folder.join(path.file_name()?));
        }
        let meta = fs::metadata(path).ok()?;
        if !meta.is_file() || meta.len() > MAX_NOTE_BYTES {
            return None;
        }
        let text = decode_text(&fs::read(path).ok()?)?;
        if text.trim().is_empty() {
            return None;
        }
        if let Some(n) = self.notes.values().find(|n| !n.deleted && n.content == text) {
            return Some(n.id);
        }
        let suffix = path.extension().map(|e| e.to_string_lossy().to_lowercase()).filter(|e| NOTE_SUFFIXES.contains(&e.as_str())).unwrap_or_else(|| "md".into());
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let target = self.free_path(&file_stem_for(&stem), &suffix, None);
        atomic_write(&target, &text).ok()?;
        let stamp = stamp_of(&target)?;
        let id = self.new_id();
        self.notes.insert(id, Note { id, path: Some(target), content: text, modified: stamp.0, stamp, deleted: false, folded: None });
        Some(id)
    }

    /// Salvează o copie a notiței; în .txt, „# ” din fața titlului se scoate.
    pub fn export(&self, id: u32, target: &Path) -> std::io::Result<()> {
        let Some(note) = self.notes.get(&id) else { return Ok(()) };
        let mut text = note.content.clone();
        if target.extension().is_some_and(|e| e.eq_ignore_ascii_case("txt")) {
            let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
            if let Some(first) = lines.iter_mut().find(|l| !l.trim().is_empty()) {
                *first = first.trim().trim_start_matches('#').trim().to_string();
            }
            text = lines.join("\n");
        }
        if !text.ends_with('\n') {
            text.push('\n');
        }
        atomic_write(target, &text)
    }
}

fn welcome() -> &'static str {
    t(
        "# Bun venit în Aton\n\nAton e pentru notițe scurte, scrise repede. Primul rând e titlul.\n\n\
         - Tot ce scrii se salvează singur, literă cu literă.\n\
         - Fiecare notiță e un fișier **Markdown** în dosarul Aton din Documente.\n\
         - Căutarea nu ține cont de diacritice și de litere mari: „stefan” găsește „Ștefan”.\n\
         - Totul merge și cu mouse-ul, și numai din tastatură: Ctrl+? arată scurtăturile.\n\n\
         Poți șterge notița aceasta oricând.\n",
        "# Welcome to Aton\n\nAton is for short notes, written quickly. The first line is the title.\n\n\
         - Everything you write saves itself, letter by letter.\n\
         - Every note is a **Markdown** file in the Aton folder in your Documents.\n\
         - Search ignores accents and capital letters: \"jose\" finds \"José\".\n\
         - Everything works with the mouse, and with the keyboard alone: Ctrl+? shows the shortcuts.\n\n\
         You can delete this note any time.\n",
    )
}

/// Dosarul implicit al notițelor: „Aton” în dosarul Documente al sistemului.
pub fn default_folder() -> PathBuf {
    glib::user_special_dir(glib::UserDirectory::Documents).unwrap_or_else(|| glib::home_dir().join("Documents")).join("Aton")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aton-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn files(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d).unwrap().filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
        v.sort();
        v
    }

    #[test]
    fn notita_noua_apare_ca_fisier_si_ia_numele_titlului() {
        let d = folder("nou");
        let mut s = Store::open(d.clone());
        assert_eq!(files(&d).len(), 1, "notița de bun venit");
        let id = s.create();
        assert_eq!(files(&d).len(), 1, "fără fișier cât e goală");
        s.update(id, "Cu").unwrap();
        assert!(d.join("Cu.md").exists());
        s.update(id, "Cumpărături\n- lapte").unwrap();
        assert_eq!(s.toggle_pin(id), Some(true));
        assert!(!s.finish(id));
        assert!(d.join("Cumpărături.md").exists() && !d.join("Cu.md").exists());
        assert!(fs::read_to_string(d.join(META_FILE)).unwrap().contains("Cumpărături.md"));
        assert_eq!(s.notes("")[0].title, "Cumpărături");
        // altă notiță cu același titlu primește „ 2”, și nu se mai redenumește
        let id2 = s.create();
        s.update(id2, "Cumpărături\nalt text").unwrap();
        s.finish(id2);
        assert!(d.join("Cumpărături 2.md").exists());
        // o notiță nouă lăsată goală dispare
        let id3 = s.create();
        assert!(s.finish(id3));
        assert!(s.get(id3).is_none());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn cautarea_ordinea_si_stergerea() {
        let d = folder("cautare");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("a.md"), "Vizită la Ștefan\nmarți").unwrap();
        fs::write(d.join("b.md"), "Cumpărături\npentru Ștefan o carte").unwrap();
        fs::write(d.join("c.md"), "Altceva\nnimic").unwrap();
        let mut s = Store::open(d.clone());
        let titles: Vec<String> = s.notes("STEFAN").into_iter().map(|n| n.title).collect();
        assert_eq!(titles, ["Vizită la Ștefan", "Cumpărături"]);
        assert_eq!(s.notes("carte stefan").len(), 1);
        let id = s.by_path(&d.join("c.md")).unwrap();
        assert!(s.delete(id));
        assert_eq!(s.notes("").len(), 2);
        assert!(d.join("c.md").exists(), "fișierul rămâne până nu se mai poate anula");
        assert!(s.restore(id));
        assert_eq!(s.notes("").len(), 3);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn schimbari_din_afara_si_conflict() {
        let d = folder("afara");
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("x.md"), "X\nunu").unwrap();
        let mut s = Store::open(d.clone());
        let id = s.by_path(&d.join("x.md")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(d.join("x.md"), "X\ndoi, schimbat").unwrap();
        let r = s.rescan(Some(id), false);
        assert_eq!(r.active_content.as_deref(), Some("X\ndoi, schimbat"));
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(d.join("x.md"), "X\ntrei, de pe laptop").unwrap();
        let r = s.rescan(Some(id), true);
        assert!(r.active_content.is_none());
        assert!(files(&d).iter().any(|f| f.contains(t("schimbată în altă parte", "changed elsewhere"))));
        fs::write(d.join("nou.md"), "Nou").unwrap();
        fs::remove_file(d.join("x.md")).unwrap();
        let r = s.rescan(Some(id), false);
        assert!(r.changed && r.active_gone);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn fisiere_aduse_si_salvate() {
        let d = folder("fisiere");
        let mut s = Store::open(d.clone());
        let ext = folder("fisiere-afara");
        fs::create_dir_all(&ext).unwrap();
        fs::write(ext.join("vechi.txt"), b"Lista cu \xbaosele").unwrap();
        fs::write(ext.join("poza.png"), b"\x89PNG\0\0").unwrap();
        let id = s.import(&ext.join("vechi.txt")).unwrap();
        assert_eq!(s.get(id).unwrap().content, "Lista cu șosele");
        assert_eq!(s.import(&ext.join("vechi.txt")), Some(id), "fără copii în plus");
        assert!(s.import(&ext.join("poza.png")).is_none());
        let inside = s.by_path(&d.join("vechi.txt")).unwrap();
        assert_eq!(s.import(&d.join("vechi.txt")), Some(inside));
        let md = s.create();
        s.update(md, "# Plan\n\npași").unwrap();
        s.export(md, &ext.join("plan.txt")).unwrap();
        assert_eq!(fs::read_to_string(ext.join("plan.txt")).unwrap(), "Plan\n\npași\n");
        s.export(md, &ext.join("plan.md")).unwrap();
        assert_eq!(fs::read_to_string(ext.join("plan.md")).unwrap(), "# Plan\n\npași\n");
        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&ext);
    }
}
