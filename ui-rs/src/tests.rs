use crate::{docx, markdown};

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
