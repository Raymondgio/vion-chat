// Excel and PowerPoint files as text, without a library: what is in the cells and on the slides, not how it looks.
use crate::docx::{unescape, unzip};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub struct Found {
    pub text: String,
    pub note: Option<String>, // something the user should know
}

// ---------- XML ----------
struct Tag<'a> {
    name: &'a str, // without its namespace prefix
    all: &'a str,
    closing: bool,
    empty: bool,
    after: &'a str, // the text up to the next tag
}
fn tags(xml: &str) -> impl Iterator<Item = Tag<'_>> {
    xml.split('<').skip(1).filter_map(|piece| {
        let (all, after) = piece.split_once('>')?;
        let name = all.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next()?;
        Some(Tag { name: name.rsplit(':').next().unwrap_or(name), all, closing: all.starts_with('/'), empty: all.ends_with('/'), after })
    })
}
impl Tag<'_> {
    fn opens(&self, name: &str) -> bool {
        self.name == name && !self.closing
    }
    fn closes(&self, name: &str) -> bool {
        self.name == name && (self.closing || self.empty)
    }
    fn get(&self, key: &str) -> Option<String> {
        let start = self.all.find(&format!(" {key}=\""))? + key.len() + 3;
        self.all[start..].split('"').next().map(unescape)
    }
}
fn part(data: &[u8], path: &str) -> Option<String> {
    Some(String::from_utf8_lossy(&unzip(data, path)?).into_owned())
}
// The files a part refers to: id -> (type, path).
fn links(data: &[u8], path: &str) -> BTreeMap<String, (String, String)> {
    let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
    let xml = part(data, &format!("{folder}/_rels/{file}.rels")).unwrap_or_default();
    tags(&xml).filter(|t| t.opens("Relationship")).filter_map(|t| {
        let target = t.get("Target")?;
        let mut place: Vec<&str> = if target.starts_with('/') { Vec::new() } else { folder.split('/').collect() };
        for step in target.split('/').filter(|s| !s.is_empty() && *s != ".") {
            if step == ".." { place.pop(); } else { place.push(step); }
        }
        let kind = t.get("Type")?;
        Some((t.get("Id")?, (kind.rsplit('/').next()?.to_string(), place.join("/"))))
    }).collect()
}

// ---------- Excel ----------
#[derive(Clone, Copy, PartialEq)]
enum Look {
    Plain,
    Percent,
    Date,
}
fn look(code: &str) -> Look {
    // Quoted text, [colors] and escaped characters are not part of the format itself.
    let mut bare = String::new();
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => { chars.by_ref().find(|c| *c == '"'); }
            '[' => { chars.by_ref().find(|c| *c == ']'); }
            '\\' | '_' | '*' => { chars.next(); }
            _ => bare.push(c.to_ascii_lowercase()),
        }
    }
    if bare.contains('%') { Look::Percent }
        else if !bare.contains("general") && bare.contains(['y', 'd', 'h', 'm', 's']) { Look::Date }
        else { Look::Plain }
}
fn looks(styles: &str) -> Vec<Look> {
    let custom: HashMap<String, Look> = tags(styles).filter(|t| t.opens("numFmt"))
        .filter_map(|t| Some((t.get("numFmtId")?, look(&t.get("formatCode")?)))).collect();
    let mut inside = false;
    let mut found = Vec::new();
    for tag in tags(styles) {
        match tag.name {
            "cellXfs" => inside = !tag.closing,
            "xf" if inside && !tag.closing => {
                let id = tag.get("numFmtId").unwrap_or_default();
                found.push(custom.get(&id).copied().unwrap_or(match id.parse().unwrap_or(0) {
                    9 | 10 => Look::Percent,
                    14..=22 | 27..=36 | 45..=47 | 50..=58 => Look::Date,
                    _ => Look::Plain,
                }));
            }
            _ => {}
        }
    }
    found
}
fn rounded(value: f64, digits: i32) -> String {
    let scale = 10f64.powi(digits);
    format!("{}", (value * scale).round() / scale)
}
// Excel counts days from 1900 (or 1904 in old Mac files).
fn date(serial: f64, since_1904: bool) -> String {
    let minutes = (serial * 1440.0).round() as i64;
    let (days, minutes) = (minutes.div_euclid(1440), minutes.rem_euclid(1440));
    let time = format!("{:02}:{:02}", minutes / 60, minutes % 60);
    if days == 0 {
        return time;
    }
    // Days since 1970, then the civil date (Howard Hinnant's algorithm).
    let z = days - if since_1904 { 24107 } else { 25569 } + i64::from(!since_1904 && days < 60) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let day = format!("{:04}-{month:02}-{:02}", yoe + era * 400 + i64::from(month <= 2), doy - (153 * mp + 2) / 5 + 1);
    if minutes == 0 { day } else { format!("{day} {time}") }
}
fn shown(raw: &str, look: Look, since_1904: bool) -> String {
    let Ok(value) = raw.parse::<f64>() else { return raw.to_string() };
    match look {
        Look::Percent => rounded(value * 100.0, 4) + "%",
        Look::Date if (0.0..2_958_466.0).contains(&value) => date(value, since_1904),
        // Whole numbers stay as written, so long ids keep every digit.
        _ if raw.bytes().all(|b| b.is_ascii_digit() || b == b'-') => raw.to_string(),
        _ if value.abs() < 1e5 => rounded(value, 10),
        _ => rounded(value, 4),
    }
}
fn column(reference: &str) -> Option<u32> {
    let letters: Vec<u8> = reference.bytes().take_while(u8::is_ascii_uppercase).collect();
    if letters.is_empty() || letters.len() > 3 {
        return None;
    }
    Some(letters.iter().fold(0, |n, b| n * 26 + (b - b'A') as u32 + 1))
}
fn letters(mut column: u32) -> String {
    let mut out = Vec::new();
    while column > 0 {
        out.insert(0, b'A' + ((column - 1) % 26) as u8);
        column = (column - 1) / 26;
    }
    String::from_utf8(out).unwrap_or_default()
}

type Row = (u32, BTreeMap<u32, String>);
fn rows(xml: &str, strings: &[String], looks: &[Look], since_1904: bool) -> Vec<Row> {
    let mut rows: Vec<Row> = Vec::new();
    let (mut row, mut at) = (0, 0);
    let (mut kind, mut style) = (String::new(), Look::Plain);
    let (mut raw, mut formula) = (String::new(), String::new());
    for tag in tags(xml) {
        if tag.opens("row") {
            row = tag.get("r").and_then(|r| r.parse().ok()).unwrap_or(row + 1);
            at = 0;
            rows.push((row, BTreeMap::new()));
        } else if tag.opens("c") {
            at = tag.get("r").and_then(|r| column(&r)).unwrap_or(at + 1);
            kind = tag.get("t").unwrap_or_default();
            style = tag.get("s").and_then(|s| looks.get(s.parse::<usize>().ok()?).copied()).unwrap_or(Look::Plain);
            raw.clear();
            formula.clear();
        } else if tag.opens("v") || (tag.opens("t") && kind == "inlineStr") {
            raw.push_str(&unescape(tag.after));
        } else if tag.opens("f") {
            formula = unescape(tag.after);
        }
        if tag.closes("c") {
            let value = match kind.as_str() {
                "s" => raw.trim().parse::<usize>().ok().and_then(|i| strings.get(i).cloned()).unwrap_or_default(),
                "b" => if raw == "1" { "TRUE".into() } else { "FALSE".into() },
                "str" | "inlineStr" | "e" | "d" => raw.clone(),
                _ => shown(&raw, style, since_1904),
            };
            // A formula that was never calculated has no value to show.
            let value = if value.is_empty() && !formula.is_empty() { format!("={formula}") } else { value };
            let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
            if let Some((_, cells)) = rows.last_mut().filter(|_| !value.is_empty()) {
                cells.insert(at, value);
            }
        }
    }
    rows.retain(|r| !r.1.is_empty());
    rows
}

// Like the server's estimate: numbers cost one token per digit.
pub fn tokens(text: &str) -> usize {
    let (single, rest) = text.chars().fold((0, 0), |(s, r), c| if c.is_ascii_digit() || "\t\n-".contains(c) { (s + 1, r) } else { (s, r + c.len_utf16()) });
    single + rest.div_ceil(3)
}
const SHEETS: usize = 40_000; // tokens for one workbook, well inside a 64K context

pub fn excel(data: &[u8]) -> Option<Found> {
    let book = part(data, "xl/workbook.xml")?;
    let since_1904 = tags(&book).any(|t| t.opens("workbookPr") && t.get("date1904").is_some_and(|v| v == "1" || v == "true"));
    let mut strings: Vec<String> = Vec::new();
    let mut phonetic = false;
    for tag in tags(&part(data, "xl/sharedStrings.xml").unwrap_or_default()) {
        match tag.name {
            "si" if !tag.closing => strings.push(String::new()),
            "rPh" => phonetic = !tag.closing && !tag.empty,
            "t" if !tag.closing && !phonetic => if let Some(last) = strings.last_mut() { last.push_str(&unescape(tag.after)) },
            _ => {}
        }
    }
    let looks = looks(&part(data, "xl/styles.xml").unwrap_or_default());
    let links = links(data, "xl/workbook.xml");
    let mut sheets: Vec<(String, Vec<(u32, String, usize)>)> = Vec::new(); // heading, then (row, line, tokens)
    for sheet in tags(&book).filter(|t| t.opens("sheet")) {
        // Chart sheets have no cells.
        let Some((_, path)) = sheet.get("r:id").and_then(|id| links.get(&id)).filter(|l| l.0 == "worksheet") else { continue };
        let rows = rows(&part(data, path)?, &strings, &looks, since_1904);
        if rows.is_empty() {
            continue;
        }
        // Only columns with something in them, named as in Excel.
        let used: BTreeSet<u32> = rows.iter().flat_map(|r| r.1.keys().copied()).collect();
        let hidden = if sheet.get("state").is_some_and(|s| s != "visible") { " (hidden)" } else { "" };
        let head = format!("# Sheet: {}{hidden}\nRow\t{}\n", sheet.get("name").unwrap_or_default(), used.iter().map(|c| letters(*c)).collect::<Vec<_>>().join("\t"));
        let lines = rows.into_iter().map(|(number, cells)| {
            let cells: Vec<&str> = used.iter().map(|c| cells.get(c).map_or("", String::as_str)).collect();
            let line = format!("{number}\t{}", cells.join("\t")).trim_end().to_string() + "\n";
            let size = tokens(&line);
            (number, line, size)
        }).collect();
        sheets.push((head, lines));
    }
    // Small sheets are complete; the big ones share what is left.
    let mut sizes: Vec<usize> = sheets.iter().map(|s| tokens(&s.0) + s.1.iter().map(|l| l.2).sum::<usize>()).collect();
    sizes.sort();
    let (mut left, mut share) = (SHEETS, SHEETS);
    for (i, size) in sizes.iter().enumerate() {
        share = left / (sizes.len() - i);
        if *size > share {
            break;
        }
        left -= size;
        share = usize::MAX;
    }
    let mut text = String::new();
    let (mut kept, mut all) = (0, 0);
    for (head, lines) in &sheets {
        text.push_str(head);
        all += lines.len();
        let mut room = share.saturating_sub(tokens(head));
        for (i, (_, line, size)) in lines.iter().enumerate() {
            if *size > room {
                text.push_str(&format!("(Not included, too long: {} more rows, up to row {}. Totals over all rows cannot be calculated from this.)\n", lines.len() - i, lines[lines.len() - 1].0));
                break;
            }
            room -= size;
            kept += 1;
            text.push_str(line);
        }
        text.push('\n');
    }
    // Tested with 1,300 rows: the 9B model found the right row but misread a digit.
    let note = if kept < all {
        Some(format!("hanya {kept} dari {all} baris yang dibaca karena file terlalu panjang. Upload bagian yang perlu saja, dan check lagi angka penting di Excel."))
    } else {
        (all > 200).then(|| format!("ada {all} baris. Model bisa salah baca angka di tabel sebesar ini, jadi check lagi angka penting di Excel."))
    };
    Some(Found { text, note })
}

// ---------- PowerPoint ----------
// Paragraphs become lines; table cells are separated by tabs.
fn drawn(xml: &str) -> String {
    let mut out = String::new();
    let (mut in_cell, mut in_field) = (false, false);
    for tag in tags(xml) {
        match tag.name {
            "fld" => in_field = !tag.closing, // slide numbers and dates
            "t" if !tag.closing && !in_field => out.push_str(&unescape(tag.after)),
            "br" if !tag.closing => out.push(if in_cell { ' ' } else { '\n' }),
            "tc" => {
                in_cell = !tag.closing;
                if tag.closing {
                    out.truncate(out.trim_end_matches(' ').len());
                    out.push('\t');
                }
            }
            "tr" if tag.closing => out.push('\n'),
            "p" if tag.closes("p") => out.push(if in_cell { ' ' } else { '\n' }),
            _ => {}
        }
    }
    out.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).map(|l| format!("{l}\n")).collect()
}
// The numbers behind a chart, one line per series.
fn chart(xml: &str) -> String {
    let mut out = String::from("Chart:\n");
    let (mut place, mut index) = ("", 0);
    let (mut name, mut labels, mut values) = (String::new(), BTreeMap::new(), BTreeMap::new());
    for tag in tags(xml) {
        match tag.name {
            "ser" if !tag.closing => {
                (place, name) = ("", String::new());
                labels.clear();
                values.clear();
            }
            "ser" => {
                let points: Vec<String> = values.iter().map(|(i, v): (&usize, &String)| match labels.get(i) {
                    Some(label) => format!("{label} = {v}"),
                    None => v.clone(),
                }).collect();
                out.push_str(&format!("- {}: {}\n", if name.is_empty() { "Series" } else { &name }, points.join("; ")));
            }
            "tx" | "cat" | "xVal" | "val" | "yVal" => place = if tag.closing { "" } else { tag.name },
            "pt" if !tag.closing => index = tag.get("idx").and_then(|i| i.parse().ok()).unwrap_or(index + 1),
            "v" if !tag.closing => {
                let value = unescape(tag.after);
                match place {
                    "tx" => name = value,
                    "cat" | "xVal" => { labels.insert(index, value); }
                    "val" | "yVal" => { values.insert(index, shown(&value, Look::Plain, false)); }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out
}

pub fn powerpoint(data: &[u8]) -> Option<Found> {
    let show = part(data, "ppt/presentation.xml")?;
    let slides = links(data, "ppt/presentation.xml");
    let mut text = String::new();
    let mut unread = Vec::new();
    let mut any = false;
    for (i, slide) in tags(&show).filter(|t| t.opens("sldId")).enumerate() {
        let Some((_, path)) = slide.get("r:id").and_then(|id| slides.get(&id)) else { continue };
        let xml = part(data, path)?;
        let hidden = if tags(&xml).any(|t| t.opens("sld") && t.get("show").is_some_and(|v| v == "0" || v == "false")) { " (hidden)" } else { "" };
        let mut body = drawn(&xml);
        let mut notes = String::new();
        for (kind, target) in links(data, path).values() {
            match kind.as_str() {
                "chart" => body.push_str(&chart(&part(data, target).unwrap_or_default())),
                "diagramData" => body.push_str(&drawn(&part(data, target).unwrap_or_default())),
                "notesSlide" => notes = drawn(&part(data, target).unwrap_or_default()),
                _ => {}
            }
        }
        any |= !body.is_empty() || !notes.is_empty();
        let pictures = tags(&xml).filter(|t| t.opens("pic")).count();
        if pictures > 0 {
            if body.chars().count() < 40 {
                unread.push((i + 1).to_string());
            }
            body.push_str(&format!("(This slide has {pictures} picture(s) that you cannot see.)\n"));
        }
        if !notes.is_empty() {
            body.push_str(&format!("Speaker notes:\n{notes}"));
        }
        text.push_str(&format!("# Slide {}{hidden}\n{body}\n", i + 1));
    }
    if !any {
        text.clear(); // pictures only: nothing to read
    }
    let note = (!unread.is_empty()).then(|| format!("slide {} hampir hanya gambar, dan gambar di PowerPoint tidak dibaca. Upload screenshot slide itu kalau penting.", unread.join(", ")));
    Some(Found { text, note })
}
