//! Vesper's own diagnostics (`docs/MOSAIC-DISPLAY-PLAN.md` §8): the structure each product
//! answers `GET /api/v1/diagnostics` with on loopback, shown next to IDN's network checks
//! ([`crate::idn_doctor`]).
//!
//! A [`DiagReport`] has sections (a product's area: "Display box", …), each with checks
//! `{id, mark, text, hint}`; [`DiagReport::finish`] puts problems first (sections, and checks
//! inside each section), gives each section its worst mark and writes the headline. IDN's
//! network checks come along as they are ([`DiagReport::idn`]): the same report Oriel's
//! Diagnostics dialog and the Launcher already show.
//!
//! First answered by Vesper Mosaic Display (`GET diagnostics` on the box, [`crate::mosaic_box`];
//! its section [`BOX_SECTION`]), which the site's server fetches for Vesper Site Manager ▸ Devices
//! (`GET /api/v1/mosaic/boxes/{machine}/diagnostics`).

use crate::IdnDoctorReport;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The display box's section ([`DiagSection::id`]).
pub const BOX_SECTION: &str = "displayBox";

/// How a check came out, from best to worst.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DiagMark {
    /// Fine.
    Ok,
    /// Not checked here, or not reported by this version (the text says which); not a problem.
    Skipped,
    /// Works, but worth checking.
    Warn,
    /// A problem: something doesn't work.
    Fail,
}

impl DiagMark {
    /// How much it matters: skipped counts as fine.
    pub fn weight(self) -> u8 {
        match self {
            DiagMark::Ok | DiagMark::Skipped => 0,
            DiagMark::Warn => 1,
            DiagMark::Fail => 2,
        }
    }
}

/// One check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiagCheck {
    /// A stable id (`box.enrolled`, `screen.2`, …).
    pub id: String,
    /// How it came out.
    pub mark: DiagMark,
    /// What was found, for people.
    pub text: String,
    /// What to do about it (only when there is something to do).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub hint: Option<String>,
}

impl DiagCheck {
    /// A check without a hint.
    pub fn new(id: impl Into<String>, mark: DiagMark, text: impl Into<String>) -> Self {
        DiagCheck {
            id: id.into(),
            mark,
            text: text.into(),
            hint: None,
        }
    }

    /// With what to do about it.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

/// A section of checks (a product's area).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiagSection {
    /// A stable id ([`BOX_SECTION`], …).
    pub id: String,
    /// Its heading.
    pub title: String,
    /// The worst mark of its checks (`skipped` when none was checked).
    pub mark: DiagMark,
    /// Its checks, problems first.
    pub checks: Vec<DiagCheck>,
}

/// A product's diagnostics: its sections and, where it ran them, IDN's network checks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DiagReport {
    /// The product (`vesper-mosaic-display`, …).
    pub product: String,
    /// Its version.
    pub version: String,
    /// When the report was made, Unix time in milliseconds.
    pub at_unix_ms: u64,
    /// The worst mark of all sections.
    pub mark: DiagMark,
    /// The headline for people.
    pub headline: String,
    /// How many checks failed.
    pub problems: u32,
    /// How many checks have a warning.
    pub warnings: u32,
    /// The sections, problems first.
    pub sections: Vec<DiagSection>,
    /// IDN's network checks on the machine, the last run (absent: not run yet, or not run by
    /// this product).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub idn: Option<IdnDoctorReport>,
    /// IDN's network checks are running now: ask again in a few seconds for a newer `idn`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub idn_pending: bool,
}

impl DiagReport {
    /// A report of `sections`, finished ([`finish`](Self::finish)).
    pub fn new(
        product: impl Into<String>,
        version: impl Into<String>,
        at_unix_ms: u64,
        sections: Vec<DiagSection>,
    ) -> Self {
        let mut r = DiagReport {
            product: product.into(),
            version: version.into(),
            at_unix_ms,
            mark: DiagMark::Skipped,
            headline: String::new(),
            problems: 0,
            warnings: 0,
            sections,
            idn: None,
            idn_pending: false,
        };
        r.finish();
        r
    }

    /// A section of the report (by id).
    pub fn section(&self, id: &str) -> Option<&DiagSection> {
        self.sections.iter().find(|s| s.id == id)
    }

    /// Puts problems first (sections, and checks inside each, otherwise in their order), and
    /// fills in each section's mark, the counts, the report's mark and its headline. IDN's
    /// checks have their own headline and don't count here.
    pub fn finish(&mut self) {
        for s in &mut self.sections {
            s.checks.sort_by_key(|c| std::cmp::Reverse(c.mark.weight()));
            s.mark = worst(s.checks.iter().map(|c| c.mark));
        }
        self.sections
            .sort_by_key(|s| std::cmp::Reverse(s.mark.weight()));
        self.mark = worst(self.sections.iter().map(|s| s.mark));
        let all = self.sections.iter().flat_map(|s| &s.checks);
        self.problems = all.clone().filter(|c| c.mark == DiagMark::Fail).count() as u32;
        self.warnings = all.filter(|c| c.mark == DiagMark::Warn).count() as u32;
        self.headline = match (self.problems, self.warnings) {
            (0, 0) => "Everything checked works.".into(),
            (0, 1) => "No problems; one thing is worth checking.".into(),
            (0, w) => format!("No problems; {w} things are worth checking."),
            (1, _) => "One problem needs fixing.".into(),
            (p, _) => format!("{p} problems need fixing."),
        };
    }

    /// The report as text for support: the headline, each section and check (mark, text,
    /// hint), then IDN's checks ([`IdnDoctorReport::to_text`]). Callers redact it.
    pub fn to_text(&self) -> String {
        let mut t = format!("{} {}: {}\n", self.product, self.version, self.headline);
        for s in &self.sections {
            t.push_str(&format!("\n{}\n", s.title));
            for c in &s.checks {
                let m = match c.mark {
                    DiagMark::Ok => "[ok]",
                    DiagMark::Skipped => "[--]",
                    DiagMark::Warn => "[!]",
                    DiagMark::Fail => "[X]",
                };
                t.push_str(&format!("  {m} {}\n", c.text));
                if let Some(h) = &c.hint {
                    t.push_str(&format!("      Fix: {h}\n"));
                }
            }
        }
        if let Some(idn) = &self.idn {
            t.push('\n');
            t.push_str(&idn.to_text());
        }
        t
    }
}

/// The worst mark that counts (`skipped` when there are only skipped ones, or none).
fn worst(marks: impl Iterator<Item = DiagMark>) -> DiagMark {
    marks
        .filter(|m| *m != DiagMark::Skipped)
        .max()
        .unwrap_or(DiagMark::Skipped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn section(id: &str, checks: Vec<DiagCheck>) -> DiagSection {
        DiagSection {
            id: id.into(),
            title: id.into(),
            mark: DiagMark::Ok,
            checks,
        }
    }

    #[test]
    fn problems_come_first_and_set_the_headline() {
        let r = DiagReport::new(
            "vesper-mosaic-display",
            "0.2.0",
            1,
            vec![
                section("fine", vec![DiagCheck::new("a", DiagMark::Ok, "fine")]),
                section(
                    BOX_SECTION,
                    vec![
                        DiagCheck::new("b", DiagMark::Ok, "ok"),
                        DiagCheck::new("c", DiagMark::Skipped, "not reported"),
                        DiagCheck::new("d", DiagMark::Warn, "slow"),
                        DiagCheck::new("e", DiagMark::Fail, "broken").hint("fix it"),
                    ],
                ),
                section(
                    "unchecked",
                    vec![DiagCheck::new("f", DiagMark::Skipped, "-")],
                ),
            ],
        );
        assert_eq!(r.sections[0].id, BOX_SECTION);
        assert_eq!(r.sections[0].mark, DiagMark::Fail);
        let ids: Vec<_> = r.sections[0].checks.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["e", "d", "b", "c"]);
        assert_eq!(r.section("unchecked").unwrap().mark, DiagMark::Skipped);
        assert_eq!((r.problems, r.warnings, r.mark), (1, 1, DiagMark::Fail));
        assert_eq!(r.headline, "One problem needs fixing.");
        assert!(r.to_text().contains("[X] broken\n      Fix: fix it"));

        let ok = DiagReport::new("p", "1", 0, vec![section("s", vec![])]);
        assert_eq!(
            (ok.mark, ok.headline.as_str()),
            (DiagMark::Skipped, "Everything checked works.")
        );
    }

    #[test]
    fn round_trips_in_camel_case() {
        let mut r = DiagReport::new(
            "vesper-mosaic-display",
            "0.2.0",
            5,
            vec![section(
                BOX_SECTION,
                vec![DiagCheck::new("box.enrolled", DiagMark::Warn, "t").hint("h")],
            )],
        );
        r.idn_pending = true;
        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(j["atUnixMs"], 5);
        assert_eq!(j["idnPending"], true);
        assert_eq!(
            j["sections"][0]["checks"][0],
            json!({"id": "box.enrolled", "mark": "warn", "text": "t", "hint": "h"})
        );
        assert!(!j.as_object().unwrap().contains_key("idn"));
        let back: DiagReport = serde_json::from_value(j).unwrap();
        assert_eq!(back, r);
    }
}
