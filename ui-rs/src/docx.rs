// Word files without a library: reading the text of a .docx, and writing an answer as one.
use miniz_oxide::inflate::decompress_to_vec_with_limit;
use wasm_bindgen::JsCast;
use web_sys::{Element, Node};

// ---------- reading ----------
fn number(data: &[u8], at: usize, width: usize) -> Option<usize> {
    Some(data.get(at..at.checked_add(width)?)?.iter().rev().fold(0, |n, b| n << 8 | *b as usize))
}

// One file out of a zip, found through the directory at its end.
pub fn unzip(data: &[u8], wanted: &str) -> Option<Vec<u8>> {
    let end = (0..=data.len().checked_sub(22)?).rev().find(|i| data[*i..].starts_with(b"PK\x05\x06"))?;
    let mut at = number(data, end + 16, 4)?;
    for _ in 0..number(data, end + 10, 2)? {
        let name_length = number(data, at + 28, 2)?;
        let name = data.get(at + 46..at + 46 + name_length)?;
        if name == wanted.as_bytes() {
            let local = number(data, at + 42, 4)?;
            let start = local + 30 + number(data, local + 26, 2)? + number(data, local + 28, 2)?;
            let raw = data.get(start..start + number(data, at + 20, 4)?)?;
            return match number(data, at + 10, 2)? {
                0 => Some(raw.to_vec()),
                8 => decompress_to_vec_with_limit(raw, 40_000_000).ok(),
                _ => None,
            };
        }
        at += 46 + name_length + number(data, at + 30, 2)? + number(data, at + 32, 2)?;
    }
    None
}

pub fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find(';') else { break };
        let entity = &rest[1..end];
        let found = match entity {
            "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''),
            _ => entity.strip_prefix("#x").map(|h| u32::from_str_radix(h, 16).ok())
                .unwrap_or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match found {
            Some(c) => out.push(c),
            None => out.push_str(&rest[..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

// Paragraphs become lines; table cells are separated by tabs.
pub fn read(data: &[u8]) -> Option<String> {
    let xml = String::from_utf8(unzip(data, "word/document.xml")?).ok()?;
    let mut out = String::new();
    let mut in_text = false;
    let mut in_cell = 0;
    for (i, piece) in xml.split('<').enumerate() {
        if i == 0 {
            continue;
        }
        let Some((tag, after)) = piece.split_once('>') else { continue };
        let name = tag.split([' ', '/']).find(|s| !s.is_empty()).unwrap_or("");
        let closing = tag.starts_with('/');
        match name {
            "w:t" => in_text = !closing && !tag.ends_with('/'),
            "w:tab" if !closing => out.push('\t'),
            "w:br" | "w:cr" => out.push('\n'),
            "w:tc" if !closing => in_cell += 1,
            "w:tc" => {
                in_cell -= 1;
                out.truncate(out.trim_end_matches(' ').len());
                out.push('\t');
            }
            "w:tr" if closing => out.push('\n'),
            "w:p" if closing || tag.ends_with('/') => out.push(if in_cell > 0 { ' ' } else { '\n' }),
            _ => {}
        }
        if in_text {
            out.push_str(&unescape(after));
        }
    }
    Some(out)
}

// ---------- writing ----------
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c < ' ' || c == '\u{fffe}' || c == '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

#[derive(Clone, Copy, Default)]
struct Style {
    bold: bool,
    italic: bool,
    code: bool,
}

fn run(text: &str, style: Style) -> String {
    let mut props = String::new();
    if style.code {
        props.push_str(r#"<w:rFonts w:ascii="Consolas" w:hAnsi="Consolas"/>"#);
    }
    if style.bold {
        props.push_str("<w:b/>");
    }
    if style.italic {
        props.push_str("<w:i/>");
    }
    if !props.is_empty() {
        props = format!("<w:rPr>{props}</w:rPr>");
    }
    let lines: Vec<String> = text.split('\n').map(|l| format!(r#"<w:t xml:space="preserve">{}</w:t>"#, escape(l))).collect();
    format!("<w:r>{props}{}</w:r>", lines.join("<w:br/>"))
}

fn children(node: &Node) -> Vec<Node> {
    let list = node.child_nodes();
    (0..list.length()).filter_map(|i| list.item(i)).collect()
}

fn inline(node: &Node, style: Style) -> String {
    let tag = node.node_name();
    if node.node_type() == Node::TEXT_NODE {
        let data = node.text_content().unwrap_or_default();
        return run(&if style.code { data } else { data.replace('\n', "") }, style);
    }
    if tag == "BR" {
        return "<w:r><w:br/></w:r>".into();
    }
    let next = Style {
        bold: style.bold || matches!(tag.as_str(), "STRONG" | "B" | "TH"),
        italic: style.italic || matches!(tag.as_str(), "EM" | "I"),
        code: style.code || tag == "CODE",
    };
    children(node).iter().map(|c| inline(c, next)).collect()
}

fn paragraph(runs: &str, style: &str, indent: u32) -> String {
    let mut props = String::new();
    if !style.is_empty() {
        props = format!(r#"<w:pStyle w:val="{style}"/>"#);
    }
    if indent > 0 {
        props.push_str(&format!(r#"<w:ind w:left="{indent}"/>"#));
    }
    if !props.is_empty() {
        props = format!("<w:pPr>{props}</w:pPr>");
    }
    format!("<w:p>{props}{runs}</w:p>")
}

fn elements(parent: &Element) -> Vec<Element> {
    let list = parent.children();
    (0..list.length()).filter_map(|i| list.item(i)).collect()
}

fn is_block(tag: &str) -> bool {
    matches!(tag, "P" | "UL" | "OL" | "PRE" | "TABLE" | "BLOCKQUOTE" | "HR" | "DIV" | "H1" | "H2" | "H3" | "H4" | "H5" | "H6")
}

// Loose text and inline tags next to each other become one paragraph.
fn blocks(parent: &Node, indent: u32, prefix: &str) -> String {
    let mut out = String::new();
    let mut runs = String::new();
    let mut prefix = if prefix.is_empty() { String::new() } else { run(prefix, Style::default()) };
    for node in children(parent) {
        let tag = node.node_name();
        if !is_block(&tag) {
            if node.node_type() != Node::TEXT_NODE || !node.text_content().unwrap_or_default().trim().is_empty() {
                runs.push_str(&inline(&node, Style::default()));
            }
            continue;
        }
        if tag == "P" {
            let all = std::mem::take(&mut prefix) + &std::mem::take(&mut runs) + &inline(&node, Style::default());
            out.push_str(&paragraph(&all, "", indent));
            continue;
        }
        if !prefix.is_empty() || !runs.is_empty() {
            out.push_str(&paragraph(&(std::mem::take(&mut prefix) + &std::mem::take(&mut runs)), "", indent));
        }
        let element: &Element = node.unchecked_ref();
        match tag.as_str() {
            "H1" | "H2" | "H3" | "H4" | "H5" | "H6" => {
                let level = tag[1..].parse::<u32>().unwrap_or(3).min(3);
                out.push_str(&paragraph(&inline(&node, Style::default()), &format!("Heading{level}"), indent));
            }
            "UL" | "OL" => {
                let mut number = element.get_attribute("start").and_then(|s| s.parse().ok()).unwrap_or(1u32);
                for item in elements(element) {
                    let mark = if tag == "OL" { format!("{number}. ") } else { "• ".into() };
                    number += 1;
                    out.push_str(&blocks(&item, indent + 360, &mark));
                }
            }
            "PRE" => {
                let code = node.text_content().unwrap_or_default();
                out.push_str(&paragraph(&run(code.strip_suffix('\n').unwrap_or(&code), Style { code: true, ..Default::default() }), "", indent));
            }
            "TABLE" => out.push_str(&table(element)),
            "HR" => out.push_str(&paragraph("", "", 0)),
            _ => out.push_str(&blocks(&node, if tag == "BLOCKQUOTE" { indent + 360 } else { indent }, "")),
        }
    }
    if !prefix.is_empty() || !runs.is_empty() {
        out.push_str(&paragraph(&(prefix + &runs), "", indent));
    }
    out
}

fn table(element: &Element) -> String {
    let found = element.query_selector_all("tr").expect("selector");
    let rows: Vec<Vec<Element>> = (0..found.length()).filter_map(|i| found.item(i)).map(|r| elements(r.unchecked_ref())).collect();
    let columns = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
    let border: String = ["top", "left", "bottom", "right", "insideH", "insideV"].iter()
        .map(|side| format!(r#"<w:{side} w:val="single" w:sz="4" w:color="808080"/>"#)).collect();
    let grid = format!(r#"<w:gridCol w:w="{}"/>"#, 9000 / columns).repeat(columns);
    let body: String = rows.iter().map(|row| {
        let cells: String = row.iter().map(|cell| format!("<w:tc>{}</w:tc>", paragraph(&inline(cell, Style::default()), "", 0))).collect();
        format!("<w:tr>{cells}{}</w:tr>", "<w:tc><w:p/></w:tc>".repeat(columns - row.len()))
    }).collect();
    format!(r#"<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="pct"/><w:tblBorders>{border}</w:tblBorders></w:tblPr><w:tblGrid>{grid}</w:tblGrid>{body}</w:tbl><w:p/>"#)
}

fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |mut crc, byte| {
        crc ^= *byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 == 1 { 0xEDB8_8320 ^ (crc >> 1) } else { crc >> 1 };
        }
        crc
    })
}

// A zip with its parts stored uncompressed.
pub fn zip(files: &[(&str, String)]) -> Vec<u8> {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, content) in files {
        let offset = out.len() as u32;
        // version, flags, method, time, date, crc, sizes, name length, extra length
        let mut common = Vec::new();
        for half in [20u16, 0, 0, 0, 0x21] {
            common.extend(half.to_le_bytes());
        }
        for word in [crc32(content.as_bytes()), content.len() as u32, content.len() as u32] {
            common.extend(word.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend(0u16.to_le_bytes());
        out.extend(b"PK\x03\x04");
        out.extend(&common);
        out.extend(name.as_bytes());
        out.extend(content.as_bytes());
        directory.extend(b"PK\x01\x02");
        directory.extend(20u16.to_le_bytes());
        directory.extend(&common);
        directory.extend([0; 10]); // comment length, disk, attributes
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let (start, size, count) = (out.len() as u32, directory.len() as u32, files.len() as u16);
    out.extend(directory);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

pub fn write(element: &Element) -> Vec<u8> {
    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>"#;
    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;
    const RELS: &str = r#"xmlns="http://schemas.openxmlformats.org/package/2006/relationships""#;
    const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let heading = |n: u32, size: u32| format!(
        r#"<w:style w:type="paragraph" w:styleId="Heading{n}"><w:name w:val="heading {n}"/><w:pPr><w:keepNext/><w:spacing w:before="240" w:after="120"/><w:outlineLvl w:val="{}"/></w:pPr><w:rPr><w:b/><w:sz w:val="{size}"/></w:rPr></w:style>"#, n - 1);
    let mut body = blocks(element, 0, "");
    if body.is_empty() {
        body = "<w:p/>".into();
    }
    zip(&[
        ("[Content_Types].xml", format!(r#"{XML}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#)),
        ("_rels/.rels", format!(r#"{XML}<Relationships {RELS}><Relationship Id="rId1" Type="{OFFICE}/officeDocument" Target="word/document.xml"/></Relationships>"#)),
        ("word/_rels/document.xml.rels", format!(r#"{XML}<Relationships {RELS}><Relationship Id="rId1" Type="{OFFICE}/styles" Target="styles.xml"/></Relationships>"#)),
        ("word/styles.xml", format!(r#"{XML}<w:styles {NS}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri"/><w:sz w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="120"/></w:pPr></w:pPrDefault></w:docDefaults>{}{}{}</w:styles>"#, heading(1, 32), heading(2, 28), heading(3, 24))),
        ("word/document.xml", format!("{XML}<w:document {NS}><w:body>{body}</w:body></w:document>")),
    ])
}
