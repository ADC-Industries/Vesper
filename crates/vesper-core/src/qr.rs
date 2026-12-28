//! A text as a QR code: an SVG document, black on white with a 4-module margin (a phone's
//! pairing link in Cantor, an off-site join token in Vesper Site Manager ▸ Pairing codes).

/// `text` as a QR code, an SVG document (black on white, a 4-module margin); empty when the
/// text is too long for one.
pub fn qr_svg(text: &str) -> String {
    use qrcodegen::{QrCode, QrCodeEcc};
    let Ok(qr) = QrCode::encode_text(text, QrCodeEcc::Medium) else {
        return String::new();
    };
    let n = qr.size();
    let border = 4;
    let mut path = String::new();
    for y in 0..n {
        for x in 0..n {
            if qr.get_module(x, y) {
                path.push_str(&format!("M{},{}h1v1h-1z", x + border, y + border));
            }
        }
    }
    let size = n + border * 2;
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {size} {size}\" shape-rendering=\"crispEdges\"><rect width=\"100%\" height=\"100%\" fill=\"#fff\"/><path d=\"{path}\" fill=\"#000\"/></svg>"
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_text_becomes_an_svg_and_too_long_a_text_none() {
        let svg = super::qr_svg("IDNJ1-example");
        assert!(
            svg.starts_with("<svg") && svg.contains("<path d=\"M"),
            "{svg}"
        );
        assert_eq!(super::qr_svg(&"x".repeat(8000)), "");
    }
}
