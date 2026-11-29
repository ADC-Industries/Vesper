//! Exports and printouts (Oriel's File ▸ Export and File ▸ Print…):
//!
//! - **A presentation's slides** (`GET /api/v1/presentations/{id}/export?format=pdf|png|jpeg&w=`):
//!   every enabled slide in document order, drawn as its thumbnail is (over its background
//!   picture, opaque) at the asked width, through the render thread's thumbnail queue at
//!   prefetch priority (one wgpu device per process: no renderer of its own), one slide at a
//!   time, each frame collected between live passes (the render thread never waits for it). A
//!   PDF with a page per slide ([`pdf::SlidesPdf`]), or a zip of PNG / JPEG files (stored, not
//!   compressed again), written to a file in `<data>/export-spool` as the slides come
//!   ([`SlideExports`]: one export at a time, about one slide in memory, a free-space reserve
//!   kept) and streamed from there.
//! - **A playlist's order of service** (`GET /api/v1/playlists/{id}/order-of-service`, JSON,
//!   and `….pdf`): its enabled items in order, with each presentation's words, its songs'
//!   copyright lines and the licence number (Settings ▸ CCLI), and notes, as asked
//!   ([`order_of_service`], [`order_pdf`]). Oriel prints the JSON as a page of its own.
//!
//! The PDFs' text uses a sans-serif TrueType face from the fonts the renderer sees (the system's
//! and `<data>/fonts`), found once ([`PrintFonts`]).

pub mod pdf;

use crate::data::ShowData;
use crate::engine::{Cmd, ThumbJob};
use crate::preview::encode_jpeg;
use crate::show::{background_for, doc_slides};
use crate::thumbs::encode_png;
use model::{PlaylistId, PlaylistItemKind, PlaylistNodeKind, PresentationId};
use pdf::{Fonts, Para, Style};
use protocol::{
    ApiError, ErrorCode, LyricsSection, OrderOfService, OrderOfServiceItem, OrderOfServiceKind,
    OrderOfServiceQuery, Paper, SlideExportFormat,
};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use tokio::sync::oneshot;

/// JPEG quality of exported slides (files and PDF pages).
pub const JPEG_QUALITY: u8 = 90;

/// The most slides one export renders.
pub const MAX_SLIDES: usize = 1000;

/// A finished export: the file (in the spool folder), media type and suggested name.
pub struct ExportFile {
    /// The file.
    pub spool: Spool,
    /// Its media type.
    pub content_type: &'static str,
    /// A file name for it (no folders).
    pub file_name: String,
}

/// A slide export's file in `<data>/export-spool`, removed when this is dropped (a download
/// that has already opened it keeps reading it: on Linux and on Windows, where the server
/// opens files shared for deletion, it goes away once closed).
pub struct Spool {
    path: PathBuf,
}

impl Spool {
    /// The file.
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for Spool {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Slide exports in progress: they are written to files in `dir`, one export at a time (a
/// second one waits), so an export takes about one slide's picture of memory however long it
/// is, and two exports never render at once next to the live outputs.
pub struct SlideExports {
    dir: PathBuf,
    one: tokio::sync::Semaphore,
}

impl SlideExports {
    /// Exports spooled in `dir`; files left there by a server that stopped mid-export are
    /// removed.
    pub fn new(dir: PathBuf) -> Self {
        let _ = std::fs::remove_dir_all(&dir);
        SlideExports {
            dir,
            one: tokio::sync::Semaphore::new(1),
        }
    }
}

/// What a slide export leaves free on the spool folder's disk: as the Codex keeps for media
/// uploads, 5 % of the disk plus 2 GiB.
fn spool_reserve(space: &vesper_codex::disk::DiskSpace) -> u64 {
    space.reserve(5.0, 2 << 30)
}

/// The export's open file.
enum Out {
    Zip(Box<zip::ZipWriter<std::io::BufWriter<std::fs::File>>>),
    Pdf(pdf::SlidesPdf<std::io::BufWriter<std::fs::File>>),
}

fn not_found(what: String) -> ApiError {
    ApiError::new(ErrorCode::NotFound, what)
}

fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::Internal, e.to_string())
}

/// `name` made safe as a file name: no path separators, control or reserved characters
/// (Windows' too), trimmed, at most 80 characters; `fallback` when nothing is left.
pub fn file_stem(name: &str, fallback: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let s: String = s.trim_matches('.').chars().take(80).collect();
    let s = s.trim().to_string();
    if s.is_empty() { fallback.into() } else { s }
}

/// Renders every enabled slide of a presentation at `width` (the canvas's aspect) and makes the
/// export file.
pub async fn presentation(
    shared: &Arc<crate::Shared>,
    id: PresentationId,
    format: SlideExportFormat,
    width: u32,
) -> Result<ExportFile, ApiError> {
    let width = width.clamp(protocol::MIN_EXPORT_WIDTH, protocol::MAX_EXPORT_WIDTH);
    let (name, jobs) = {
        let data = shared.data();
        let p = data
            .content
            .presentation(id)
            .ok_or_else(|| not_found(format!("presentation {} not found", id.0)))?;
        let canvas = p.canvas_size;
        let height = ((width as f64 * canvas.height / canvas.width.max(1.0)).round() as u32).max(1);
        let slides = doc_slides(p);
        let mut jobs = Vec::new();
        for (i, s) in slides.iter().enumerate() {
            if !s.enabled {
                continue;
            }
            let background = background_for(&slides, i)
                .filter(|(m, _)| {
                    data.content.assets.get(&m.asset).map(|a| a.kind)
                        == Some(model::MediaKind::Image)
                })
                .and_then(|(m, _)| {
                    data.content
                        .asset_path(m.asset)
                        .ok()
                        .map(|p| (p, m.display.clone()))
                });
            jobs.push(((*s).clone(), canvas, background, width, height));
        }
        (p.name.clone(), jobs)
    };
    if jobs.is_empty() {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "the presentation has no slides to export",
        ));
    }
    if jobs.len() > MAX_SLIDES {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("at most {MAX_SLIDES} slides in one export"),
        ));
    }
    let stem = file_stem(&name, "Presentation");
    let digits = jobs.len().to_string().len().max(2);
    let exports = &shared.slide_exports;
    let _one = exports
        .one
        .acquire()
        .await
        .map_err(|_| ApiError::new(ErrorCode::Unavailable, "the server is stopping"))?;
    let dir = exports.dir.clone();
    let (spool, out) = tokio::task::spawn_blocking(move || -> Result<_, ApiError> {
        std::fs::create_dir_all(&dir).map_err(internal)?;
        let spool = Spool {
            path: dir.join(format!("{}.part", uuid::Uuid::new_v4())),
        };
        let file = std::io::BufWriter::with_capacity(
            1 << 20,
            std::fs::File::create(&spool.path).map_err(internal)?,
        );
        let out = match format {
            SlideExportFormat::Pdf => Out::Pdf(pdf::SlidesPdf::new(file).map_err(internal)?),
            _ => Out::Zip(Box::new(zip::ZipWriter::new(file))),
        };
        Ok((spool, out))
    })
    .await
    .map_err(internal)??;
    let mut out = Some(out);
    for (n, (slide, canvas, background, width, height)) in jobs.into_iter().enumerate() {
        let (reply, rx) = oneshot::channel();
        let job = ThumbJob {
            slide,
            canvas,
            background,
            width,
            height,
            interactive: false,
            transparent: false,
            export: true,
            reply,
        };
        if !shared.send_render(Cmd::Thumbnail(Box::new(job))) {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "the renderer is not running",
            ));
        }
        let frame = rx
            .await
            .map_err(|_| ApiError::new(ErrorCode::Unavailable, "the renderer stopped"))?
            .map_err(|e| internal(format!("slide render failed: {e:#}")))?;
        let mut o = out.take().expect("the export's file");
        let path = spool.path.clone();
        let stem = stem.clone();
        out = Some(
            tokio::task::spawn_blocking(move || -> Result<Out, ApiError> {
                let encoded = match format {
                    SlideExportFormat::Png => encode_png(&frame),
                    _ => encode_jpeg(&frame, None, JPEG_QUALITY),
                }
                .map_err(|e| internal(format!("{e:#}")))?;
                drop(frame);
                // The live show's media and saves need the disk more than an export does.
                if let Ok(space) = vesper_codex::disk::space(&path)
                    && space.available < spool_reserve(&space) + encoded.len() as u64
                {
                    return Err(ApiError::new(
                        ErrorCode::InsufficientStorage,
                        "not enough free disk space on the server for this export",
                    ));
                }
                match &mut o {
                    Out::Zip(z) => {
                        let ext = if format == SlideExportFormat::Png {
                            "png"
                        } else {
                            "jpg"
                        };
                        let opts = zip::write::SimpleFileOptions::default()
                            .compression_method(zip::CompressionMethod::Stored)
                            .large_file(encoded.len() as u64 >= u32::MAX as u64);
                        z.start_file(format!("{stem} {:0digits$}.{ext}", n + 1), opts)
                            .map_err(internal)?;
                        std::io::Write::write_all(z, &encoded).map_err(internal)?;
                    }
                    Out::Pdf(p) => p.add(&encoded, width, height).map_err(internal)?,
                }
                Ok(o)
            })
            .await
            .map_err(internal)??,
        );
    }
    let o = out.take().expect("the export's file");
    tokio::task::spawn_blocking(move || -> Result<(), ApiError> {
        let file = match o {
            Out::Zip(z) => z.finish().map_err(internal)?,
            Out::Pdf(p) => p.finish(&name).map_err(internal)?,
        };
        file.into_inner()
            .map_err(|e| internal(e.error()))?
            .sync_all()
            .map_err(internal)
    })
    .await
    .map_err(internal)??;
    Ok(ExportFile {
        spool,
        content_type: if format == SlideExportFormat::Pdf {
            "application/pdf"
        } else {
            "application/zip"
        },
        file_name: match format {
            SlideExportFormat::Pdf => format!("{stem}.pdf"),
            SlideExportFormat::Png => format!("{stem} (PNG).zip"),
            _ => format!("{stem} (JPEG).zip"),
        },
    })
}

/// The order of service of a playlist.
pub fn order_of_service(
    data: &ShowData,
    id: PlaylistId,
    q: &OrderOfServiceQuery,
) -> Result<OrderOfService, ApiError> {
    let node = data
        .content
        .playlists
        .get(&id)
        .ok_or_else(|| not_found(format!("playlist {} not found", id.0)))?;
    let PlaylistNodeKind::Playlist { items, .. } = &node.kind else {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("{} is a folder", id.0),
        ));
    };
    let ccli = &data.settings.ccli;
    // The licence number is printed once, at the end: the built-in copyright line leaves it
    // out here. A layout of the church's own is printed as they made it (with the licence when
    // it names it, and then not again at the end).
    let layout_names_licence = ccli
        .layout
        .iter()
        .any(|t| matches!(t, model::CcliToken::LicenseNumber));
    let item_ccli = if ccli.layout.is_empty() {
        model::CcliSettings {
            license_number: None,
            ..ccli.clone()
        }
    } else {
        ccli.clone()
    };
    let some = |s: &str| {
        let t = s.trim();
        (!t.is_empty()).then(|| t.to_string())
    };
    let mut out = Vec::new();
    for it in items.iter().filter(|i| i.enabled) {
        let named = it.name.as_deref().and_then(some);
        let mut item = OrderOfServiceItem::default();
        match &it.kind {
            PlaylistItemKind::Presentation { presentation, .. } => {
                let p = data.content.presentation(presentation.id);
                item.kind = OrderOfServiceKind::Presentation;
                item.title = named
                    .or_else(|| p.map(|p| p.name.clone()))
                    .or_else(|| presentation.name.clone())
                    .unwrap_or_else(|| "Missing presentation".into());
                if let Some(p) = p {
                    if q.ccli
                        && crate::ccli::is_song(p)
                        && let Some(song) = &p.song_info
                    {
                        item.ccli = some(&crate::live::ccli_line(song, &item_ccli));
                    }
                    if q.lyrics {
                        item.lyrics = lyrics(p);
                    }
                    if q.notes {
                        let mut notes = vec![p.notes.plain_text()];
                        notes.extend(p.slides().map(|s| s.notes.plain_text()));
                        let notes: Vec<String> =
                            notes.iter().filter_map(|n| some(n)).collect::<Vec<_>>();
                        item.notes = (!notes.is_empty()).then(|| notes.join("\n"));
                    }
                }
            }
            PlaylistItemKind::Media(t) => {
                item.kind = OrderOfServiceKind::Media;
                item.title = named.unwrap_or_else(|| data.content.asset_name(t.asset));
            }
            PlaylistItemKind::Header { name, .. } => {
                item.kind = OrderOfServiceKind::Header;
                item.title = named.or_else(|| some(name)).unwrap_or_default();
            }
            PlaylistItemKind::VideoInput(_) => {
                item.kind = OrderOfServiceKind::VideoInput;
                item.title = named.unwrap_or_else(|| "Video input".into());
            }
            PlaylistItemKind::Placeholder => {
                item.kind = OrderOfServiceKind::Placeholder;
                item.title = named.unwrap_or_else(|| "Placeholder".into());
            }
            PlaylistItemKind::Unsupported { source_type, .. } => {
                item.kind = OrderOfServiceKind::Other;
                item.title = named.unwrap_or_else(|| source_type.clone());
            }
            PlaylistItemKind::Unknown => {
                item.kind = OrderOfServiceKind::Other;
                item.title = named.unwrap_or_else(|| "Unknown item".into());
            }
        }
        out.push(item);
    }
    let license = ccli
        .license_number
        .as_deref()
        .and_then(some)
        .filter(|_| q.ccli)
        .filter(|_| !(layout_names_licence && out.iter().any(|i| i.ccli.is_some())))
        .map(|n| format!("CCLI Licence # {n}"));
    Ok(OrderOfService {
        playlist: id,
        title: node.name.clone(),
        items: out,
        license,
    })
}

/// A presentation's words: its sections in document order, each its enabled slides' text
/// (slides separated by an empty line); sections without words left out.
pub fn lyrics(p: &model::Presentation) -> Vec<LyricsSection> {
    p.sections
        .iter()
        .filter_map(|sec| {
            let slides: Vec<String> = sec
                .slides
                .iter()
                .filter(|s| s.enabled)
                .map(|s| s.plain_text().trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
            (!slides.is_empty()).then(|| LyricsSection {
                name: sec.name.trim().to_string(),
                text: slides.join("\n\n"),
            })
        })
        .collect()
}

/// The paragraphs of an order of service's printout: the title, then each item (headers as
/// headings, the rest numbered), with its copyright line, words and notes under it, and the
/// licence line last.
pub fn order_paras(o: &OrderOfService) -> Vec<Para> {
    const BODY: Style = Style {
        size: 10.5,
        bold: false,
        gray: 0.0,
        indent: 22.0,
        space_before: 0.0,
        keep_with_next: false,
    };
    let title = Style {
        size: 20.0,
        bold: true,
        space_before: 0.0,
        indent: 0.0,
        keep_with_next: true,
        ..BODY
    };
    let heading = Style {
        size: 13.0,
        bold: true,
        gray: 0.25,
        indent: 0.0,
        space_before: 16.0,
        keep_with_next: true,
    };
    let entry = Style {
        size: 12.0,
        bold: true,
        indent: 0.0,
        space_before: 9.0,
        keep_with_next: true,
        ..BODY
    };
    let small = Style {
        size: 8.5,
        gray: 0.35,
        space_before: 2.0,
        ..BODY
    };
    let section = Style {
        size: 9.0,
        bold: true,
        gray: 0.35,
        space_before: 6.0,
        keep_with_next: true,
        ..BODY
    };
    let mut out = vec![Para {
        style: title,
        text: o.title.clone(),
    }];
    let mut n = 0;
    for it in &o.items {
        if it.kind == OrderOfServiceKind::Header {
            out.push(Para {
                style: heading,
                text: it.title.clone(),
            });
            continue;
        }
        n += 1;
        out.push(Para {
            style: entry,
            text: format!("{n}.  {}", it.title),
        });
        if let Some(c) = &it.ccli {
            out.push(Para {
                style: small,
                text: c.clone(),
            });
        }
        for s in &it.lyrics {
            if !s.name.is_empty() {
                out.push(Para {
                    style: section,
                    text: s.name.clone(),
                });
            }
            out.push(Para {
                style: Style {
                    space_before: if s.name.is_empty() { 6.0 } else { 1.0 },
                    ..BODY
                },
                text: s.text.clone(),
            });
        }
        if let Some(notes) = &it.notes {
            out.push(Para {
                style: Style {
                    gray: 0.3,
                    space_before: 4.0,
                    ..BODY
                },
                text: format!("Notes: {notes}"),
            });
        }
    }
    if let Some(l) = &o.license {
        out.push(Para {
            style: Style {
                indent: 0.0,
                space_before: 18.0,
                ..small
            },
            text: l.clone(),
        });
    }
    out
}

/// The order of service as a PDF on `paper`.
pub fn order_pdf(o: &OrderOfService, paper: Paper, fonts: &Fonts) -> anyhow::Result<Vec<u8>> {
    let paper = match paper {
        Paper::A4 => pdf::A4,
        Paper::Letter => pdf::LETTER,
    };
    let faces = pdf::Faces::parse(fonts)?;
    let pages = pdf::layout(
        &order_paras(o),
        &faces,
        pdf::PageBox {
            paper,
            margin: 54.0,
        },
    );
    pdf::text_pdf(&o.title, &pages, paper, fonts)
}

/// The sans-serif face of printouts, found once in the fonts the renderer sees.
pub struct PrintFonts {
    dirs: Vec<PathBuf>,
    system: bool,
    found: OnceLock<Fonts>,
    /// When the fonts were last looked for in vain (looked for again after [`Self::retry`]:
    /// an admin may install a font meanwhile).
    missed: std::sync::Mutex<Option<std::time::Instant>>,
    retry: std::time::Duration,
}

/// How long a failed font lookup is remembered (reading every font file is slow).
const FONT_RETRY: std::time::Duration = std::time::Duration::from_secs(10);

/// Families tried in order before the database's own sans-serif choice.
const FAMILIES: &[&str] = &[
    "Noto Sans",
    "DejaVu Sans",
    "Arial",
    "Liberation Sans",
    "Segoe UI",
    "Open Sans",
    "Roboto",
];

impl PrintFonts {
    /// Fonts from `dirs` (and the system's when `system`).
    pub fn new(dirs: Vec<PathBuf>, system: bool) -> Self {
        PrintFonts {
            dirs,
            system,
            found: OnceLock::new(),
            missed: std::sync::Mutex::new(None),
            retry: FONT_RETRY,
        }
    }

    /// The regular and bold faces, or `None` when no embeddable sans-serif face is installed.
    /// Reads the font folders (blocking) until a face is found; then it is kept.
    pub fn get(&self) -> Option<Fonts> {
        if let Some(f) = self.found.get() {
            return Some(f.clone());
        }
        let mut missed = self.missed.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(f) = self.found.get() {
            return Some(f.clone());
        }
        if missed.is_some_and(|t| t.elapsed() < self.retry) {
            return None;
        }
        match self.find() {
            Some(f) => Some(self.found.get_or_init(|| f).clone()),
            None => {
                *missed = Some(std::time::Instant::now());
                None
            }
        }
    }

    fn find(&self) -> Option<Fonts> {
        let mut db = fontdb::Database::new();
        if self.system {
            db.load_system_fonts();
        }
        for d in &self.dirs {
            if d.is_dir() {
                db.load_fonts_dir(d);
            }
        }
        let load = |family: fontdb::Family, weight: u16| -> Option<pdf::FontFile> {
            let id = db.query(&fontdb::Query {
                families: &[family],
                weight: fontdb::Weight(weight),
                stretch: fontdb::Stretch::Normal,
                style: fontdb::Style::Normal,
            })?;
            let info = db.face(id)?;
            if info.weight.0.abs_diff(weight) > 150 {
                return None;
            }
            let name: String = info
                .post_script_name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect();
            db.with_face_data(id, |data, index| {
                pdf::embeddable(data, index).then(|| pdf::FontFile {
                    data: Arc::new(data.to_vec()),
                    index,
                    name: if name.is_empty() { "Sans".into() } else { name },
                })
            })
            .flatten()
        };
        let families = FAMILIES
            .iter()
            .map(|f| fontdb::Family::Name(f))
            .chain([fontdb::Family::SansSerif]);
        for family in families {
            if let Some(regular) = load(family, 400) {
                let bold = load(family, 700).unwrap_or_else(|| regular.clone());
                return Some(Fonts { regular, bold });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lookup that found nothing is tried again (after the retry interval): a font
    /// installed after the first failed printout is used without a restart.
    #[test]
    fn print_fonts_installed_later_are_found() {
        let dejavu = std::path::Path::new("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf");
        if !dejavu.is_file() {
            eprintln!("skipped: no DejaVu Sans to install");
            return;
        }
        let dir = std::env::temp_dir().join(format!("print-fonts-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut fonts = PrintFonts::new(vec![dir.clone()], false);
        fonts.retry = std::time::Duration::ZERO;
        assert!(fonts.get().is_none());
        std::fs::copy(dejavu, dir.join("DejaVuSans.ttf")).unwrap();
        assert!(fonts.get().is_some(), "found once installed");
        // Kept from then on.
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(fonts.get().is_some());
    }

    #[test]
    fn file_stems_are_safe() {
        assert_eq!(
            file_stem("Sunday: 10/12 \"Morning\"", "x"),
            "Sunday 10 12 Morning"
        );
        assert_eq!(file_stem("  ..  ", "Presentation"), "Presentation");
        assert_eq!(file_stem("a\tb\nc", "x"), "a b c");
        assert_eq!(file_stem(&"é".repeat(100), "x").chars().count(), 80);
    }

    fn sample() -> OrderOfService {
        OrderOfService {
            playlist: PlaylistId::new(),
            title: "Synthetic Service".into(),
            items: vec![
                OrderOfServiceItem {
                    kind: OrderOfServiceKind::Header,
                    title: "Gathering".into(),
                    ..Default::default()
                },
                OrderOfServiceItem {
                    title: "Song of Testing".into(),
                    ccli: Some("Song of Testing\nCCLI Song # 1234567".into()),
                    lyrics: vec![LyricsSection {
                        name: "Verse 1".into(),
                        text: "First line here\nSecond line here".into(),
                    }],
                    notes: Some("Slow start".into()),
                    ..Default::default()
                },
                OrderOfServiceItem {
                    kind: OrderOfServiceKind::Media,
                    title: "Countdown video".into(),
                    ..Default::default()
                },
            ],
            license: Some("CCLI Licence # 987654".into()),
        }
    }

    #[test]
    fn order_paragraphs_number_items_but_not_headers() {
        let p = order_paras(&sample());
        let texts: Vec<&str> = p.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Synthetic Service",
                "Gathering",
                "1.  Song of Testing",
                "Song of Testing\nCCLI Song # 1234567",
                "Verse 1",
                "First line here\nSecond line here",
                "Notes: Slow start",
                "2.  Countdown video",
                "CCLI Licence # 987654",
            ]
        );
        assert!(p[1].style.keep_with_next && p[1].style.bold);
    }

    /// With a font installed (a GPU box always has one), the order of service is a PDF with
    /// the font embedded and the words mapped back to Unicode.
    #[test]
    fn order_pdf_embeds_a_subset_font() {
        let dejavu = PathBuf::from("/usr/share/fonts/truetype/dejavu");
        let fonts = PrintFonts::new(vec![dejavu], !cfg!(unix)).get();
        let Some(fonts) = fonts else {
            eprintln!("no sans-serif TrueType font here: skipped");
            return;
        };
        let pdf = order_pdf(&sample(), Paper::A4, &fonts).unwrap();
        let text = String::from_utf8_lossy(&pdf);
        assert!(text.starts_with("%PDF-"));
        assert!(text.contains("/Count 1"));
        assert!(text.contains("/Identity-H"));
        assert!(text.contains("/FontFile2"));
        assert!(text.contains("/ToUnicode"));
        assert!(text.contains("[0 0 595.28 841.89]"), "A4");
        // Small: the font is a subset.
        assert!(pdf.len() < 120_000, "{} bytes", pdf.len());
    }
}
