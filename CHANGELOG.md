# Jurnal de modificări

Modificările aduse aplicației **Aton**, cele mai noi primele.

## [Nelansat]

## [2.0.0] - 2026-12-20
- Notițe rapide pentru Linux, scrise în **Rust**, cu GTK4 și Libadwaita.
- **Un singur loc de scris**: primul rând e titlul. O notiță nouă lăsată goală dispare singură.
- **Fiecare notiță e un fișier Markdown** în dosarul `Aton` din Documente, cu numele după titlu. Notițele fixate sus sunt păstrate în `.aton.json`, în același dosar.
- **Salvare automată, fără pierderi**: la o clipă după ce te oprești din scris, pe loc când treci la altă notiță, în altă fereastră, închizi Aton sau se oprește calculatorul. Fișierele se scriu printr-un fișier temporar, ca să nu rămână niciodată pe jumătate. Dacă salvarea nu merge, Aton spune asta, încearcă din nou și nu se închide din prima.
- **Schimbări venite din afară** (alt program, sincronizare): apar singure; dacă notița s-a schimbat în ambele locuri, cealaltă variantă devine o notiță separată.
- **Căutare** fără diacritice și fără litere mari, cu mai multe cuvinte în orice ordine; notițele cu cuvintele în titlu vin primele, iar cuvintele găsite sunt evidențiate.
- **Evidențiere Markdown ușoară** (titluri, aldin, cursiv, cod, liste, citate, legături); Ctrl+clic deschide o legătură.
- **Fișiere text și Markdown**: adăugate din meniu, cu Ctrl+O, trase pe fereastră sau cu „Deschide cu Aton”; o notiță se salvează ca `.md` sau `.txt`. Fișierele vechi din Windows (cp1250) se citesc cu diacriticele corecte.
- **Ștergere cu anulare**: fișierul merge la coșul sistemului abia după ce nu mai poți anula.
- **Tot din tastatură** și **tot cu mouse-ul**: scurtături pentru fiecare acțiune (Ctrl+? le arată), clic dreapta pe o notiță, notițe trase din listă ca fișiere.
- În română sau în engleză, după limba sistemului.
- Varianta compilată din sursă e varianta de dezvoltare: alt nume în sistem și alt dosar de notițe, ca probele să nu atingă notițele adevărate.
