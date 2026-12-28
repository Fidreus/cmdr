//! Unit tests for the content classifier and its MIME mapping.

use super::content_kind::{ViewerContentKind, classify_viewer_content, is_renderable_markdown, media_mime};

/// Builds a head buffer from a magic prefix padded out so length-sensitive checks
/// (WebP, HEIC) have room.
fn head(prefix: &[u8]) -> Vec<u8> {
    let mut v = prefix.to_vec();
    v.resize(prefix.len().max(64), 0);
    v
}

/// A BMP's first bytes: "BM", the file's size, two reserved fields, where the pixels start,
/// and the size of the info header that follows.
fn bmp_head(info_header: u8) -> Vec<u8> {
    head(&[
        b'B',
        b'M',
        0x46,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0x36,
        0,
        0,
        0,
        info_header,
        0,
        0,
        0,
    ])
}

fn classify(bytes: &[u8], ext: Option<&str>) -> ViewerContentKind {
    classify_viewer_content(bytes, ext)
}

#[test]
fn jpeg_magic_classifies_as_image() {
    assert_eq!(
        classify(&head(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg")),
        ViewerContentKind::Image
    );
}

#[test]
fn png_magic_classifies_as_image() {
    let png = head(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
    assert_eq!(classify(&png, Some("png")), ViewerContentKind::Image);
}

#[test]
fn gif_magic_classifies_as_image() {
    assert_eq!(classify(b"GIF89a...........", Some("gif")), ViewerContentKind::Image);
    assert_eq!(classify(b"GIF87a...........", Some("gif")), ViewerContentKind::Image);
}

#[test]
fn webp_magic_classifies_as_image() {
    let mut buf = b"RIFF\x00\x00\x00\x00WEBPVP8 ".to_vec();
    buf.resize(64, 0);
    assert_eq!(classify(&buf, Some("webp")), ViewerContentKind::Image);
}

#[test]
fn riff_without_webp_is_not_an_image() {
    // A RIFF/WAVE audio file shares the RIFF header but is not a WebP image.
    let mut buf = b"RIFF\x00\x00\x00\x00WAVEfmt ".to_vec();
    buf.resize(64, 0);
    assert_eq!(classify(&buf, Some("wav")), ViewerContentKind::Text);
}

#[test]
fn bmp_magic_classifies_as_image() {
    // From OS/2's 12-byte info header to Windows 98's 124.
    for info_header in [12, 40, 124] {
        assert_eq!(classify(&bmp_head(info_header), Some("bmp")), ViewerContentKind::Image);
    }
}

/// Two letters are no signature: plenty of text starts with them.
#[test]
fn a_text_that_starts_with_bm_stays_text() {
    for text in [
        &b"BMW registrations by month\n2026-01,12\n"[..],
        b"BM",
        b"BMI calculator notes",
    ] {
        assert_eq!(classify(text, Some("txt")), ViewerContentKind::Text);
    }
}

#[test]
fn tiff_both_byte_orders_classify_as_image() {
    assert_eq!(
        classify(&head(&[0x49, 0x49, 0x2A, 0x00]), Some("tif")),
        ViewerContentKind::Image
    );
    assert_eq!(
        classify(&head(&[0x4D, 0x4D, 0x00, 0x2A]), Some("tiff")),
        ViewerContentKind::Image
    );
}

#[test]
fn heic_ftyp_brands_classify_as_image() {
    for brand in [b"heic", b"heix", b"mif1", b"msf1"] {
        let mut buf = vec![0x00, 0x00, 0x00, 0x18];
        buf.extend_from_slice(b"ftyp");
        buf.extend_from_slice(brand);
        buf.resize(64, 0);
        assert_eq!(
            classify(&buf, Some("heic")),
            ViewerContentKind::Image,
            "brand {brand:?}"
        );
    }
}

#[test]
fn ftyp_with_non_heic_brand_is_not_an_image() {
    // An MP4 video (`ftyp` + `isom`/`mp42`) shares the box shape but is not a still image.
    let mut buf = vec![0x00, 0x00, 0x00, 0x18];
    buf.extend_from_slice(b"ftyp");
    buf.extend_from_slice(b"isom");
    buf.resize(64, 0);
    assert_eq!(classify(&buf, Some("mp4")), ViewerContentKind::Text);
}

#[test]
fn pdf_magic_classifies_as_pdf() {
    assert_eq!(classify(b"%PDF-1.7\n...", Some("pdf")), ViewerContentKind::Pdf);
}

/// The line most PDF writers put after the header, bytes no text encoding of it spells.
const BINARY_MARK: &[u8] = b"%\xE2\xE3\xCF\xD3\n";

#[test]
fn a_pdf_a_few_bytes_in_classifies_as_pdf() {
    let body = [b"%PDF-1.4\n", BINARY_MARK, b"1 0 obj\n<<>>\n"].concat();
    // HTTP headers a site's download kept, a mail tool's blank line, a BOM, other line ends.
    let http = [b"Content-Type: application/pdf\r\n\r\n".as_slice(), &body].concat();
    let blank = [b"\r\n".as_slice(), &body].concat();
    let bom = [b"\xEF\xBB\xBF".as_slice(), &body].concat();
    let carriage = b"X: y\r%PDF-1.7 \r%\xF6\xE4\xFC\xDF\r1 0 obj".to_vec();
    // No binary line, so only blank space in front leaves it no doubt.
    let plain = b"\n%PDF-1.3\n1 0 obj\n<<>>\n".to_vec();
    for head in [http, blank, bom, carriage, plain] {
        let shown = String::from_utf8_lossy(&head).into_owned();
        assert_eq!(classify(&head, Some("pdf")), ViewerContentKind::Pdf, "{shown:?}");
        assert_eq!(classify(&head, None), ViewerContentKind::Pdf, "the name plays no part");
        assert_eq!(media_mime(&head, ViewerContentKind::Pdf), Some("application/pdf"));
    }
}

#[test]
fn a_text_file_that_mentions_a_pdf_header_stays_text() {
    for text in [
        "# Notes\n\nA PDF opens with:\n\n%PDF-1.4\n\nand ends with:\n\n%%EOF\n",
        "const HEADER: &[u8] = b\"%PDF-1.7\";\n",
        // A tutorial's sample, objects and all, and one quoting the binary line as UTF-8 text.
        "Sample:\n%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\n",
        "Sample:\n%PDF-1.4\n%âãÏÓ\n1 0 obj\n",
        "\n%PDF-1.4 is the header\n",
        "\n%PDF-\n1 0 obj\n",
    ] {
        assert_eq!(
            classify(text.as_bytes(), Some("md")),
            ViewerContentKind::Text,
            "{text:?}"
        );
        assert!(is_renderable_markdown(text.as_bytes(), Some("md"), 100), "{text:?}");
    }
    // The head ends inside the quoted line: a cut letter isn't a byte no text has.
    let cut = "Sample:\n%PDF-1.4\n%âãÏÓ".as_bytes();
    assert_eq!(classify(&cut[..cut.len() - 1], None), ViewerContentKind::Text);
}

/// A container that stores a PDF as it is has the whole header inside its own first bytes.
/// With only a blank line in front, what follows the header has to be a PDF object.
#[test]
fn a_note_below_a_pdf_header_stays_text() {
    for next in ["is how every PDF starts", "1 2 three", "1 x obj", "one 0 obj", "1 0"] {
        let note = format!("\n%PDF-1.7\n{next}\n");
        assert_eq!(
            classify(note.as_bytes(), Some("txt")),
            ViewerContentKind::Text,
            "{next}"
        );
    }
    assert_eq!(classify(b"\n%PDF-1.7\n1 0 obj\n", None), ViewerContentKind::Pdf);
}

#[test]
fn a_container_holding_a_pdf_is_not_the_pdf() {
    let body = [b"%PDF-1.4\n", BINARY_MARK, b"1 0 obj\n"].concat();
    let mut tar = b"report.pdf\n".to_vec();
    tar.resize(512, 0);
    tar.extend(&body);
    let zip = [b"PK\x03\x04\x0A\x00\x00\x00report\n".as_slice(), &body].concat();
    assert_eq!(classify(&tar, Some("tar")), ViewerContentKind::Text);
    assert_eq!(classify(&zip, Some("zip")), ViewerContentKind::Text);
    // A picture's own signature wins over anything further in.
    let picture = [b"\xFF\xD8\xFF\xE0\n".as_slice(), &body].concat();
    assert_eq!(classify(&picture, Some("jpg")), ViewerContentKind::Image);
}

#[test]
fn magic_beats_extension() {
    // A PDF wearing a `.jpg` extension is a PDF (magic decides, never the extension).
    assert_eq!(classify(b"%PDF-1.4\n...", Some("jpg")), ViewerContentKind::Pdf);
    // Plain text wearing a `.png` extension stays text.
    assert_eq!(
        classify(b"hello world, not a png", Some("png")),
        ViewerContentKind::Text
    );
}

#[test]
fn plain_text_classifies_as_text() {
    assert_eq!(classify(b"the quick brown fox\n", Some("txt")), ViewerContentKind::Text);
    assert_eq!(classify(b"fn main() {}\n", Some("rs")), ViewerContentKind::Text);
}

#[test]
fn empty_and_short_heads_classify_as_text() {
    assert_eq!(classify(b"", Some("png")), ViewerContentKind::Text);
    assert_eq!(classify(&[0xFF], Some("jpg")), ViewerContentKind::Text); // too short for FF D8 FF
    assert_eq!(classify(&[0xFF, 0xD8], Some("jpg")), ViewerContentKind::Text);
}

// --- SVG: conservative, extension-gated ---

#[test]
fn svg_root_with_svg_ext_classifies_as_image() {
    assert_eq!(
        classify(b"<svg xmlns=\"http://www.w3.org/2000/svg\"></svg>", Some("svg")),
        ViewerContentKind::Image
    );
}

#[test]
fn svg_root_after_xml_prolog_and_doctype_classifies_as_image() {
    let s = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"x.dtd\">\n<svg width=\"10\">";
    assert_eq!(classify(s, Some("svg")), ViewerContentKind::Image);
}

#[test]
fn svg_root_after_bom_and_comment_classifies_as_image() {
    let mut s = vec![0xEF, 0xBB, 0xBF];
    s.extend_from_slice(b"  <!-- a comment --> <svg>");
    assert_eq!(classify(&s, Some("svg")), ViewerContentKind::Image);
}

#[test]
fn only_the_svg_element_itself_is_an_svg_root() {
    for root in ["<svg/>", "<svg>", "<svg width=\"1\">", "<svg\n>"] {
        assert_eq!(
            classify(root.as_bytes(), Some("svg")),
            ViewerContentKind::Image,
            "{root}"
        );
    }
    assert_eq!(classify(b"<svgish>", Some("svg")), ViewerContentKind::Text);
}

#[test]
fn svg_content_without_svg_ext_stays_text() {
    // Extension gate: SVG markup in a `.txt`/unknown file is not rendered as an image.
    assert_eq!(classify(b"<svg></svg>", Some("txt")), ViewerContentKind::Text);
    assert_eq!(classify(b"<svg></svg>", None), ViewerContentKind::Text);
}

#[test]
fn html_with_inline_svg_and_svg_ext_stays_text() {
    // The root token is `<html>`, not `<svg`, so even a `.svg` extension can't promote it.
    let s = b"<!DOCTYPE html>\n<html><body><svg></svg></body></html>";
    assert_eq!(classify(s, Some("svg")), ViewerContentKind::Text);
}

#[test]
fn svg_ext_but_no_svg_root_stays_text() {
    assert_eq!(classify(b"just some text", Some("svg")), ViewerContentKind::Text);
}

// --- media_mime ---

#[test]
fn media_mime_maps_each_kind() {
    assert_eq!(media_mime(b"%PDF-1.7", ViewerContentKind::Pdf), Some("application/pdf"));
    assert_eq!(
        media_mime(&[0xFF, 0xD8, 0xFF, 0xE0], ViewerContentKind::Image),
        Some("image/jpeg")
    );
    let png = head(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
    assert_eq!(media_mime(&png, ViewerContentKind::Image), Some("image/png"));
    assert_eq!(media_mime(b"GIF89a", ViewerContentKind::Image), Some("image/gif"));
    assert_eq!(media_mime(&bmp_head(40), ViewerContentKind::Image), Some("image/bmp"));
    let mut webp = b"RIFF\x00\x00\x00\x00WEBP".to_vec();
    webp.resize(16, 0);
    assert_eq!(media_mime(&webp, ViewerContentKind::Image), Some("image/webp"));
    assert_eq!(
        media_mime(&[0x49, 0x49, 0x2A, 0x00], ViewerContentKind::Image),
        Some("image/tiff")
    );
    let mut heic = vec![0x00, 0x00, 0x00, 0x18];
    heic.extend_from_slice(b"ftypheic");
    assert_eq!(media_mime(&heic, ViewerContentKind::Image), Some("image/heic"));
    // No raster magic + Image kind == the confirmed-SVG case.
    assert_eq!(media_mime(b"<svg>", ViewerContentKind::Image), Some("image/svg+xml"));
    assert_eq!(media_mime(b"anything", ViewerContentKind::Text), None);
}

// --- looks_binary: the byte-level text-vs-binary answer the agent needs ---

mod looks_binary {
    use super::super::content_kind::looks_binary;
    use super::super::encoding::FileEncoding;

    #[test]
    fn utf16_is_text_even_though_every_other_byte_is_nul() {
        // "hi\n" in UTF-16 LE with a BOM: NULs are code-unit halves, not a binary tell.
        let utf16 = [0xFF, 0xFE, b'h', 0, b'i', 0, b'\n', 0];
        assert!(!looks_binary(&utf16, FileEncoding::Utf16Le));
        assert!(!looks_binary(&utf16, FileEncoding::Utf16Be));
    }

    #[test]
    fn a_nul_in_a_single_byte_encoding_means_binary() {
        assert!(looks_binary(b"abc\0def", FileEncoding::Utf8));
        assert!(looks_binary(b"caf\xE9\0", FileEncoding::Windows1252));
    }

    #[test]
    fn plain_text_with_tabs_newlines_form_feeds_and_escapes_is_text() {
        let text = b"col\tval\r\nnext\x0c\x1b[0mreset\n";
        assert!(!looks_binary(text, FileEncoding::Utf8));
        assert!(
            !looks_binary(b"", FileEncoding::Utf8),
            "an empty head has nothing binary in it"
        );
        assert!(!looks_binary("hello wörld".as_bytes(), FileEncoding::Utf8));
    }

    #[test]
    fn control_bytes_over_five_percent_mean_binary() {
        // 100 bytes, 6 of them C0 controls outside the allowed set: over the 5% line.
        let mut head = vec![b'a'; 100];
        for i in 0..6 {
            head[i * 10] = 0x01;
        }
        assert!(looks_binary(&head, FileEncoding::Utf8));
        // 5 of 100 is exactly 5%: still text (the threshold is "exceeds").
        let mut head = vec![b'a'; 100];
        for i in 0..5 {
            head[i * 10] = 0x02;
        }
        assert!(!looks_binary(&head, FileEncoding::Utf8));
    }
}

mod markdown {
    use super::head;
    use crate::content_kind::{MARKDOWN_RENDER_CAP_BYTES, is_renderable_markdown};

    #[test]
    fn markdown_extensions_render_whatever_their_case() {
        let text = b"# Title\n\nSome *words*.\n";
        for ext in ["md", "MD", "markdown", "Markdown", "mdown", "mkd", "mkdn"] {
            assert!(is_renderable_markdown(text, Some(ext), 100), "{ext} should render");
        }
    }

    #[test]
    fn other_text_extensions_stay_text() {
        let text = b"# Title\n";
        for ext in ["txt", "mdx", "rmd", "html"] {
            assert!(!is_renderable_markdown(text, Some(ext), 100), "{ext} should stay text");
        }
        assert!(!is_renderable_markdown(text, None, 100));
    }

    #[test]
    fn markdown_over_the_cap_stays_text() {
        let text = b"# Title\n";
        assert!(is_renderable_markdown(text, Some("md"), MARKDOWN_RENDER_CAP_BYTES));
        assert!(!is_renderable_markdown(text, Some("md"), MARKDOWN_RENDER_CAP_BYTES + 1));
    }

    #[test]
    fn a_binary_or_media_file_named_md_is_not_rendered_as_markdown() {
        let png = head(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
        assert!(!is_renderable_markdown(&png, Some("md"), 100));
        assert!(!is_renderable_markdown(b"%PDF-1.7\n", Some("md"), 100));
        assert!(!is_renderable_markdown(
            b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0",
            Some("md"),
            100
        ));
    }

    #[test]
    fn an_empty_markdown_file_renders() {
        assert!(is_renderable_markdown(b"", Some("md"), 0));
    }

    #[test]
    fn a_utf16_markdown_file_renders() {
        let utf16: Vec<u8> = "\u{feff}# Hi\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(is_renderable_markdown(&utf16, Some("md"), 100));
    }
}
