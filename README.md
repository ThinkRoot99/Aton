# Aton

Notițe rapide pentru Linux: scrii, se salvează singure, le găsești când ai nevoie.

Numele e „notă” citit de la coadă, ca la Lanruj („jurnal”) și Ratres („sertar”).

Aton e făcut în Rust, cu GTK4 și Libadwaita, se potrivește cu GNOME și ia singur tema deschisă sau întunecată a sistemului.

## Ce face

- **Un singur loc de scris.** Primul rând e titlul, restul e notița. Nimic de completat în plus.
- **Fiecare notiță e un fișier Markdown** în dosarul `Aton` din Documente (de exemplu `~/Documente/Aton/Lista de cumpărături.md`). Le poți deschide cu orice program, copia sau sincroniza (Syncthing, Nextcloud). Fișierul ia numele după titlu.
- **Salvare automată, fără pierderi.** Ce scrii se salvează la o clipă după ce te oprești, iar pe loc când treci la altă notiță, în altă fereastră, închizi Aton sau se oprește calculatorul. Fișierul se scrie întâi alături și abia apoi îl înlocuiește pe cel vechi, ca să nu rămână niciodată pe jumătate. Dacă salvarea nu merge (de exemplu discul e plin), Aton spune asta, încearcă din nou și nu se închide din prima.
- **Schimbări din altă parte.** Dacă o notiță se schimbă în alt program sau vine prin sincronizare, Aton o vede singur. Dacă ai schimbat-o și aici în același timp, nu se pierde nimic: varianta cealaltă apare ca notiță separată, „… (schimbată în altă parte)”.
- **Căutare care iartă.** Nu ține cont de diacritice și de litere mari („stefan” găsește „Ștefan”). Cu mai multe cuvinte, găsește notițele care le au pe toate, în orice ordine. Notițele cu cuvintele în titlu vin primele, iar în notiță cuvintele găsite sunt evidențiate.
- **Markdown arătat ușor.** Titlurile `#` sunt mai mari, `**aldin**`, `*cursiv*`, `` `cod` ``, listele, citatele `>` și legăturile se văd ca atare, dar textul rămâne text simplu. Ctrl+clic pe o legătură o deschide.
- **Notițe fixate sus**, cu butonul cu pioneză.
- **Ștergere cu anulare.** Fișierul merge la coșul sistemului abia după ce nu mai poți apăsa „Anulează” (sau Ctrl+Z).
- **Fișiere text și Markdown din afară.** Le adaugi din meniu, cu Ctrl+O, trăgându-le pe fereastră sau cu „Deschide cu Aton” din managerul de fișiere; în dosarul Aton intră o copie. Fișierele vechi din Windows, cu diacritice, se citesc corect.

## Cu mouse-ul

- Butonul **+** face o notiță nouă; butoanele de sus fixează, șterg, salvează o copie ca fișier și copiază notița.
- **Clic dreapta** pe o notiță din listă (sau apăsare lungă pe ecran tactil) arată ce poți face cu ea.
- O notiță **trasă din listă** în managerul de fișiere lasă acolo o copie a fișierului. Fișierele trase **pe fereastră** devin notițe.
- Clic dreapta în text: tăiere, copiere, lipire, „Anulează” și „Refă”.
- Meniul (☰) are și „Deschide dosarul cu notițe”.

## Numai din tastatură

Totul merge și fără mouse. Ctrl+? arată lista oricând.

| Tasta | Ce face |
|---|---|
| `Ctrl + N` | Notiță nouă |
| `Ctrl + F` | Caută |
| `Enter` | Din căutare sau din listă, în notiță (la primul cuvânt găsit) |
| `Esc` | Din notiță în listă; în căutare sau în listă, golește căutarea |
| `Alt + Sus / Jos`, `Ctrl + PgUp / PgDn` | Notița de deasupra sau de dedesubt, de oriunde |
| `Ctrl + L` | Lista de notițe |
| `Ctrl + P` | Fixează notița sus sau nu |
| `Ctrl + D`, `Delete` în listă | Șterge notița |
| `Ctrl + Z` în listă | Adu înapoi notița ștearsă |
| `Ctrl + Shift + C` | Copiază toată notița |
| `Ctrl + Shift + S` | Salvează o copie ca fișier `.md` sau `.txt` |
| `Ctrl + O` | Adaugă notițe din fișiere |
| `Meniu` sau `Shift + F10` în listă | Ce poți face cu notița |
| `F10` | Meniul |
| `Ctrl + Q` | Închide Aton |

Când ești în listă și începi să scrii, scrisul merge direct în căutare.

## Dosarul notițelor

Implicit `~/Documente/Aton` (dosarul Documente al sistemului). Altul se alege pornind Aton cu `ATON_DIR=/alt/dosar`. Notițele fixate sunt ținute minte în `.aton.json`, în același dosar. Aton e în română dacă sistemul e în română, altfel în engleză.

## Construire din sursă

Aton e scris în Rust, cu GTK4 și Libadwaita, ca Lanruj și Ratres. Are nevoie de Rust 1.97 sau mai nou și de GTK 4.18 și Libadwaita 1.8.

```bash
cargo run --release
```

Compilat așa, Aton e **varianta de dezvoltare**: are alt nume în sistem (`io.github.ThinkRoot99.Aton.Devel`) și își ține notițele în `~/.local/share/aton-dezvoltare`, ca să nu atingă niciodată notițele adevărate. Varianta finală (Flatpak, AppImage) se construiește cu `ATON_PACHET=1` și folosește dosarul `Aton` din Documente.

Probele: `cargo test` pentru căutare, fișiere și Markdown, iar `ATON_TEST=1 cargo run` (varianta de dezvoltare, cu `ATON_DIR=` un dosar de probă) încearcă pe rând, în fereastră, ce face Aton din tastatură, cu mouse-ul și cu fișierele.

## Licență

GNU General Public License v3.0 sau mai nouă (GPL-3.0-or-later). Textul întreg e în [LICENSE](LICENSE).
