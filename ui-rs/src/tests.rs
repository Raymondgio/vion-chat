use crate::{docx, markdown, office};

#[test]
fn answers_cannot_run_anything() {
    let html = markdown::render("<img src=x onerror=alert(1)><script>x()</script>\n\n[a](javascript:alert(1)) ![b](https://e.x/p.png) <b onclick=x>y</b>");
    assert!(!html.contains("<img") && !html.contains("<script") && !html.contains("<b on") && !html.contains("javascript:"), "{html}");
    assert!(html.contains("&lt;script&gt;"));
    assert!(markdown::render("[ok](https://example.com)").contains("href=\"https://example.com\""));
}

#[test]
fn a_broken_word_file_is_refused() {
    assert!(docx::read(b"not a zip").is_none());
    assert!(docx::read(b"PK\x05\x06\0\0\0\0\x01\0\x01\0\xff\xff\xff\xff\xff\xff\xff\xff\0\0").is_none());
}

#[test]
fn a_workbook_becomes_rows() {
    let rels = |links: &str| format!("<Relationships>{links}</Relationships>");
    let sheet = |cells: &str| format!("<x:worksheet><x:sheetData>{cells}</x:sheetData></x:worksheet>");
    let many: String = (1..9000).map(|i| format!("<x:row r=\"{i}\"><x:c><x:v>{}</x:v></x:c></x:row>", 100_000 + i)).collect();
    let data = docx::zip(&[
        ("xl/workbook.xml", r#"<workbook><sheets><sheet name="A &amp; B" sheetId="1" r:id="rId2"/><sheet name="Data" state="hidden" r:id="rId3"/></sheets></workbook>"#.into()),
        ("xl/_rels/workbook.xml.rels", rels(r#"<Relationship Id="rId2" Type="t/worksheet" Target="worksheets/s1.xml"/><Relationship Id="rId3" Type="t/worksheet" Target="/xl/worksheets/s2.xml"/>"#)),
        ("xl/sharedStrings.xml", "<sst><si><t>Nama</t></si><si><r><t>Bu</t></r><r><t>di\nS</t></r><rPh><t>x</t></rPh></si></sst>".into()),
        ("xl/styles.xml", r#"<styleSheet><numFmts><numFmt numFmtId="164" formatCode="[Red]dd\-mmm"/><numFmt numFmtId="165" formatCode="&quot;Rp dysm&quot; #,##0"/></numFmts><cellStyleXfs><xf numFmtId="9"/></cellStyleXfs><cellXfs><xf numFmtId="0"/><xf numFmtId="164"/><xf numFmtId="10"/><xf numFmtId="165"/><xf numFmtId="22"/></cellXfs></styleSheet>"#.into()),
        ("xl/worksheets/s1.xml", sheet(r#"<x:row r="2"><x:c r="B2" t="s"><x:v>0</x:v></x:c><x:c r="AA2" t="s"><x:v>1</x:v></x:c></x:row><x:row r="5"><x:c r="B5" s="1"><x:v>46382</x:v></x:c><x:c r="C5" s="2"/><x:c r="D5" s="2"><x:v>0.125</x:v></x:c><x:c r="AA5" s="3"><x:f>1+1</x:f><x:v>0.30000000000000004</x:v></x:c></x:row><x:row><x:c s="4"><x:v>1.5</x:v></x:c><x:c><x:f>SUM(A1)</x:f></x:c><x:c t="b"><x:v>1</x:v></x:c><x:c t="inlineStr"><x:is><x:t>in</x:t></x:is></x:c></x:row>"#)),
        ("xl/worksheets/s2.xml", sheet(&many)),
    ]);
    let found = office::excel(&data).unwrap();
    assert!(found.text.starts_with("# Sheet: A & B\nRow\tA\tB\tC\tD\tAA\n2\t\tNama\t\t\tBudi S\n5\t\t2026-12-26\t\t12.5%\t0.3\n6\t1900-01-01 12:00\t=SUM(A1)\tTRUE\tin\n\n# Sheet: Data (hidden)\nRow\tA\n1\t100001\n"), "{}", &found.text[..300]);
    assert!(found.text.contains("more rows, up to row 8999") && found.note.is_some());
    assert!(office::tokens(&found.text) < 40_100);
    assert!(office::excel(b"PK\x05\x06").is_none());
}

#[test]
fn slides_keep_their_order_tables_charts_and_notes() {
    let data = docx::zip(&[
        ("ppt/presentation.xml", r#"<p:presentation><p:sldIdLst><p:sldId id="1" r:id="rId9"/><p:sldId id="2" r:id="rId1"/></p:sldIdLst></p:presentation>"#.into()),
        ("ppt/_rels/presentation.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="t/slide" Target="slides/slide1.xml"/><Relationship Id="rId9" Type="t/slide" Target="slides/slide2.xml"/></Relationships>"#.into()),
        ("ppt/slides/slide1.xml", r#"<p:sld show="0"><p:pic/></p:sld>"#.into()),
        ("ppt/slides/slide2.xml", "<p:sld><a:p><a:r><a:t>Roadmap </a:t></a:r><a:r><a:t>Q2</a:t></a:r></a:p><a:p/><a:tbl><a:tr><a:tc><a:p><a:t>Fitur</a:t></a:p></a:tc><a:tc><a:p><a:t>PIC</a:t></a:p></a:tc></a:tr></a:tbl><a:p><a:fld><a:t>7</a:t></a:fld></a:p></p:sld>".into()),
        ("ppt/slides/_rels/slide2.xml.rels", r#"<Relationships><Relationship Id="rId1" Type="t/chart" Target="../charts/c.xml"/><Relationship Id="rId2" Type="t/notesSlide" Target="../notesSlides/n.xml"/></Relationships>"#.into()),
        ("ppt/charts/c.xml", r#"<c:ser><c:tx><c:pt idx="0"><c:v>Sales</c:v></c:pt></c:tx><c:cat><c:pt idx="0"><c:v>Jan</c:v></c:pt><c:pt idx="1"><c:v>Feb</c:v></c:pt></c:cat><c:val><c:pt idx="0"><c:v>10</c:v></c:pt><c:pt idx="1"><c:v>12.5</c:v></c:pt></c:val></c:ser>"#.into()),
        ("ppt/notesSlides/n.xml", "<a:p><a:t>Bilang ke tim</a:t></a:p>".into()),
    ]);
    let found = office::powerpoint(&data).unwrap();
    assert_eq!(found.text, "# Slide 1\nRoadmap Q2\nFitur\tPIC\nChart:\n- Sales: Jan = 10; Feb = 12.5\nSpeaker notes:\nBilang ke tim\n\n# Slide 2 (hidden)\n(This slide has 1 picture(s) that you cannot see.)\n\n");
    assert!(found.note.unwrap().starts_with("slide 2 "));
}
