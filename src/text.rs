// SPDX-License-Identifier: GPL-3.0-or-later
//! Textul notițelor: căutarea fără diacritice, titlul (primul rând) și citirea fișierelor.

/// O literă pentru căutare: fără semne și mică („Ș” devine „s”). None pentru semnele care se scriu
/// peste litera dinainte (diacriticele scrise separat), care nu contează la căutare.
pub fn fold_char(c: char) -> Option<char> {
    if ('\u{300}'..='\u{36f}').contains(&c) {
        return None;
    }
    if let Ok(i) = FOLD.binary_search_by(|(from, _)| from.cmp(&c)) {
        return Some(FOLD[i].1);
    }
    c.to_lowercase().next()
}

/// Textul pregătit pentru căutare.
pub fn fold(text: &str) -> String {
    text.chars().filter_map(fold_char).collect()
}

/// Cuvintele căutate; o notiță se potrivește dacă le are pe toate, în orice ordine.
pub fn search_terms(query: &str) -> Vec<String> {
    fold(query).split_whitespace().map(str::to_string).collect()
}

/// Locurile din text (în litere, nu în octeți) unde apar cuvintele căutate, în ordine.
pub fn find_matches(text: &str, terms: &[String]) -> Vec<(usize, usize)> {
    if terms.is_empty() || text.is_empty() {
        return Vec::new();
    }
    // fiecare literă păstrată, cu locul ei din textul inițial
    let folded: Vec<(char, usize)> = text.chars().enumerate().filter_map(|(i, c)| fold_char(c).map(|f| (f, i))).collect();
    let mut spans = Vec::new();
    for term in terms {
        let term: Vec<char> = term.chars().collect();
        if term.is_empty() || term.len() > folded.len() {
            continue;
        }
        let mut i = 0;
        while i + term.len() <= folded.len() {
            if folded[i..i + term.len()].iter().map(|(c, _)| c).eq(term.iter()) {
                spans.push((folded[i].1, folded[i + term.len() - 1].1 + 1));
                i += term.len();
            } else {
                i += 1;
            }
        }
    }
    spans.sort_unstable();
    spans
}

/// (titlul, restul textului): titlul e primul rând cu ceva în el, fără „#” din față.
pub fn split_title(content: &str) -> (String, &str) {
    let mut rest = content;
    while !rest.is_empty() {
        let (line, after) = match rest.find('\n') {
            Some(i) => (&rest[..i], &rest[i + 1..]),
            None => (rest, ""),
        };
        if !line.trim().is_empty() {
            return (line.trim().trim_start_matches('#').trim().to_string(), after);
        }
        rest = after;
    }
    (String::new(), "")
}

/// Numele de fișier pentru un titlu: fără semnele interzise în nume, cel mult 80 de litere.
pub fn file_stem_for(title: &str) -> String {
    let cleaned: String = title.chars().map(|c| if "\\/:*?\"<>|".contains(c) || c.is_control() { ' ' } else { c }).collect();
    let joined = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let stem: String = joined.trim_matches(|c| c == ' ' || c == '.').chars().take(80).collect();
    let stem = stem.trim_end_matches([' ', '.']).to_string();
    if stem.is_empty() { crate::i18n::t("Notiță", "Note").to_string() } else { stem }
}

/// Textul dintr-un fișier: UTF-8 sau, pentru fișierele vechi din Windows, cp1250.
/// None dacă nu e text (are octeți nuli sau octeți fără literă).
pub fn decode_text(raw: &[u8]) -> Option<String> {
    if raw.contains(&0) {
        return None;
    }
    let raw = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw);
    let text = match std::str::from_utf8(raw) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let mut s = String::with_capacity(raw.len());
            for &b in raw {
                let c = if b < 0x80 { b as char } else { char::from_u32(u32::from(CP1250[usize::from(b - 0x80)])).filter(|&c| c != '\0')? };
                // ş ţ cu sedilă devin ș ț, cum se scriu corect în română
                s.push(match c {
                    '\u{15f}' => '\u{219}',
                    '\u{163}' => '\u{21b}',
                    '\u{15e}' => '\u{218}',
                    '\u{162}' => '\u{21a}',
                    c => c,
                });
            }
            s
        }
    };
    Some(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// Textul fără semnele Markdown, pentru bucata de sub titlu din listă.
pub fn plain_text(text: &str) -> String {
    let mut out = String::new();
    for line in text.lines() {
        let line = line.trim_start();
        if line.starts_with("```") || line.starts_with("~~~") {
            continue;
        }
        let mut l = line;
        let hashes = l.len() - l.trim_start_matches('#').len();
        if (1..=6).contains(&hashes) && l[hashes..].starts_with(char::is_whitespace) {
            l = l[hashes..].trim_start();
        }
        l = l.trim_start_matches('>').trim_start();
        if let Some(rest) = l.strip_prefix(['-', '*', '+']).filter(|r| r.starts_with(' ')) {
            l = rest.trim_start();
            for b in ["[ ] ", "[x] ", "[X] "] {
                l = l.strip_prefix(b).unwrap_or(l);
            }
        } else {
            let digits = l.len() - l.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            if digits > 0 && l[digits..].starts_with(['.', ')']) && l[digits + 1..].starts_with(' ') {
                l = l[digits + 2..].trim_start();
            }
        }
        out.push_str(&strip_inline(l));
        out.push(' ');
    }
    out
}

/// Scoate `**`, `__`, `~~`, `` ` ``, `*`/`_` de cursiv și păstrează textul legăturilor.
fn strip_inline(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if (c == '*' && next == Some('*')) || (c == '_' && next == Some('_')) || (c == '~' && next == Some('~')) {
            i += 2;
            continue;
        }
        if c == '`' {
            i += 1;
            continue;
        }
        if c == '[' {
            // [text](adresă) devine „text”
            if let Some(close) = chars[i + 1..].iter().position(|&x| x == ']').map(|p| p + i + 1)
                && chars.get(close + 1) == Some(&'(')
                && let Some(end) = chars[close + 2..].iter().position(|&x| x == ')').map(|p| p + close + 2)
            {
                out.extend(&chars[i + 1..close]);
                i = end + 1;
                continue;
            }
        }
        if c == '*' || c == '_' {
            let prev_word = i > 0 && chars[i - 1].is_alphanumeric();
            let next_word = next.is_some_and(char::is_alphanumeric);
            // un semn de cursiv lipit de text pe o singură parte; „snake_case” rămâne
            if prev_word != next_word {
                i += 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Literele cu semne (diacritice, accente) și litera simplă în care se transformă la căutare.
pub const FOLD: &[(char, char)] = &[
    ('\u{c0}', '\u{61}'), ('\u{c1}', '\u{61}'), ('\u{c2}', '\u{61}'), ('\u{c3}', '\u{61}'), ('\u{c4}', '\u{61}'), ('\u{c5}', '\u{61}'),
    ('\u{c7}', '\u{63}'), ('\u{c8}', '\u{65}'), ('\u{c9}', '\u{65}'), ('\u{ca}', '\u{65}'), ('\u{cb}', '\u{65}'), ('\u{cc}', '\u{69}'),
    ('\u{cd}', '\u{69}'), ('\u{ce}', '\u{69}'), ('\u{cf}', '\u{69}'), ('\u{d1}', '\u{6e}'), ('\u{d2}', '\u{6f}'), ('\u{d3}', '\u{6f}'),
    ('\u{d4}', '\u{6f}'), ('\u{d5}', '\u{6f}'), ('\u{d6}', '\u{6f}'), ('\u{d9}', '\u{75}'), ('\u{da}', '\u{75}'), ('\u{db}', '\u{75}'),
    ('\u{dc}', '\u{75}'), ('\u{dd}', '\u{79}'), ('\u{df}', '\u{73}'), ('\u{e0}', '\u{61}'), ('\u{e1}', '\u{61}'), ('\u{e2}', '\u{61}'),
    ('\u{e3}', '\u{61}'), ('\u{e4}', '\u{61}'), ('\u{e5}', '\u{61}'), ('\u{e7}', '\u{63}'), ('\u{e8}', '\u{65}'), ('\u{e9}', '\u{65}'),
    ('\u{ea}', '\u{65}'), ('\u{eb}', '\u{65}'), ('\u{ec}', '\u{69}'), ('\u{ed}', '\u{69}'), ('\u{ee}', '\u{69}'), ('\u{ef}', '\u{69}'),
    ('\u{f1}', '\u{6e}'), ('\u{f2}', '\u{6f}'), ('\u{f3}', '\u{6f}'), ('\u{f4}', '\u{6f}'), ('\u{f5}', '\u{6f}'), ('\u{f6}', '\u{6f}'),
    ('\u{f9}', '\u{75}'), ('\u{fa}', '\u{75}'), ('\u{fb}', '\u{75}'), ('\u{fc}', '\u{75}'), ('\u{fd}', '\u{79}'), ('\u{ff}', '\u{79}'),
    ('\u{100}', '\u{61}'), ('\u{101}', '\u{61}'), ('\u{102}', '\u{61}'), ('\u{103}', '\u{61}'), ('\u{104}', '\u{61}'), ('\u{105}', '\u{61}'),
    ('\u{106}', '\u{63}'), ('\u{107}', '\u{63}'), ('\u{108}', '\u{63}'), ('\u{109}', '\u{63}'), ('\u{10a}', '\u{63}'), ('\u{10b}', '\u{63}'),
    ('\u{10c}', '\u{63}'), ('\u{10d}', '\u{63}'), ('\u{10e}', '\u{64}'), ('\u{10f}', '\u{64}'), ('\u{112}', '\u{65}'), ('\u{113}', '\u{65}'),
    ('\u{114}', '\u{65}'), ('\u{115}', '\u{65}'), ('\u{116}', '\u{65}'), ('\u{117}', '\u{65}'), ('\u{118}', '\u{65}'), ('\u{119}', '\u{65}'),
    ('\u{11a}', '\u{65}'), ('\u{11b}', '\u{65}'), ('\u{11c}', '\u{67}'), ('\u{11d}', '\u{67}'), ('\u{11e}', '\u{67}'), ('\u{11f}', '\u{67}'),
    ('\u{120}', '\u{67}'), ('\u{121}', '\u{67}'), ('\u{122}', '\u{67}'), ('\u{123}', '\u{67}'), ('\u{124}', '\u{68}'), ('\u{125}', '\u{68}'),
    ('\u{128}', '\u{69}'), ('\u{129}', '\u{69}'), ('\u{12a}', '\u{69}'), ('\u{12b}', '\u{69}'), ('\u{12c}', '\u{69}'), ('\u{12d}', '\u{69}'),
    ('\u{12e}', '\u{69}'), ('\u{12f}', '\u{69}'), ('\u{130}', '\u{69}'), ('\u{134}', '\u{6a}'), ('\u{135}', '\u{6a}'), ('\u{136}', '\u{6b}'),
    ('\u{137}', '\u{6b}'), ('\u{139}', '\u{6c}'), ('\u{13a}', '\u{6c}'), ('\u{13b}', '\u{6c}'), ('\u{13c}', '\u{6c}'), ('\u{13d}', '\u{6c}'),
    ('\u{13e}', '\u{6c}'), ('\u{143}', '\u{6e}'), ('\u{144}', '\u{6e}'), ('\u{145}', '\u{6e}'), ('\u{146}', '\u{6e}'), ('\u{147}', '\u{6e}'),
    ('\u{148}', '\u{6e}'), ('\u{149}', '\u{2bc}'), ('\u{14c}', '\u{6f}'), ('\u{14d}', '\u{6f}'), ('\u{14e}', '\u{6f}'), ('\u{14f}', '\u{6f}'),
    ('\u{150}', '\u{6f}'), ('\u{151}', '\u{6f}'), ('\u{154}', '\u{72}'), ('\u{155}', '\u{72}'), ('\u{156}', '\u{72}'), ('\u{157}', '\u{72}'),
    ('\u{158}', '\u{72}'), ('\u{159}', '\u{72}'), ('\u{15a}', '\u{73}'), ('\u{15b}', '\u{73}'), ('\u{15c}', '\u{73}'), ('\u{15d}', '\u{73}'),
    ('\u{15e}', '\u{73}'), ('\u{15f}', '\u{73}'), ('\u{160}', '\u{73}'), ('\u{161}', '\u{73}'), ('\u{162}', '\u{74}'), ('\u{163}', '\u{74}'),
    ('\u{164}', '\u{74}'), ('\u{165}', '\u{74}'), ('\u{168}', '\u{75}'), ('\u{169}', '\u{75}'), ('\u{16a}', '\u{75}'), ('\u{16b}', '\u{75}'),
    ('\u{16c}', '\u{75}'), ('\u{16d}', '\u{75}'), ('\u{16e}', '\u{75}'), ('\u{16f}', '\u{75}'), ('\u{170}', '\u{75}'), ('\u{171}', '\u{75}'),
    ('\u{172}', '\u{75}'), ('\u{173}', '\u{75}'), ('\u{174}', '\u{77}'), ('\u{175}', '\u{77}'), ('\u{176}', '\u{79}'), ('\u{177}', '\u{79}'),
    ('\u{178}', '\u{79}'), ('\u{179}', '\u{7a}'), ('\u{17a}', '\u{7a}'), ('\u{17b}', '\u{7a}'), ('\u{17c}', '\u{7a}'), ('\u{17d}', '\u{7a}'),
    ('\u{17e}', '\u{7a}'), ('\u{17f}', '\u{73}'), ('\u{1a0}', '\u{6f}'), ('\u{1a1}', '\u{6f}'), ('\u{1af}', '\u{75}'), ('\u{1b0}', '\u{75}'),
    ('\u{1cd}', '\u{61}'), ('\u{1ce}', '\u{61}'), ('\u{1cf}', '\u{69}'), ('\u{1d0}', '\u{69}'), ('\u{1d1}', '\u{6f}'), ('\u{1d2}', '\u{6f}'),
    ('\u{1d3}', '\u{75}'), ('\u{1d4}', '\u{75}'), ('\u{1d5}', '\u{75}'), ('\u{1d6}', '\u{75}'), ('\u{1d7}', '\u{75}'), ('\u{1d8}', '\u{75}'),
    ('\u{1d9}', '\u{75}'), ('\u{1da}', '\u{75}'), ('\u{1db}', '\u{75}'), ('\u{1dc}', '\u{75}'), ('\u{1de}', '\u{61}'), ('\u{1df}', '\u{61}'),
    ('\u{1e0}', '\u{61}'), ('\u{1e1}', '\u{61}'), ('\u{1e2}', '\u{e6}'), ('\u{1e3}', '\u{e6}'), ('\u{1e6}', '\u{67}'), ('\u{1e7}', '\u{67}'),
    ('\u{1e8}', '\u{6b}'), ('\u{1e9}', '\u{6b}'), ('\u{1ea}', '\u{6f}'), ('\u{1eb}', '\u{6f}'), ('\u{1ec}', '\u{6f}'), ('\u{1ed}', '\u{6f}'),
    ('\u{1ee}', '\u{292}'), ('\u{1ef}', '\u{292}'), ('\u{1f0}', '\u{6a}'), ('\u{1f4}', '\u{67}'), ('\u{1f5}', '\u{67}'), ('\u{1f8}', '\u{6e}'),
    ('\u{1f9}', '\u{6e}'), ('\u{1fa}', '\u{61}'), ('\u{1fb}', '\u{61}'), ('\u{1fc}', '\u{e6}'), ('\u{1fd}', '\u{e6}'), ('\u{1fe}', '\u{f8}'),
    ('\u{1ff}', '\u{f8}'), ('\u{200}', '\u{61}'), ('\u{201}', '\u{61}'), ('\u{202}', '\u{61}'), ('\u{203}', '\u{61}'), ('\u{204}', '\u{65}'),
    ('\u{205}', '\u{65}'), ('\u{206}', '\u{65}'), ('\u{207}', '\u{65}'), ('\u{208}', '\u{69}'), ('\u{209}', '\u{69}'), ('\u{20a}', '\u{69}'),
    ('\u{20b}', '\u{69}'), ('\u{20c}', '\u{6f}'), ('\u{20d}', '\u{6f}'), ('\u{20e}', '\u{6f}'), ('\u{20f}', '\u{6f}'), ('\u{210}', '\u{72}'),
    ('\u{211}', '\u{72}'), ('\u{212}', '\u{72}'), ('\u{213}', '\u{72}'), ('\u{214}', '\u{75}'), ('\u{215}', '\u{75}'), ('\u{216}', '\u{75}'),
    ('\u{217}', '\u{75}'), ('\u{218}', '\u{73}'), ('\u{219}', '\u{73}'), ('\u{21a}', '\u{74}'), ('\u{21b}', '\u{74}'), ('\u{21e}', '\u{68}'),
    ('\u{21f}', '\u{68}'), ('\u{226}', '\u{61}'), ('\u{227}', '\u{61}'), ('\u{228}', '\u{65}'), ('\u{229}', '\u{65}'), ('\u{22a}', '\u{6f}'),
    ('\u{22b}', '\u{6f}'), ('\u{22c}', '\u{6f}'), ('\u{22d}', '\u{6f}'), ('\u{22e}', '\u{6f}'), ('\u{22f}', '\u{6f}'), ('\u{230}', '\u{6f}'),
    ('\u{231}', '\u{6f}'), ('\u{232}', '\u{79}'), ('\u{233}', '\u{79}'), ('\u{374}', '\u{2b9}'), ('\u{386}', '\u{3b1}'), ('\u{388}', '\u{3b5}'),
    ('\u{389}', '\u{3b7}'), ('\u{38a}', '\u{3b9}'), ('\u{38c}', '\u{3bf}'), ('\u{38e}', '\u{3c5}'), ('\u{38f}', '\u{3c9}'), ('\u{390}', '\u{3b9}'),
    ('\u{3aa}', '\u{3b9}'), ('\u{3ab}', '\u{3c5}'), ('\u{3ac}', '\u{3b1}'), ('\u{3ad}', '\u{3b5}'), ('\u{3ae}', '\u{3b7}'), ('\u{3af}', '\u{3b9}'),
    ('\u{3b0}', '\u{3c5}'), ('\u{3c2}', '\u{3c3}'), ('\u{3ca}', '\u{3b9}'), ('\u{3cb}', '\u{3c5}'), ('\u{3cc}', '\u{3bf}'), ('\u{3cd}', '\u{3c5}'),
    ('\u{3ce}', '\u{3c9}'), ('\u{400}', '\u{435}'), ('\u{401}', '\u{435}'), ('\u{403}', '\u{433}'), ('\u{407}', '\u{456}'), ('\u{40c}', '\u{43a}'),
    ('\u{40d}', '\u{438}'), ('\u{40e}', '\u{443}'), ('\u{419}', '\u{438}'), ('\u{439}', '\u{438}'), ('\u{450}', '\u{435}'), ('\u{451}', '\u{435}'),
    ('\u{453}', '\u{433}'), ('\u{457}', '\u{456}'), ('\u{45c}', '\u{43a}'), ('\u{45d}', '\u{438}'), ('\u{45e}', '\u{443}'), ('\u{1e00}', '\u{61}'),
    ('\u{1e01}', '\u{61}'), ('\u{1e02}', '\u{62}'), ('\u{1e03}', '\u{62}'), ('\u{1e04}', '\u{62}'), ('\u{1e05}', '\u{62}'), ('\u{1e06}', '\u{62}'),
    ('\u{1e07}', '\u{62}'), ('\u{1e08}', '\u{63}'), ('\u{1e09}', '\u{63}'), ('\u{1e0a}', '\u{64}'), ('\u{1e0b}', '\u{64}'), ('\u{1e0c}', '\u{64}'),
    ('\u{1e0d}', '\u{64}'), ('\u{1e0e}', '\u{64}'), ('\u{1e0f}', '\u{64}'), ('\u{1e10}', '\u{64}'), ('\u{1e11}', '\u{64}'), ('\u{1e12}', '\u{64}'),
    ('\u{1e13}', '\u{64}'), ('\u{1e14}', '\u{65}'), ('\u{1e15}', '\u{65}'), ('\u{1e16}', '\u{65}'), ('\u{1e17}', '\u{65}'), ('\u{1e18}', '\u{65}'),
    ('\u{1e19}', '\u{65}'), ('\u{1e1a}', '\u{65}'), ('\u{1e1b}', '\u{65}'), ('\u{1e1c}', '\u{65}'), ('\u{1e1d}', '\u{65}'), ('\u{1e1e}', '\u{66}'),
    ('\u{1e1f}', '\u{66}'), ('\u{1e20}', '\u{67}'), ('\u{1e21}', '\u{67}'), ('\u{1e22}', '\u{68}'), ('\u{1e23}', '\u{68}'), ('\u{1e24}', '\u{68}'),
    ('\u{1e25}', '\u{68}'), ('\u{1e26}', '\u{68}'), ('\u{1e27}', '\u{68}'), ('\u{1e28}', '\u{68}'), ('\u{1e29}', '\u{68}'), ('\u{1e2a}', '\u{68}'),
    ('\u{1e2b}', '\u{68}'), ('\u{1e2c}', '\u{69}'), ('\u{1e2d}', '\u{69}'), ('\u{1e2e}', '\u{69}'), ('\u{1e2f}', '\u{69}'), ('\u{1e30}', '\u{6b}'),
    ('\u{1e31}', '\u{6b}'), ('\u{1e32}', '\u{6b}'), ('\u{1e33}', '\u{6b}'), ('\u{1e34}', '\u{6b}'), ('\u{1e35}', '\u{6b}'), ('\u{1e36}', '\u{6c}'),
    ('\u{1e37}', '\u{6c}'), ('\u{1e38}', '\u{6c}'), ('\u{1e39}', '\u{6c}'), ('\u{1e3a}', '\u{6c}'), ('\u{1e3b}', '\u{6c}'), ('\u{1e3c}', '\u{6c}'),
    ('\u{1e3d}', '\u{6c}'), ('\u{1e3e}', '\u{6d}'), ('\u{1e3f}', '\u{6d}'), ('\u{1e40}', '\u{6d}'), ('\u{1e41}', '\u{6d}'), ('\u{1e42}', '\u{6d}'),
    ('\u{1e43}', '\u{6d}'), ('\u{1e44}', '\u{6e}'), ('\u{1e45}', '\u{6e}'), ('\u{1e46}', '\u{6e}'), ('\u{1e47}', '\u{6e}'), ('\u{1e48}', '\u{6e}'),
    ('\u{1e49}', '\u{6e}'), ('\u{1e4a}', '\u{6e}'), ('\u{1e4b}', '\u{6e}'), ('\u{1e4c}', '\u{6f}'), ('\u{1e4d}', '\u{6f}'), ('\u{1e4e}', '\u{6f}'),
    ('\u{1e4f}', '\u{6f}'), ('\u{1e50}', '\u{6f}'), ('\u{1e51}', '\u{6f}'), ('\u{1e52}', '\u{6f}'), ('\u{1e53}', '\u{6f}'), ('\u{1e54}', '\u{70}'),
    ('\u{1e55}', '\u{70}'), ('\u{1e56}', '\u{70}'), ('\u{1e57}', '\u{70}'), ('\u{1e58}', '\u{72}'), ('\u{1e59}', '\u{72}'), ('\u{1e5a}', '\u{72}'),
    ('\u{1e5b}', '\u{72}'), ('\u{1e5c}', '\u{72}'), ('\u{1e5d}', '\u{72}'), ('\u{1e5e}', '\u{72}'), ('\u{1e5f}', '\u{72}'), ('\u{1e60}', '\u{73}'),
    ('\u{1e61}', '\u{73}'), ('\u{1e62}', '\u{73}'), ('\u{1e63}', '\u{73}'), ('\u{1e64}', '\u{73}'), ('\u{1e65}', '\u{73}'), ('\u{1e66}', '\u{73}'),
    ('\u{1e67}', '\u{73}'), ('\u{1e68}', '\u{73}'), ('\u{1e69}', '\u{73}'), ('\u{1e6a}', '\u{74}'), ('\u{1e6b}', '\u{74}'), ('\u{1e6c}', '\u{74}'),
    ('\u{1e6d}', '\u{74}'), ('\u{1e6e}', '\u{74}'), ('\u{1e6f}', '\u{74}'), ('\u{1e70}', '\u{74}'), ('\u{1e71}', '\u{74}'), ('\u{1e72}', '\u{75}'),
    ('\u{1e73}', '\u{75}'), ('\u{1e74}', '\u{75}'), ('\u{1e75}', '\u{75}'), ('\u{1e76}', '\u{75}'), ('\u{1e77}', '\u{75}'), ('\u{1e78}', '\u{75}'),
    ('\u{1e79}', '\u{75}'), ('\u{1e7a}', '\u{75}'), ('\u{1e7b}', '\u{75}'), ('\u{1e7c}', '\u{76}'), ('\u{1e7d}', '\u{76}'), ('\u{1e7e}', '\u{76}'),
    ('\u{1e7f}', '\u{76}'), ('\u{1e80}', '\u{77}'), ('\u{1e81}', '\u{77}'), ('\u{1e82}', '\u{77}'), ('\u{1e83}', '\u{77}'), ('\u{1e84}', '\u{77}'),
    ('\u{1e85}', '\u{77}'), ('\u{1e86}', '\u{77}'), ('\u{1e87}', '\u{77}'), ('\u{1e88}', '\u{77}'), ('\u{1e89}', '\u{77}'), ('\u{1e8a}', '\u{78}'),
    ('\u{1e8b}', '\u{78}'), ('\u{1e8c}', '\u{78}'), ('\u{1e8d}', '\u{78}'), ('\u{1e8e}', '\u{79}'), ('\u{1e8f}', '\u{79}'), ('\u{1e90}', '\u{7a}'),
    ('\u{1e91}', '\u{7a}'), ('\u{1e92}', '\u{7a}'), ('\u{1e93}', '\u{7a}'), ('\u{1e94}', '\u{7a}'), ('\u{1e95}', '\u{7a}'), ('\u{1e96}', '\u{68}'),
    ('\u{1e97}', '\u{74}'), ('\u{1e98}', '\u{77}'), ('\u{1e99}', '\u{79}'), ('\u{1e9a}', '\u{61}'), ('\u{1e9b}', '\u{73}'), ('\u{1e9e}', '\u{73}'),
    ('\u{1ea0}', '\u{61}'), ('\u{1ea1}', '\u{61}'), ('\u{1ea2}', '\u{61}'), ('\u{1ea3}', '\u{61}'), ('\u{1ea4}', '\u{61}'), ('\u{1ea5}', '\u{61}'),
    ('\u{1ea6}', '\u{61}'), ('\u{1ea7}', '\u{61}'), ('\u{1ea8}', '\u{61}'), ('\u{1ea9}', '\u{61}'), ('\u{1eaa}', '\u{61}'), ('\u{1eab}', '\u{61}'),
    ('\u{1eac}', '\u{61}'), ('\u{1ead}', '\u{61}'), ('\u{1eae}', '\u{61}'), ('\u{1eaf}', '\u{61}'), ('\u{1eb0}', '\u{61}'), ('\u{1eb1}', '\u{61}'),
    ('\u{1eb2}', '\u{61}'), ('\u{1eb3}', '\u{61}'), ('\u{1eb4}', '\u{61}'), ('\u{1eb5}', '\u{61}'), ('\u{1eb6}', '\u{61}'), ('\u{1eb7}', '\u{61}'),
    ('\u{1eb8}', '\u{65}'), ('\u{1eb9}', '\u{65}'), ('\u{1eba}', '\u{65}'), ('\u{1ebb}', '\u{65}'), ('\u{1ebc}', '\u{65}'), ('\u{1ebd}', '\u{65}'),
    ('\u{1ebe}', '\u{65}'), ('\u{1ebf}', '\u{65}'), ('\u{1ec0}', '\u{65}'), ('\u{1ec1}', '\u{65}'), ('\u{1ec2}', '\u{65}'), ('\u{1ec3}', '\u{65}'),
    ('\u{1ec4}', '\u{65}'), ('\u{1ec5}', '\u{65}'), ('\u{1ec6}', '\u{65}'), ('\u{1ec7}', '\u{65}'), ('\u{1ec8}', '\u{69}'), ('\u{1ec9}', '\u{69}'),
    ('\u{1eca}', '\u{69}'), ('\u{1ecb}', '\u{69}'), ('\u{1ecc}', '\u{6f}'), ('\u{1ecd}', '\u{6f}'), ('\u{1ece}', '\u{6f}'), ('\u{1ecf}', '\u{6f}'),
    ('\u{1ed0}', '\u{6f}'), ('\u{1ed1}', '\u{6f}'), ('\u{1ed2}', '\u{6f}'), ('\u{1ed3}', '\u{6f}'), ('\u{1ed4}', '\u{6f}'), ('\u{1ed5}', '\u{6f}'),
    ('\u{1ed6}', '\u{6f}'), ('\u{1ed7}', '\u{6f}'), ('\u{1ed8}', '\u{6f}'), ('\u{1ed9}', '\u{6f}'), ('\u{1eda}', '\u{6f}'), ('\u{1edb}', '\u{6f}'),
    ('\u{1edc}', '\u{6f}'), ('\u{1edd}', '\u{6f}'), ('\u{1ede}', '\u{6f}'), ('\u{1edf}', '\u{6f}'), ('\u{1ee0}', '\u{6f}'), ('\u{1ee1}', '\u{6f}'),
    ('\u{1ee2}', '\u{6f}'), ('\u{1ee3}', '\u{6f}'), ('\u{1ee4}', '\u{75}'), ('\u{1ee5}', '\u{75}'), ('\u{1ee6}', '\u{75}'), ('\u{1ee7}', '\u{75}'),
    ('\u{1ee8}', '\u{75}'), ('\u{1ee9}', '\u{75}'), ('\u{1eea}', '\u{75}'), ('\u{1eeb}', '\u{75}'), ('\u{1eec}', '\u{75}'), ('\u{1eed}', '\u{75}'),
    ('\u{1eee}', '\u{75}'), ('\u{1eef}', '\u{75}'), ('\u{1ef0}', '\u{75}'), ('\u{1ef1}', '\u{75}'), ('\u{1ef2}', '\u{79}'), ('\u{1ef3}', '\u{79}'),
    ('\u{1ef4}', '\u{79}'), ('\u{1ef5}', '\u{79}'), ('\u{1ef6}', '\u{79}'), ('\u{1ef7}', '\u{79}'), ('\u{1ef8}', '\u{79}'), ('\u{1ef9}', '\u{79}'),
];

/// cp1250 (Windows, Europa Centrală): octeții 0x80..=0xFF; 0 = octet fără literă.
pub const CP1250: [u16; 128] = [
    0x20ac, 0x0000, 0x201a, 0x0000, 0x201e, 0x2026, 0x2020, 0x2021, 0x0000, 0x2030, 0x0160, 0x2039, 0x015a, 0x0164, 0x017d, 0x0179,
    0x0000, 0x2018, 0x2019, 0x201c, 0x201d, 0x2022, 0x2013, 0x2014, 0x0000, 0x2122, 0x0161, 0x203a, 0x015b, 0x0165, 0x017e, 0x017a,
    0x00a0, 0x02c7, 0x02d8, 0x0141, 0x00a4, 0x0104, 0x00a6, 0x00a7, 0x00a8, 0x00a9, 0x015e, 0x00ab, 0x00ac, 0x00ad, 0x00ae, 0x017b,
    0x00b0, 0x00b1, 0x02db, 0x0142, 0x00b4, 0x00b5, 0x00b6, 0x00b7, 0x00b8, 0x0105, 0x015f, 0x00bb, 0x013d, 0x02dd, 0x013e, 0x017c,
    0x0154, 0x00c1, 0x00c2, 0x0102, 0x00c4, 0x0139, 0x0106, 0x00c7, 0x010c, 0x00c9, 0x0118, 0x00cb, 0x011a, 0x00cd, 0x00ce, 0x010e,
    0x0110, 0x0143, 0x0147, 0x00d3, 0x00d4, 0x0150, 0x00d6, 0x00d7, 0x0158, 0x016e, 0x00da, 0x0170, 0x00dc, 0x00dd, 0x0162, 0x00df,
    0x0155, 0x00e1, 0x00e2, 0x0103, 0x00e4, 0x013a, 0x0107, 0x00e7, 0x010d, 0x00e9, 0x0119, 0x00eb, 0x011b, 0x00ed, 0x00ee, 0x010f,
    0x0111, 0x0144, 0x0148, 0x00f3, 0x00f4, 0x0151, 0x00f6, 0x00f7, 0x0159, 0x016f, 0x00fa, 0x0171, 0x00fc, 0x00fd, 0x0163, 0x02d9,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cautarea_iarta_diacriticele_si_literele_mari() {
        assert_eq!(fold("Ștefan ȚARĂ şi Îți"), "stefan tara si iti");
        assert_eq!(search_terms("  STRADA  mures "), vec!["strada", "mures"]);
        let text = "Marți, pe strada Mureșului";
        assert_eq!(find_matches(text, &search_terms("mures STRADA")), vec![(10, 16), (17, 22)]);
        // diacritice scrise separat (s + virgulă dedesubt): locul din text rămâne corect
        let decomposed = "s\u{326}ah si sah";
        assert_eq!(find_matches(decomposed, &search_terms("șah")), vec![(0, 4), (8, 11)]);
    }

    #[test]
    fn titlul_e_primul_rand() {
        assert_eq!(split_title("\n\n# Lista mare\n\n- lapte"), ("Lista mare".to_string(), "\n- lapte"));
        assert_eq!(split_title("   \n"), (String::new(), ""));
        assert_eq!(file_stem_for("a/b: c?  d.. "), "a b c d");
        assert_eq!(file_stem_for("..."), crate::i18n::t("Notiță", "Note"));
    }

    #[test]
    fn fisierele_vechi_din_windows() {
        assert_eq!(decode_text(b"Lista cu \xbaosele \xfei \xe3").as_deref(), Some("Lista cu șosele ți ă"));
        assert_eq!(decode_text("\u{feff}ăî\r\nx".as_bytes()).as_deref(), Some("ăî\nx"));
        assert_eq!(decode_text(b"x\0y"), None);
        assert_eq!(decode_text(b"\x81"), None);
    }

    #[test]
    fn lista_arata_textul_fara_semne() {
        let t = plain_text("Un *articol* despre `cod`\n## De citit\n> Citat\n- [x] ouă\n1. pâine și **brânză**\nVezi [site](https://x.ro) și snake_case");
        assert_eq!(t.split_whitespace().collect::<Vec<_>>().join(" "), "Un articol despre cod De citit Citat ouă pâine și brânză Vezi site și snake_case");
    }
}
