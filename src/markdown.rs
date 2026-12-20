// SPDX-License-Identifier: GPL-3.0-or-later
//! Evidențiere Markdown ușoară în locul de scris: textul rămâne text simplu, doar arată mai limpede
//! (titlul mare, **aldin**, *cursiv*, `cod`, liste, citate, legături).

use gtk::{gdk, pango, prelude::*};

/// O bucată de evidențiat într-un rând: (eticheta, început, sfârșit), în litere de la începutul rândului.
pub type Span = (&'static str, usize, usize);

const TAGS: [&str; 13] =
    ["md-title", "md-h1", "md-h2", "md-h3", "md-bold", "md-italic", "md-code", "md-strike", "md-quote", "md-mark", "md-list", "md-link", "md-dim"];

fn is_fence(line: &str) -> bool {
    let l = line.trim_start();
    l.starts_with("```") || l.starts_with("~~~")
}

/// Câte „#” are un titlu Markdown la început (1..=6, urmate de spațiu), altfel 0.
fn heading_level(chars: &[char]) -> usize {
    let n = chars.iter().take_while(|&&c| c == '#').count();
    if (1..=6).contains(&n) && chars.get(n).is_some_and(|c| c.is_whitespace()) { n } else { 0 }
}

fn is_rule(line: &str) -> bool {
    let l = line.trim();
    let Some(first) = l.chars().next() else { return false };
    "-*_".contains(first) && l.chars().all(|c| c == first || c == ' ') && l.chars().filter(|&c| c == first).count() >= 3
}

/// Bucățile de evidențiat într-un rând. `is_title`: primul rând cu text al notiței.
pub fn line_spans(line: &str, is_title: bool) -> Vec<Span> {
    let chars: Vec<char> = line.chars().collect();
    let len = chars.len();
    let level = heading_level(&chars);
    let mut spans = Vec::new();
    if is_title {
        spans.push(("md-title", 0, len));
        if level > 0 {
            spans.push(("md-mark", 0, level));
        }
        return spans;
    }
    if level > 0 {
        spans.push((["md-h1", "md-h2"].get(level - 1).copied().unwrap_or("md-h3"), 0, len));
        spans.push(("md-mark", 0, level));
        return spans;
    }
    if is_rule(line) {
        spans.push(("md-mark", 0, len));
        return spans;
    }
    let indent = chars.iter().take_while(|c| c.is_whitespace()).count();
    if chars.get(indent) == Some(&'>') {
        let marks = chars[indent..].iter().take_while(|&&c| c == '>').count();
        let end = indent + marks + usize::from(chars.get(indent + marks) == Some(&' '));
        spans.push(("md-quote", 0, len));
        spans.push(("md-mark", 0, end));
    } else {
        // „- ”, „* ”, „+ ” sau „1. ”, „1) ”, apoi poate o căsuță „[ ] ” sau „[x] ”
        let bullet = match chars.get(indent) {
            Some('-' | '*' | '+') => 1,
            Some(c) if c.is_ascii_digit() => {
                let d = chars[indent..].iter().take_while(|c| c.is_ascii_digit()).count();
                if matches!(chars.get(indent + d), Some('.' | ')')) { d + 1 } else { 0 }
            }
            _ => 0,
        };
        if bullet > 0 && chars.get(indent + bullet).is_some_and(|c| c.is_whitespace()) {
            spans.push(("md-list", indent, indent + bullet));
            let b = indent + bullet + 1;
            if chars.get(b) == Some(&'[') && matches!(chars.get(b + 1), Some(' ' | 'x' | 'X')) && chars.get(b + 2) == Some(&']') {
                spans.push(("md-list", b, b + 3));
            }
        }
    }
    spans.extend(inline_spans(&chars));
    spans
}

/// Legăturile dintr-un rând: (început, sfârșit, adresa). Pentru Ctrl+clic.
pub fn links_in_line(chars: &[char]) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if let Some((end, url)) = link_at(chars, i) {
            out.push((i, end, url));
            i = end;
        } else if let Some(end) = url_at(chars, i) {
            out.push((i, end, chars[i..end].iter().collect()));
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// [text](adresă) care începe la i: (sfârșitul, adresa).
fn link_at(chars: &[char], i: usize) -> Option<(usize, String)> {
    if chars.get(i) != Some(&'[') {
        return None;
    }
    let close = i + 1 + chars[i + 1..].iter().position(|&c| c == ']')?;
    if close == i + 1 || chars.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = close + 2 + chars[close + 2..].iter().position(|&c| c == ')')?;
    let url: String = chars[close + 2..end].iter().collect();
    (!url.is_empty() && !url.contains(char::is_whitespace)).then_some((end + 1, url))
}

/// O adresă http(s):// care începe la i: sfârșitul ei (fără punctuația de după).
fn url_at(chars: &[char], i: usize) -> Option<usize> {
    if i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '(') {
        return None;
    }
    let rest: String = chars[i..chars.len().min(i + 8)].iter().collect();
    let scheme = if rest.starts_with("https://") {
        8
    } else if rest.starts_with("http://") {
        7
    } else {
        return None;
    };
    let mut end = i + scheme;
    while end < chars.len() && !chars[end].is_whitespace() && !"<>()".contains(chars[end]) {
        end += 1;
    }
    while end > i + scheme && ".,;:!?'\"".contains(chars[end - 1]) {
        end -= 1;
    }
    (end > i + scheme).then_some(end)
}

/// Aldin, cursiv, tăiat, cod și legături într-un rând.
pub fn inline_spans(chars: &[char]) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    // ce e în `cod` sau într-o legătură nu se mai citește ca Markdown
    let mut taken: Vec<(usize, usize)> = Vec::new();
    let free = |taken: &[(usize, usize)], a: usize, b: usize| taken.iter().all(|&(x, y)| b <= x || a >= y);

    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '`'
            && let Some(p) = chars[i + 1..].iter().position(|&c| c == '`')
            && p > 0
        {
            let j = i + 1 + p;
            spans.extend([("md-mark", i, i + 1), ("md-code", i + 1, j), ("md-mark", j, j + 1)]);
            taken.push((i, j + 1));
            i = j + 1;
            continue;
        }
        if let Some((end, _)) = link_at(chars, i) {
            let close = i + chars[i..].iter().position(|&c| c == ']').unwrap_or(0);
            spans.extend([("md-mark", i, i + 1), ("md-link", i + 1, close), ("md-mark", close, close + 2), ("md-dim", close + 2, end - 1), ("md-mark", end - 1, end)]);
            taken.push((i, end));
            i = end;
            continue;
        }
        if let Some(end) = url_at(chars, i) {
            spans.push(("md-link", i, end));
            taken.push((i, end));
            i = end;
            continue;
        }
        i += 1;
    }

    // **aldin**, __aldin__, ~~tăiat~~
    for (delim, tag) in [(['*', '*'], "md-bold"), (['_', '_'], "md-bold"), (['~', '~'], "md-strike")] {
        let mut i = 0;
        while i + 1 < chars.len() {
            let opens = chars[i] == delim[0] && chars[i + 1] == delim[1] && chars.get(i + 2).is_some_and(|c| !c.is_whitespace());
            if opens && free(&taken, i, i + 2) {
                let close = (i + 3..chars.len().saturating_sub(1)).find(|&j| chars[j] == delim[0] && chars[j + 1] == delim[1] && !chars[j - 1].is_whitespace());
                if let Some(j) = close.filter(|&j| free(&taken, i, j + 2)) {
                    spans.extend([("md-mark", i, i + 2), (tag, i + 2, j), ("md-mark", j, j + 2)]);
                    taken.push((i, i + 2));
                    taken.push((j, j + 2));
                    i = j + 2;
                    continue;
                }
            }
            i += 1;
        }
    }

    // *cursiv*, _cursiv_ (dar nu „snake_case”)
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let opens = (c == '*' || c == '_')
            && (i == 0 || (!chars[i - 1].is_alphanumeric() && chars[i - 1] != c))
            && chars.get(i + 1).is_some_and(|n| !n.is_whitespace() && *n != '*' && *n != '_')
            && free(&taken, i, i + 1);
        if opens {
            let close = (i + 2..chars.len()).find(|&j| {
                chars[j] == c
                    && !chars[j - 1].is_whitespace()
                    && chars[j - 1] != c
                    && chars.get(j + 1).is_none_or(|n| !n.is_alphanumeric() && *n != c)
                    && free(&taken, j, j + 1)
            });
            if let Some(j) = close {
                spans.extend([("md-mark", i, i + 1), ("md-italic", i + 1, j), ("md-mark", j, j + 1)]);
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    spans
}

fn rgba(spec: &str) -> gdk::RGBA {
    gdk::RGBA::parse(spec).unwrap_or(gdk::RGBA::BLACK)
}

pub struct Highlighter {
    buffer: gtk::TextBuffer,
}

impl Highlighter {
    pub fn new(buffer: &gtk::TextBuffer) -> Highlighter {
        let dim = rgba("rgba(128, 128, 128, 0.9)");
        let accent = rgba("#3584e4");
        let tags = [
            gtk::TextTag::builder().name("md-title").weight(700).scale(1.5).pixels_below_lines(8).build(),
            gtk::TextTag::builder().name("md-h1").weight(700).scale(1.35).pixels_above_lines(6).build(),
            gtk::TextTag::builder().name("md-h2").weight(700).scale(1.2).pixels_above_lines(4).build(),
            gtk::TextTag::builder().name("md-h3").weight(700).scale(1.08).build(),
            gtk::TextTag::builder().name("md-bold").weight(700).build(),
            gtk::TextTag::builder().name("md-italic").style(pango::Style::Italic).build(),
            gtk::TextTag::builder().name("md-code").family("monospace").background_rgba(&rgba("rgba(128, 128, 128, 0.16)")).build(),
            gtk::TextTag::builder().name("md-strike").strikethrough(true).build(),
            gtk::TextTag::builder().name("md-quote").style(pango::Style::Italic).foreground_rgba(&dim).left_margin(44).build(),
            gtk::TextTag::builder().name("md-mark").foreground_rgba(&dim).build(),
            gtk::TextTag::builder().name("md-list").foreground_rgba(&accent).weight(700).build(),
            gtk::TextTag::builder().name("md-link").foreground_rgba(&accent).underline(pango::Underline::Single).build(),
            gtk::TextTag::builder().name("md-dim").foreground_rgba(&dim).scale(0.9).build(),
        ];
        for tag in tags {
            buffer.tag_table().add(&tag);
        }
        Highlighter { buffer: buffer.clone() }
    }

    fn apply(&self, tag: &str, start: usize, end: usize) {
        if end > start {
            let a = self.buffer.iter_at_offset(i32::try_from(start).unwrap_or(i32::MAX));
            let b = self.buffer.iter_at_offset(i32::try_from(end).unwrap_or(i32::MAX));
            self.buffer.apply_tag_by_name(tag, &a, &b);
        }
    }

    /// Evidențiază tot textul.
    pub fn highlight_all(&self) {
        self.highlight(0, i32::MAX);
    }

    /// Evidențiază doar rândurile first..=last (după o schimbare într-o notiță mare).
    pub fn highlight(&self, first: i32, last: i32) {
        let buf = &self.buffer;
        let last = last.min(buf.line_count() - 1).max(0);
        let first = first.clamp(0, last);
        let start = buf.iter_at_line(first).unwrap_or_else(|| buf.start_iter());
        let mut end = buf.iter_at_line(last).unwrap_or_else(|| buf.end_iter());
        if !end.ends_line() {
            end.forward_to_line_end();
        }
        for tag in TAGS {
            buf.remove_tag_by_name(tag, &start, &end);
        }
        let before = buf.text(&buf.start_iter(), &start, true);
        let text = buf.text(&start, &end, true);

        let mut offset = usize::try_from(start.offset()).unwrap_or(0);
        let mut title_done = !before.trim().is_empty();
        // un bloc ```cod``` deschis mai sus continuă aici
        let mut in_fence = before.lines().filter(|l| is_fence(l)).count() % 2 == 1;
        for line in text.split('\n') {
            let len = line.chars().count();
            if is_fence(line) {
                self.apply("md-code", offset, offset + len);
                in_fence = !in_fence;
            } else if in_fence {
                self.apply("md-code", offset, offset + len);
            } else if !line.trim().is_empty() {
                for (tag, a, b) in line_spans(line, !title_done) {
                    self.apply(tag, offset + a, offset + b);
                }
                title_done = true;
            }
            offset += len + 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(line: &str, title: bool) -> Vec<(String, String)> {
        let chars: Vec<char> = line.chars().collect();
        line_spans(line, title).into_iter().filter(|s| s.0 != "md-mark").map(|(t, a, b)| (t.to_string(), chars[a..b].iter().collect())).collect()
    }

    #[test]
    fn semnele_markdown() {
        assert_eq!(tags("# Titlu", true), [("md-title".into(), "# Titlu".into())]);
        assert_eq!(tags("## Mai mic", false), [("md-h2".into(), "## Mai mic".into())]);
        assert_eq!(
            tags("- [x] ouă și **brânză** *bună* `cod **nu**`", false),
            [
                ("md-list".to_string(), "-".to_string()),
                ("md-list".into(), "[x]".into()),
                ("md-code".into(), "cod **nu**".into()),
                ("md-bold".into(), "brânză".into()),
                ("md-italic".into(), "bună".into()),
            ]
        );
        assert_eq!(tags("snake_case și 2 * 3 * 4", false), []);
        assert_eq!(tags("> citat", false), [("md-quote".into(), "> citat".into())]);
        assert_eq!(tags("---", false), []);
        assert_eq!(tags("~~gata~~ și __tot__", false), [("md-bold".into(), "tot".into()), ("md-strike".into(), "gata".into())]);
    }

    #[test]
    fn legaturile() {
        let line: Vec<char> = "Vezi [site](https://x.ro) și https://thinkopen.ro. (http://a.b)".chars().collect();
        let urls: Vec<String> = links_in_line(&line).into_iter().map(|l| l.2).collect();
        assert_eq!(urls, ["https://x.ro", "https://thinkopen.ro"]);
        assert_eq!(
            tags("[site](https://x.ro)", false),
            [("md-link".to_string(), "site".to_string()), ("md-dim".into(), "https://x.ro".into())]
        );
    }
}
