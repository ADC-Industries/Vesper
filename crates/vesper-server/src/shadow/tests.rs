//! A made-up show with everything a plan can look up, walked at random: what each level of
//! documents draws against what today's full documents draw.

use super::*;
use crate::show::TimerOp;
use model::{Layer, PlaylistId, PlaylistItemId};
use serde_json::json;
use std::path::Path;

/// A small generator with a fixed seed (the same show and walk every time).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        let i = self.below(v.len());
        &v[i]
    }
    fn id(&mut self) -> String {
        uuid::Uuid::from_u64_pair(self.next(), self.next()).to_string()
    }
}

const RECT: [f64; 4] = [100.0, 100.0, 800.0, 300.0];

fn text(r: &mut Rng, t: &str) -> Value {
    json!({
        "id": r.id(), "name": "T",
        "bounds": {"x": RECT[0], "y": RECT[1], "width": RECT[2], "height": RECT[3]},
        "kind": {"type": "text", "text": {"paragraphs": [{"runs": [{"text": t}]}]}},
    })
}

fn filled(r: &mut Rng, fill: Value) -> Value {
    json!({
        "id": r.id(), "name": "F",
        "bounds": {"x": 0.0, "y": 0.0, "width": 400.0, "height": 300.0},
        "kind": {"type": "shape"}, "fill": {"enabled": true, "kind": fill},
    })
}

struct Show {
    data: ShowData,
    items: Vec<(PlaylistId, PlaylistItemId)>,
}

/// Writes the show to `dir` and loads it.
fn show(dir: &Path, r: &mut Rng, songs: usize) -> Show {
    let put = |section: &str, kind: &str, d: &Value| {
        let id = d["id"].as_str().or(d["input"].as_str()).expect("an id");
        let at = dir.join(section).join(kind);
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join(format!("{id}.json")), d.to_string()).unwrap();
    };
    std::fs::create_dir_all(dir.join("media")).unwrap();
    // Media: 40 images and 10 "videos"; one in eight has no file.
    let mut images = Vec::new();
    let mut videos = Vec::new();
    for i in 0..50 {
        let id = r.id();
        let (kind, ext) = if i < 40 {
            ("image", "png")
        } else {
            ("video", "mp4")
        };
        if !r.one_in(8) {
            std::fs::write(dir.join(format!("media/m{i}.{ext}")), b"x").unwrap();
        }
        put(
            "portable",
            "mediaAsset",
            &json!({
                "id": id, "name": format!("Media {i}"), "kind": kind,
                "location": {"type": "managed", "sha256": format!("m{i}"), "extension": ext},
            }),
        );
        if i < 40 { &mut images } else { &mut videos }.push(id);
    }
    // Video inputs, some bound.
    let mut inputs = Vec::new();
    for i in 0..4 {
        let id = r.id();
        put(
            "portable",
            "videoInput",
            &json!({"id": id, "name": format!("Camera {i}"), "sortKey": format!("{i}")}),
        );
        if i < 3 {
            put(
                "machine",
                "inputBinding",
                &json!({"input": id, "source": {"type": "idn", "sourceName": format!("BOX (Cam {i})")}}),
            );
        }
        inputs.push(id);
    }
    let timers: Vec<String> = (0..4)
        .map(|i| {
            let id = r.id();
            let kind = match i {
                0 | 1 => json!({"type": "countdown", "seconds": 60.0 * (i + 1) as f64}),
                2 => json!({"type": "countdownToTime", "secondsAfterMidnight": 36000.0}),
                _ => json!({"type": "elapsed", "end": 30.0}),
            };
            put("portable", "timer", &json!({"id": id, "name": format!("Timer {i}"), "sortKey": format!("{i}"), "kind": kind}));
            id
        })
        .collect();
    let messages_ids: Vec<String> = (0..5).map(|_| r.id()).collect();
    // Themes: a text slot, sometimes a picture.
    let themes: Vec<(String, String)> = (0..5)
        .map(|i| {
            let (id, slide) = (r.id(), r.id());
            let mut slot = text(r, "");
            slot["placeholder"] = json!({"kind": "text", "name": "text1"});
            let mut els = vec![slot];
            if r.one_in(2) {
                let a = r.pick(&images).clone();
                els.push(filled(r, json!({"type": "media", "asset": a})));
            }
            let sid = r.id();
            put("portable", "theme", &json!({
                "id": id, "name": format!("Theme {i}"), "canvasSize": {"width": 1920.0, "height": 1080.0},
                "secondLanguage": {"scale": 0.5 + 0.1 * i as f64},
                "slides": [{"id": slide, "name": "Lyrics", "slide": {"id": sid, "elements": els}}],
            }));
            (id, slide)
        })
        .collect();
    let template = |t: &(String, String)| json!({"theme": {"id": t.0}, "slide": t.1});
    // Data links and conditions of every kind, for slides and stage layouts.
    let links = [
        json!({"type": "slideText"}),
        json!({"type": "slideText", "which": "next"}),
        json!({"type": "slideNotes"}),
        json!({"type": "slideNotes", "which": "next"}),
        json!({"type": "slideImage"}),
        json!({"type": "slideImage", "which": "next"}),
        json!({"type": "slideLabel", "which": "next"}),
        json!({"type": "sectionName"}),
        json!({"type": "sectionName", "which": "nextSlide"}),
        json!({"type": "sectionName", "which": "nextSection"}),
        json!({"type": "slideCount"}),
        json!({"type": "playlistItemName"}),
        json!({"type": "playlistItemName", "which": "next"}),
        json!({"type": "playlistItemName", "which": "currentHeader"}),
        json!({"type": "playlistItemName", "which": "nextHeader"}),
        json!({"type": "playlistItemName", "which": "playlist"}),
        json!({"type": "timer"}),
        json!({"type": "timer", "timer": {"id": timers[2]}}),
        json!({"type": "message"}),
        json!({"type": "ccliText"}),
        json!({"type": "presentationName"}),
        json!({"type": "presentationNotes"}),
        json!({"type": "songArtwork"}),
        json!({"type": "chordChart"}),
        json!({"type": "chordChart", "which": "next"}),
        json!({"type": "songKey"}),
    ];
    let conditions = [
        json!({"type": "timer", "timer": {"id": timers[0]}, "state": "isRunning"}),
        json!({"type": "videoInput", "input": {"id": inputs[0]}}),
        json!({"type": "message", "message": {"id": messages_ids[0]}}),
        json!({"type": "message", "message": {"id": messages_ids[1]}, "active": false}),
        json!({"type": "stageMessage"}),
        json!({"type": "layer", "layer": "media"}),
        json!({"type": "layer", "layer": "props", "active": false}),
        json!({"type": "playlistItem", "which": "next"}),
        json!({"type": "playlistItem", "which": "nextHeader"}),
        json!({"type": "playlistItem", "which": "currentHeader", "active": false}),
        json!({"type": "playlistItem", "which": "playlist"}),
    ];
    let linked = |r: &mut Rng, l: &Value| {
        let mut e = text(r, "design");
        e["dataLink"] = l.clone();
        if r.one_in(3) {
            e["visibility"] = json!([r.pick(&conditions).clone()]);
        }
        e
    };
    for (i, id) in messages_ids.iter().enumerate() {
        let mut m = json!({
            "id": id, "name": format!("Message {i}"), "sortKey": format!("{i}"),
            "text": "Call {who} {left} {clock}",
            "tokens": [
                {"name": "who", "kind": {"type": "text", "defaultValue": "me"}},
                {"name": "left", "kind": {"type": "timer", "timer": {"id": timers[1]}}},
            ],
        });
        if i % 2 == 0 {
            m["template"] = template(r.pick(&themes));
        }
        put("portable", "message", &m);
    }
    for i in 0..6 {
        let id = r.id();
        let l = r.pick(&links).clone();
        let mut els = vec![text(r, &format!("Prop {i}")), linked(r, &l)];
        if r.one_in(2) {
            let a = r.pick(&images).clone();
            els.push(filled(r, json!({"type": "media", "asset": a})));
        }
        let sid = r.id();
        put(
            "portable",
            "prop",
            &json!({
                "id": id, "name": format!("Prop {i}"), "sortKey": format!("{i}"),
                "size": {"width": 1920.0, "height": 1080.0}, "slide": {"id": sid, "elements": els},
            }),
        );
    }
    // Stage layouts: every link in one of them.
    let layouts: Vec<String> = (0..5)
        .map(|i| {
            let id = r.id();
            let mut els: Vec<Value> = links
                .iter()
                .skip(i)
                .step_by(if i == 0 { 1 } else { 5 })
                .map(|l| linked(r, l))
                .collect();
            if i == 3 {
                let a = r.pick(&images).clone();
                els.push(filled(r, json!({"type": "media", "asset": a})));
            }
            let sid = r.id();
            put("portable", "stageLayout", &json!({
                "id": id, "name": format!("Layout {i}"), "sortKey": format!("{i}"),
                "size": {"width": 1920.0, "height": 1080.0}, "slide": {"id": sid, "elements": els},
            }));
            id
        })
        .collect();
    let masks: Vec<String> = (0..2)
        .map(|i| {
            let (id, sid) = (r.id(), r.id());
            let a = r.pick(&images).clone();
            let e = filled(r, json!({"type": "media", "asset": a}));
            put("portable", "mask", &json!({
                "id": id, "name": format!("Mask {i}"), "sortKey": format!("{i}"),
                "size": {"width": 1920.0, "height": 1080.0}, "slide": {"id": sid, "elements": [e]},
            }));
            id
        })
        .collect();
    let mut audience = Vec::new();
    let mut stage = Vec::new();
    for i in 0..5 {
        let id = r.id();
        let mut s = json!({
            "id": id, "name": format!("Screen {i}"), "sortKey": format!("{i}"),
            "size": {"width": 1920.0, "height": 1080.0},
        });
        if i >= 3 {
            s["kind"] = json!({"type": "stage"});
            s["mask"] = json!(masks[0]);
            stage.push(id);
        } else {
            audience.push(id);
        }
        put("portable", "screen", &s);
    }
    for i in 0..5 {
        let languages = ["auto", "primary", "second", "stacked", "sideBySide"];
        let screens: Vec<Value> = audience
            .iter()
            .map(|s| {
                let mut l = json!({"screen": s, "layers": {
                    "audio": true, "props": true, "messages": true, "announcements": true,
                    "slide": true, "media": !r.one_in(4), "videoInput": true, "mask": true, "captions": true}});
                l["language"] = json!(r.pick(&languages));
                if r.one_in(3) {
                    l["templateOverride"] = template(r.pick(&themes));
                }
                if r.one_in(3) {
                    l["mask"] = json!(r.pick(&masks));
                }
                l
            })
            .collect();
        let st: Vec<Value> = stage
            .iter()
            .map(|s| json!({"screen": s, "layout": {"id": r.pick(&layouts)}}))
            .collect();
        put(
            "portable",
            "look",
            &json!({
                "id": r.id(), "name": format!("Look {i}"), "sortKey": format!("{i}"),
                "screens": screens, "stageScreens": st,
            }),
        );
    }
    let lib = r.id();
    put("portable", "library", &json!({"id": lib, "name": "Songs"}));
    // Songs, with everything a slide can refer to.
    let mut pres = Vec::new();
    for i in 0..songs {
        let id = r.id();
        let mut sections = Vec::new();
        for s in 0..1 + r.below(5) {
            let mut slides = Vec::new();
            for k in 0..1 + r.below(4) {
                let mut first = text(r, &format!("Song {i} part {s} line {k}"));
                if r.one_in(3) {
                    first["kind"]["text"]["paragraphs"][0]["chords"] =
                        json!([{"at": 0, "chord": "G"}]);
                }
                let eid = first["id"].clone();
                let mut els = vec![first];
                if r.one_in(5) {
                    let a = r.pick(&images).clone();
                    els.push(filled(r, json!({"type": "media", "asset": a})));
                }
                if r.one_in(8) {
                    let a = r.pick(&videos).clone();
                    els.push(filled(r, json!({"type": "media", "asset": a})));
                }
                if r.one_in(10) {
                    let n = r.pick(&inputs).clone();
                    els.push(filled(
                        r,
                        json!({"type": "liveSource", "source": "", "input": n}),
                    ));
                }
                if r.one_in(5) {
                    let l = r.pick(&links).clone();
                    els.push(linked(r, &l));
                }
                let mut sl = json!({
                    "id": r.id(), "enabled": !r.one_in(9), "elements": els,
                    "notes": {"paragraphs": [{"runs": [{"text": format!("Note {i}.{s}.{k}")}]}]},
                });
                if r.one_in(4) {
                    let a = r.pick(&images).clone();
                    sl["actions"] = json!([{"id": r.id(), "enabled": true, "kind": {"type": "media", "asset": a, "layer": "background"}}]);
                }
                if r.one_in(3) {
                    sl["translation"] = json!({"language": "es", "texts": [{"element": eid, "paragraphs": [{"runs": [{"text": "Segundo"}]}]}]});
                    if r.one_in(2) {
                        sl["templateOrigin"] = template(r.pick(&themes));
                    }
                }
                if r.one_in(6) {
                    sl["builds"] = json!([{"element": eid, "start": "onNext"}]);
                }
                slides.push(sl);
            }
            sections
                .push(json!({"id": r.id(), "name": format!("Part {s} of {i}"), "slides": slides}));
        }
        let mut arr = Vec::new();
        for a in 0..r.below(3) {
            let ids: Vec<Value> = (0..1 + r.below(6))
                .map(|_| r.pick(&sections)["id"].clone())
                .collect();
            arr.push(json!({"id": r.id(), "name": format!("Arr {a}"), "sections": ids}));
        }
        let mut p = json!({
            "id": id, "name": format!("Song {i}"), "library": lib,
            "canvasSize": {"width": 1920.0, "height": 1080.0},
            "sections": sections, "arrangements": arr,
            "notes": {"paragraphs": [{"runs": [{"text": format!("About {i}")}]}]},
        });
        if !arr.is_empty() && r.one_in(2) {
            p["selectedArrangement"] = r.pick(&arr)["id"].clone();
        }
        if r.one_in(2) {
            p["songInfo"] = json!({
                "title": format!("Song {i}"), "ccliNumber": format!("{}", 1000 + i), "authors": "Nobody",
                "publisher": "None", "copyrightYear": 1900 + i, "display": true, "originalKey": "G",
                "artwork": r.pick(&images),
            });
        }
        if r.one_in(2) {
            p["templateOrigin"] = template(r.pick(&themes));
        }
        if r.one_in(7) {
            p["destination"] = json!("announcements");
        }
        put("portable", "presentation", &p);
        pres.push((id, arr));
    }
    // Playlists with headers far apart, media, inputs, placeholders and songs that are gone.
    let mut items = Vec::new();
    for l in 0..4 {
        let id = r.id();
        let mut list = Vec::new();
        for i in 0..24 {
            let kind = match r.below(12) {
                0 => json!({"type": "header", "name": format!("Header {l}.{i}")}),
                1 => json!({"type": "media", "asset": r.pick(&images), "layer": "background"}),
                2 => json!({"type": "placeholder"}),
                3 => {
                    json!({"type": "presentation", "presentation": {"id": r.id(), "name": "Gone"}})
                }
                4 => {
                    json!({"type": "videoInput", "input": {"id": r.pick(&inputs), "name": "Old name"}})
                }
                _ => {
                    let (p, arr) = r.pick(&pres).clone();
                    // The link's own name is what the song was once called.
                    let mut k = json!({"type": "presentation", "presentation": {"id": p, "name": "Once called"}});
                    if !arr.is_empty() && r.one_in(2) {
                        k["arrangement"] = r.pick(&arr)["id"].clone();
                    }
                    k
                }
            };
            let mut it = json!({"id": r.id(), "enabled": !r.one_in(10), "kind": kind});
            if r.one_in(8) {
                it["name"] = json!(format!("Own name {i}"));
            }
            items.push((
                PlaylistId(id.parse().unwrap()),
                PlaylistItemId(it["id"].as_str().unwrap().parse().unwrap()),
            ));
            list.push(it);
        }
        put(
            "portable",
            "playlistNode",
            &json!({
                "id": id, "name": format!("Playlist {l}"),
                "kind": {"type": "playlist", "purpose": "service", "items": list},
            }),
        );
    }
    let ccli = filled(r, json!({"type": "media", "asset": images[0]}));
    let mut line = text(r, "");
    line["dataLink"] = json!({"type": "ccliText"});
    std::fs::create_dir_all(dir.join("portable/showSettings")).unwrap();
    std::fs::write(
        dir.join("portable/showSettings/00000000-0000-0000-0000-000000000000.json"),
        json!({
            "ccli": {"enabled": true, "showOn": "firstAndLast", "licenseNumber": "42",
                "template": {"id": r.id(), "elements": [ccli, line]}},
            "defaultMediaFade": 1.5, "defaultCanvasSize": {"width": 1280.0, "height": 720.0},
        })
        .to_string(),
    )
    .unwrap();
    let data = ShowData::load(dir).unwrap();
    let bad: Vec<_> = data.report.issues.iter().map(|i| &i.error).collect();
    assert!(bad.is_empty(), "the made-up documents load: {bad:?}");
    Show { data, items }
}

/// One random thing an operator or an editor does.
fn act(r: &mut Rng, s: &mut Show, st: &mut ShowState) -> &'static str {
    let d = s.data.clone();
    let c = Clock::now();
    match r.below(26) {
        0..=8 => {
            let _ = st.step(&d, if r.one_in(5) { -1 } else { 1 });
            "step"
        }
        9..=11 => {
            let (p, i) = *r.pick(&s.items);
            let _ = st.trigger_playlist_item(&d, p, i);
            "playlist item"
        }
        12 | 13 => {
            let p = r.pick(&d.content.presentations).clone();
            let n = r.below(p.slides().count());
            let _ = st.trigger(&d, p.id, None, Some(n), None, None, None);
            "slide"
        }
        14 | 15 => {
            let l = (!r.one_in(5)).then(|| r.pick(&d.looks).id);
            let _ = st.set_look(&d, l);
            "look"
        }
        16 => {
            let p = r.pick(&d.content.props).id;
            let _ = st.toggle_prop(&d, p);
            "prop"
        }
        17 => {
            let m = r.pick(&d.content.messages).id;
            if r.one_in(3) {
                st.hide_message(&d, None);
            } else {
                let _ = st.show_message(&d, m, Vec::new());
            }
            "message"
        }
        18 => {
            let t = r.pick(&d.content.timers).id;
            let op = *r.pick(&[
                TimerOp::Start,
                TimerOp::Stop,
                TimerOp::Reset,
                TimerOp::Set(5.0),
            ]);
            let _ = st.timer(&d, t, op, c);
            "timer"
        }
        19 => {
            let l = *r.pick(&[
                Layer::Slide,
                Layer::Media,
                Layer::Announcements,
                Layer::VideoInput,
            ]);
            if r.one_in(2) {
                let _ = st.clear_layer(&d, l);
            } else {
                let _ = st.restore_layer(&d, l);
            }
            "clear"
        }
        20 => {
            let i = r.pick(&d.video_inputs).id;
            let _ = st.trigger_video_input(&d, i, None, None, None);
            "input"
        }
        21 => {
            let a: Vec<_> = d.content.assets.values().map(|a| (a.id, a.kind)).collect();
            let (id, kind) = *r.pick(&a);
            let l = (kind == model::MediaKind::Video && r.one_in(2)).then_some(Layer::Slide);
            let _ = st.trigger_media(&d, id, l, None);
            "media"
        }
        22 => {
            st.stage_message = (!r.one_in(3)).then(|| crate::stage::StageMessage {
                text: "Two minutes".into(),
                flash: r.one_in(2),
                shown_at: Instant::now(),
            });
            "stage message"
        }
        23 => {
            let l = r.pick(&d.content.stage_layouts).id;
            st.stage_layouts.push((None, l));
            st.options.continuous_playlist = !r.one_in(4);
            "stage layout"
        }
        _ => {
            // An edit: a song renamed, a slide taken out, or the song deleted.
            let live = st.slide.or(st.position).map(|l| l.presentation);
            let id = live
                .filter(|_| r.one_in(2))
                .unwrap_or_else(|| r.pick(&d.content.presentations).id);
            let Some(p) = d.content.presentation(id) else {
                return "nothing";
            };
            let mut p = p.clone();
            let new = match r.below(5) {
                0 if d.content.presentations.len() > 20 => None,
                1 | 2 => {
                    if let Some(sec) = p.sections.iter_mut().find(|s| s.slides.len() > 1) {
                        sec.slides.remove(0);
                    }
                    Some(Arc::new(p))
                }
                _ => {
                    p.name = format!("{}'", p.name);
                    Some(Arc::new(p))
                }
            };
            let change = crate::data::ContentChange {
                presentations: vec![(id, new)],
                ..Default::default()
            };
            let new = d.with_content(&change);
            st.revalidate_edit(&d, &new);
            s.data = new;
            "edit"
        }
    }
}

/// Walks the made-up show and counts what each level draws differently. `Whole` and `Fixed`
/// must draw the same as the full documents, always.
#[test]
fn a_random_walk_draws_the_same_from_part_of_the_documents() {
    let steps: usize = std::env::var("SHADOW_STEPS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(400);
    let mut found: BTreeMap<(String, String), (usize, String, String)> = BTreeMap::new();
    let mut passes = [0usize; 3];
    let mut worst = [(0usize, 0usize); 3];
    let mut seeds = 0;
    for seed in 1..=(steps / 200).max(1) as u64 {
        seeds += 1;
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let dir = std::env::temp_dir().join(format!("shadow-walk-{}", uuid::Uuid::new_v4()));
        let mut s = show(&dir, &mut r, 40);
        let mut st = ShowState::initial(&s.data, None);
        for _ in 0..200 {
            let did = act(&mut r, &mut s, &mut st);
            let clock = Clock::now();
            let ctx = |d: &ShowData, st: &ShowState| {
                let mut c = crate::live::data_context(d, st, clock);
                c.wall = None;
                c
            };
            let full = facts(&s.data, &st, &s.data.screens, &ctx(&s.data, &st), clock);
            for (n, level) in LEVELS.into_iter().enumerate() {
                let got = send(&s.data, &st, &Default::default(), level).expect("sent");
                worst[n] = (worst[n].0.max(got.bytes.0), worst[n].1.max(got.bytes.1));
                let c = ctx(&got.data, &got.state);
                let part = facts(&got.data, &got.state, &s.data.screens, &c, clock);
                let diff = differences(&full, &part);
                passes[n] += usize::from(diff.is_empty());
                for (k, a, b) in diff {
                    // Screens apart: the same fact.
                    let k = k.trim_start_matches(|c: char| c != '/').to_string();
                    let e = found.entry((format!("{level:?}"), k)).or_default();
                    e.0 += 1;
                    if e.0 == 1 {
                        let (a, b) = excerpt(&a, &b);
                        (e.1, e.2) = (format!("after {did}: {a}"), b);
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
    println!("{seeds} shows, {} states", seeds * 200);
    for (n, l) in LEVELS.iter().enumerate() {
        println!(
            "{l:?}: {} states the same; largest state {} B, documents {} B",
            passes[n], worst[n].0, worst[n].1
        );
    }
    for ((l, k), (n, a, b)) in &found {
        println!("{l} {k}: {n}\n    full {a}\n    part {b}");
    }
    let bad: Vec<_> = found.keys().filter(|(l, _)| l != "Design").collect();
    assert!(
        bad.is_empty(),
        "differences beyond the design's list: {bad:?}"
    );
}
