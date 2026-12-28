//! Weather tokens in signage slides' text: `{weather.temp}`, `{weather.tomorrow.high}`, …
//! ([`TOKENS`]). A presentation slide or an announcement played on a signage channel has its
//! tokens replaced as it is drawn; a text box holding nothing but `{weather.icon}` (or
//! `{weather.tomorrow.icon}`) draws the icon in its place ([`super::icons`]). With no weather
//! (off, no place, nothing read yet, or older than 6 hours) the tokens are empty and icon boxes
//! draw nothing. A slide that used a token gets Open-Meteo's credit along its bottom edge.
//! Unknown `{…}` text is left as it is.

use super::icons;
use model::{Color, Element, ElementId, ElementKind, Rect, Slide, TextAlign};
use protocol::SignageWeather;

/// The weather a slide's tokens show.
#[derive(Clone, Copy, Debug)]
pub struct Wx<'a> {
    /// The forecast.
    pub weather: &'a SignageWeather,
    /// The place's name.
    pub place: &'a str,
    /// `°F` or `°C`.
    pub unit: &'static str,
}

/// Every token, with what it shows (Oriel lists the same in the editor's insert menu).
pub const TOKENS: [(&str, &str); 17] = [
    ("weather.place", "The place's name"),
    ("weather.temp", "Temperature now (47°)"),
    ("weather.text", "The sky now in words (Light rain)"),
    ("weather.high", "Today's high"),
    ("weather.low", "Today's low"),
    ("weather.rain", "Today's chance of rain or snow (80%)"),
    (
        "weather.icon",
        "The icon now (alone in a text box: drawn; else its name)",
    ),
    ("weather.unit", "F or C (after a temperature: 47°F)"),
    ("weather.credit", "Weather data by Open-Meteo.com"),
    ("weather.updated", "When the forecast was read (10:42)"),
    ("weather.tomorrow.day", "Tomorrow's weekday (Thursday)"),
    ("weather.tomorrow.text", "Tomorrow's sky in words"),
    ("weather.tomorrow.high", "Tomorrow's high"),
    ("weather.tomorrow.low", "Tomorrow's low"),
    ("weather.tomorrow.rain", "Tomorrow's chance of rain or snow"),
    ("weather.tomorrow.icon", "Tomorrow's icon"),
    ("weather.tomorrow.date", "Tomorrow's date (YYYY-MM-DD)"),
];

/// A temperature as shown: whole degrees ("47°", never "-0°").
pub fn degrees(t: f64) -> String {
    let r = t.round();
    format!("{}°", if r == 0.0 { 0.0 } else { r })
}

/// A date's weekday ("Thursday"; `""` when it isn't a date).
pub fn weekday(date: &str) -> String {
    chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
        .map(|d| d.format("%A").to_string())
        .unwrap_or_default()
}

/// A token's text (`name` without braces): `None` for a name that isn't a weather token,
/// `Some("")` for one with no weather.
pub fn value(name: &str, wx: Option<&Wx<'_>>) -> Option<String> {
    if !TOKENS.iter().any(|(t, _)| *t == name) {
        return None;
    }
    let Some(wx) = wx else {
        return Some(String::new());
    };
    let w = wx.weather;
    let tomorrow = w.days.get(1);
    let pct = |p: Option<u8>| p.map(|p| format!("{p}%")).unwrap_or_default();
    let t =
        |f: &dyn Fn(&protocol::SignageWeatherDay) -> String| tomorrow.map(f).unwrap_or_default();
    Some(match name {
        "weather.place" => wx.place.to_string(),
        "weather.temp" => degrees(w.temperature),
        "weather.text" => w.summary.clone(),
        "weather.high" => degrees(w.high),
        "weather.low" => degrees(w.low),
        "weather.rain" => pct(w.days.first().and_then(|d| d.precipitation)),
        "weather.icon" => w.icon.clone(),
        "weather.unit" => wx.unit.trim_start_matches('°').to_string(),
        "weather.credit" => w.credit.clone(),
        "weather.updated" => chrono::DateTime::from_timestamp_millis(w.read_at as i64)
            .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string())
            .unwrap_or_default(),
        "weather.tomorrow.day" => t(&|d| weekday(&d.date)),
        "weather.tomorrow.text" => t(&|d| d.summary.clone()),
        "weather.tomorrow.high" => t(&|d| degrees(d.high)),
        "weather.tomorrow.low" => t(&|d| degrees(d.low)),
        "weather.tomorrow.rain" => t(&|d| pct(d.precipitation)),
        "weather.tomorrow.icon" => t(&|d| d.icon.clone()),
        "weather.tomorrow.date" => t(&|d| d.date.clone()),
        _ => String::new(),
    })
}

/// `text` with its weather tokens replaced, and whether it had any.
pub fn substitute(text: &str, wx: Option<&Wx<'_>>) -> (String, bool) {
    let mut out = String::with_capacity(text.len());
    let mut used = false;
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => match value(after[..close].trim(), wx) {
                Some(v) => {
                    out.push_str(&v);
                    used = true;
                    rest = &after[close + 1..];
                }
                None => {
                    out.push('{');
                    rest = after;
                }
            },
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    (out, used)
}

/// The icon a text box asks for when its whole text is an icon token.
fn icon_box(e: &Element) -> Option<&'static str> {
    let ElementKind::Text { text, .. } = &e.kind else {
        return None;
    };
    let all: String = text
        .paragraphs
        .iter()
        .flat_map(|p| p.runs.iter().map(|r| r.text.as_str()))
        .collect();
    match all.trim() {
        "{weather.icon}" => Some("now"),
        "{weather.tomorrow.icon}" => Some("tomorrow"),
        _ => None,
    }
}

/// Replaces the weather tokens in a slide's text boxes (live-data boxes are left alone) and
/// draws icon boxes; `canvas` is the slide's size, for the credit. True when it had a token.
pub fn apply(slide: &mut Slide, canvas: model::Size, wx: Option<&Wx<'_>>) -> bool {
    let mut used = false;
    let mut out = Vec::with_capacity(slide.elements.len());
    for mut e in std::mem::take(&mut slide.elements) {
        if e.data_link.is_some() {
            out.push(e);
            continue;
        }
        if let Some(which) = icon_box(&e) {
            used = true;
            let name = wx.map_or("", |wx| match which {
                "now" => wx.weather.icon.as_str(),
                _ => wx.weather.days.get(1).map_or("", |d| d.icon.as_str()),
            });
            // The box keeps its fill and frame (a panel behind the icon) without its text;
            // the icon's shapes get IDs that follow from the box's.
            if let ElementKind::Text { text, .. } = &mut e.kind {
                text.paragraphs.clear();
            }
            let base = e.id.0;
            let bounds = e.bounds;
            let hidden = e.hidden;
            out.push(e);
            for (i, mut p) in icons::elements(name, bounds).into_iter().enumerate() {
                p.id = ElementId(uuid::Uuid::new_v5(&base, format!("icon{i}").as_bytes()));
                p.hidden = hidden;
                out.push(p);
            }
            continue;
        }
        if let ElementKind::Text { text, .. } = &mut e.kind {
            for p in &mut text.paragraphs {
                for r in &mut p.runs {
                    if r.text.contains('{') {
                        let (t, u) = substitute(&r.text, wx);
                        used |= u;
                        r.text = t;
                    }
                }
            }
        }
        out.push(e);
    }
    slide.elements = out;
    if used && let Some(wx) = wx {
        slide
            .elements
            .push(credit(slide.id.0, canvas, &wx.weather.credit));
    }
    used
}

/// The weather's credit as a small line along the bottom right of a slide of `canvas`.
pub fn credit(base: uuid::Uuid, canvas: model::Size, text: &str) -> Element {
    let k = canvas.height / 1080.0;
    let mut e = super::compose::label(
        Rect::new(
            canvas.width * 0.5,
            canvas.height - 40.0 * k,
            canvas.width * 0.5 - 24.0 * k,
            32.0 * k,
        ),
        text,
        20.0 * k,
        Color::rgba(1.0, 1.0, 1.0, 0.7),
        TextAlign::Right,
    );
    e.id = ElementId(uuid::Uuid::new_v5(&base, b"weather-credit"));
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use model::{Paragraph, Size, TextBox};
    use protocol::SignageWeatherDay;

    fn weather() -> SignageWeather {
        let day =
            |date: &str, code: i32, summary: &str, icon: &str, high, low, p| SignageWeatherDay {
                date: date.into(),
                code,
                summary: summary.into(),
                icon: icon.into(),
                high,
                low,
                precipitation: p,
            };
        SignageWeather {
            temperature: -0.3,
            high: 3.6,
            low: -4.2,
            summary: "Light snow".into(),
            code: 71,
            icon: "snow".into(),
            days: vec![
                day("2026-11-25", 71, "Light snow", "snow", 3.6, -4.2, Some(70)),
                day("2026-11-26", 0, "Clear", "clear", 5.0, -2.0, None),
            ],
            read_at: 0,
            credit: super::super::weather::CREDIT.into(),
        }
    }

    #[test]
    fn tokens_are_replaced() {
        let w = weather();
        let wx = Wx {
            weather: &w,
            place: "Springfield",
            unit: "°C",
        };
        let (t, used) = substitute(
            "{weather.place}: {weather.temp}{weather.unit} {weather.text}, \
             H {weather.high} L {weather.low}, {weather.rain}",
            Some(&wx),
        );
        assert!(used);
        assert_eq!(t, "Springfield: 0°C Light snow, H 4° L -4°, 70%");
        let (t, _) = substitute(
            "{weather.tomorrow.day} ({weather.tomorrow.date}): {weather.tomorrow.text} \
             {weather.tomorrow.high}/{weather.tomorrow.low} {weather.tomorrow.rain}|{weather.tomorrow.icon}",
            Some(&wx),
        );
        assert_eq!(t, "Thursday (2026-11-26): Clear 5°/-2° |clear");
        // Unknown names and stray braces stay as they are.
        let (t, used) = substitute("{name} {weather.nope} { {weather.icon", Some(&wx));
        assert_eq!(
            (t.as_str(), used),
            ("{name} {weather.nope} { {weather.icon", false)
        );
        // No weather: the tokens are empty.
        let (t, used) = substitute("It is {weather.temp} in {weather.place}.", None);
        assert_eq!((t.as_str(), used), ("It is  in .", true));
        assert_eq!(TOKENS.len(), 17);
        for (name, _) in TOKENS {
            assert!(value(name, Some(&wx)).is_some(), "{name}");
        }
    }

    #[test]
    fn a_slide_gets_its_tokens_icons_and_the_credit() {
        let w = weather();
        let wx = Wx {
            weather: &w,
            place: "Springfield",
            unit: "°F",
        };
        let text = |s: &str, r: Rect| {
            Element::text(
                r,
                TextBox {
                    paragraphs: Paragraph::from_lines(s),
                    ..TextBox::default()
                },
            )
        };
        let mut slide = Slide::new();
        slide.elements.push(text(
            "Now {weather.temp}",
            Rect::new(0.0, 0.0, 800.0, 200.0),
        ));
        slide.elements.push(text(
            " {weather.icon} ",
            Rect::new(1000.0, 100.0, 300.0, 300.0),
        ));
        slide
            .elements
            .push(text("No tokens", Rect::new(0.0, 500.0, 800.0, 100.0)));
        let plain = |e: &Element| match &e.kind {
            ElementKind::Text { text, .. } => text
                .paragraphs
                .iter()
                .flat_map(|p| p.runs.iter().map(|r| r.text.clone()))
                .collect::<String>(),
            _ => String::new(),
        };
        let mut s = slide.clone();
        assert!(apply(&mut s, Size::HD, Some(&wx)));
        assert_eq!(plain(&s.elements[0]), "Now 0°");
        // The icon box is emptied and followed by the snow icon's shapes, inside its box.
        assert_eq!(plain(&s.elements[1]), "");
        let n = icons::elements("snow", Rect::new(1000.0, 100.0, 300.0, 300.0)).len();
        for e in &s.elements[2..2 + n] {
            assert!(matches!(e.kind, ElementKind::Shape { .. }));
            assert!(e.bounds.x >= 1000.0 && e.bounds.y >= 100.0);
        }
        assert_eq!(plain(&s.elements[2 + n]), "No tokens");
        // The credit closes the slide.
        let last = s.elements.last().unwrap();
        assert_eq!(plain(last), super::super::weather::CREDIT);
        assert_eq!(s.elements.len(), 3 + n + 1);
        // The same slide drawn again has the same IDs (the renderer knows it).
        let mut again = slide.clone();
        apply(&mut again, Size::HD, Some(&wx));
        let ids = |s: &Slide| s.elements.iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(&s), ids(&again));
        // No weather: empty tokens, no icon, no credit.
        let mut s = slide.clone();
        assert!(apply(&mut s, Size::HD, None));
        assert_eq!(s.elements.len(), 3);
        assert_eq!(plain(&s.elements[0]), "Now ");
        // A slide without tokens is left as it is.
        let mut s = Slide::new();
        s.elements
            .push(text("Welcome", Rect::new(0.0, 0.0, 10.0, 10.0)));
        let before = s.clone();
        assert!(!apply(&mut s, Size::HD, Some(&wx)));
        assert_eq!(s, before);
    }

    #[test]
    fn degrees_and_weekdays() {
        assert_eq!(degrees(47.4), "47°");
        assert_eq!(degrees(-0.4), "0°");
        assert_eq!(degrees(-3.5), "-4°");
        assert_eq!(weekday("2026-11-29"), "Sunday");
        assert_eq!(weekday("soon"), "");
    }
}
