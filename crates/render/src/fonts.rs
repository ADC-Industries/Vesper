//! Font discovery and resolution.
//!
//! Order (first hit wins), see [`FontResolver::resolve`]:
//! 1. **PostScript name** (`"Calibri-Bold"`): the exact face, case-insensitive.
//! 2. **Family + weight + italic**: an installed family with that name; the nearest weight and
//!    style of that family (CSS matching, done by fontdb).
//! 3. **Substitution table** (machine-local [`model::FontSubstitutionTable`]): its replacement
//!    family, if installed, with the requested weight and italic.
//! 4. **Fallback family** (default `DejaVu Sans`), then any installed sans-serif face.
//!
//! Only step 1 and 2 are exact. Every other outcome is recorded as a [`FontIssue`] with a use
//! count, so the server can report "Calibri → DejaVu Sans (fallback), 120 uses".
//!
//! When the chosen face is lighter than requested (bold wanted, regular installed) or upright
//! while italic is wanted, glyphs are emboldened / slanted synthetically and the issue says so.
//!
//! **The media library's fonts** ([`LibraryFonts`]): the font files of the site's media
//! library that are on this box are part of the database too, beside the system's and the
//! extra directories'. A library face **wins** over a face of the same family, weight, style
//! and stretch from anywhere else (the system's own included), so every box renders a
//! library font alike whatever its system has. When the library's files change, the database
//! is built again on a thread of its own and swapped in at the renderer's next
//! [`crate::Renderer::poll_fonts`] (never a wait on the render thread); a font not on this box
//! yet is simply not in the database yet (its text falls back as any missing font does).

use model::{FontRef, FontSubstitutionTable};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};

/// The media library's font files on this box, shared by the program (which sets them when
/// the library's fonts change) and every renderer and text measurer made with them
/// ([`crate::RendererOptions::library_fonts`]), each of which takes them in on its own.
#[derive(Debug, Default)]
pub struct LibraryFonts {
    /// The generation (up with every change) and the files, sorted.
    state: Mutex<(u64, Arc<Vec<PathBuf>>)>,
}

impl LibraryFonts {
    /// No library fonts yet.
    pub fn new() -> Arc<LibraryFonts> {
        Arc::new(LibraryFonts::default())
    }

    /// The library's font files on this box now (any order; each once). Whether they changed.
    pub fn set(&self, mut files: Vec<PathBuf>) -> bool {
        files.sort();
        files.dedup();
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if *st.1 == files {
            return false;
        }
        st.0 += 1;
        st.1 = Arc::new(files);
        true
    }

    /// The generation (up with every change of the files) and the files.
    pub fn files(&self) -> (u64, Arc<Vec<PathBuf>>) {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        (st.0, st.1.clone())
    }
}

/// What a face is matched by when a library face replaces another: each family name
/// (lowercase), weight, style and stretch.
type FaceKey = (String, u16, fontdb::Style, fontdb::Stretch);

fn face_keys(face: &fontdb::FaceInfo) -> impl Iterator<Item = FaceKey> + '_ {
    face.families
        .iter()
        .map(|(n, _)| (n.to_lowercase(), face.weight.0, face.style, face.stretch))
}

/// `base` with the library's font `files` added; a library face replaces every face of
/// `base` with one of its family names and the same weight, style and stretch (the library
/// wins). The database, and the library's faces in it.
pub(crate) fn with_library(
    base: &fontdb::Database,
    files: &[PathBuf],
) -> (fontdb::Database, HashSet<fontdb::ID>) {
    with_library_capped(base, files, model::MAX_FONT_BYTES)
}

/// [`with_library`], skipping (with a warning) a file larger than `cap` bytes.
fn with_library_capped(
    base: &fontdb::Database,
    files: &[PathBuf],
    cap: u64,
) -> (fontdb::Database, HashSet<fontdb::ID>) {
    let mut db = base.clone();
    let before: HashSet<fontdb::ID> = db.faces().map(|f| f.id).collect();
    for f in files {
        // Read into memory, not mapped: the library may move or replace the file meanwhile
        // (a mapped file can't be on Windows).
        match read_capped(f, cap) {
            Ok(Some(data)) => db.load_font_data(data),
            Ok(None) => log::warn!(
                "render: the library's font {} is skipped: larger than {} MiB",
                f.display(),
                cap >> 20
            ),
            Err(e) => log::warn!(
                "render: cannot load the library's font {}: {e}",
                f.display()
            ),
        }
    }
    let library: HashSet<fontdb::ID> = db
        .faces()
        .map(|f| f.id)
        .filter(|id| !before.contains(id))
        .collect();
    let keys: HashSet<FaceKey> = db
        .faces()
        .filter(|f| library.contains(&f.id))
        .flat_map(face_keys)
        .collect();
    let replaced: Vec<fontdb::ID> = db
        .faces()
        .filter(|f| !library.contains(&f.id) && face_keys(f).any(|k| keys.contains(&k)))
        .map(|f| f.id)
        .collect();
    for id in replaced {
        db.remove_face(id);
    }
    (db, library)
}

/// File `f` read whole, `None` when it is larger than `cap` bytes (its size looked at first,
/// and never more than `cap + 1` bytes read: a file growing meanwhile is caught too).
fn read_capped(f: &std::path::Path, cap: u64) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::Read as _;
    let file = std::fs::File::open(f)?;
    if file.metadata()?.len() > cap {
        return Ok(None);
    }
    let mut data = Vec::new();
    file.take(cap.saturating_add(1)).read_to_end(&mut data)?;
    Ok((data.len() as u64 <= cap).then_some(data))
}

/// A font system with the library's fonts, built off the render thread.
pub(crate) struct Built {
    pub fs: cosmic_text::FontSystem,
    pub faces: HashSet<fontdb::ID>,
}

/// Takes the media library's fonts into a renderer's (or measurer's) font system: builds the
/// database again on a thread of its own when they changed, hands the new font system over
/// once it is built.
pub(crate) struct LibraryLoader {
    /// The database without the library (system fonts and extra directories).
    base: Arc<fontdb::Database>,
    locale: String,
    source: Option<Arc<LibraryFonts>>,
    /// The generation of the files in the font system now.
    applied: u64,
    /// A build under way: of that generation.
    pending: Option<(u64, mpsc::Receiver<Built>)>,
    /// The library's faces in the font system now.
    faces: HashSet<fontdb::ID>,
}

impl LibraryLoader {
    /// The font system to start with (the library's fonts there now included, built here:
    /// a start may wait for them) and the loader.
    pub fn start(
        base: fontdb::Database,
        locale: String,
        source: Option<Arc<LibraryFonts>>,
    ) -> (cosmic_text::FontSystem, LibraryLoader) {
        let (generation, files) = source
            .as_ref()
            .map(|s| s.files())
            .unwrap_or((0, Arc::new(Vec::new())));
        let base = Arc::new(base);
        let built = build(&base, &locale, &files);
        let loader = LibraryLoader {
            base,
            locale,
            source,
            applied: generation,
            pending: None,
            faces: built.faces,
        };
        (built.fs, loader)
    }

    /// Whether face `id` of the font system now is one of the library's.
    pub fn is_library(&self, id: fontdb::ID) -> bool {
        self.faces.contains(&id)
    }

    /// Whether the font system has the library's fonts as they are now.
    pub fn current(&self) -> bool {
        let now = self.source.as_ref().map(|s| s.files().0);
        now.is_none_or(|g| g == self.applied)
    }

    /// A new font system when the library's fonts changed and it is built (never waits: the
    /// build runs on a thread of its own, started by the first call after a change).
    pub fn poll(&mut self) -> Option<cosmic_text::FontSystem> {
        let source = self.source.as_ref()?;
        if let Some((generation, rx)) = &self.pending {
            let generation = *generation;
            match rx.try_recv() {
                Ok(b) => {
                    self.pending = None;
                    self.applied = generation;
                    self.faces = b.faces;
                    return Some(b.fs);
                }
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    // (The build failed: not tried again until the files change.)
                    log::error!("render: the library's fonts couldn't be taken in");
                    self.pending = None;
                    self.applied = generation;
                    return None;
                }
            }
        }
        let (generation, files) = source.files();
        if generation == self.applied {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        let (base, locale) = (self.base.clone(), self.locale.clone());
        let spawned = std::thread::Builder::new()
            .name("render-fonts".into())
            .spawn(move || {
                let _ = tx.send(build(&base, &locale, &files));
            });
        match spawned {
            Ok(_) => self.pending = Some((generation, rx)),
            Err(e) => log::error!("render: taking in the library's fonts: {e}"),
        }
        None
    }
}

fn build(base: &fontdb::Database, locale: &str, files: &[PathBuf]) -> Built {
    let (db, faces) = with_library(base, files);
    if !files.is_empty() {
        log::info!(
            "render: {} font faces from {} files of the media library",
            faces.len(),
            files.len()
        );
    }
    Built {
        fs: cosmic_text::FontSystem::new_with_locale_and_db(locale.to_string(), db),
        faces,
    }
}

/// How a requested font was satisfied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FontMatch {
    /// The exact face, by PostScript name.
    PostScript,
    /// The requested family is installed (nearest weight / style).
    Family,
    /// Replaced through the machine's substitution table.
    Substituted,
    /// Neither the font nor a substitution was available: the fallback family was used.
    Fallback,
}

/// A request that did not resolve exactly (or needed synthetic styling).
#[derive(Clone, Debug, PartialEq)]
pub struct FontIssue {
    /// What the document asked for.
    pub requested: FontRef,
    /// Family actually used.
    pub used_family: String,
    /// How it was resolved.
    pub matched: FontMatch,
    /// Bold was synthesized (no heavy enough face).
    pub synthetic_bold: bool,
    /// Italic was synthesized (no italic face).
    pub synthetic_italic: bool,
    /// Number of text runs rendered with this resolution since the last report.
    pub uses: u64,
}

/// The face picked for one request.
#[derive(Clone, Debug)]
pub(crate) struct Resolved {
    pub family: String,
    pub weight: fontdb::Weight,
    pub style: fontdb::Style,
    pub stretch: fontdb::Stretch,
    pub face: fontdb::ID,
    pub matched: FontMatch,
    pub faux_bold: bool,
    pub faux_italic: bool,
}

pub(crate) struct FontResolver {
    pub substitutions: FontSubstitutionTable,
    pub fallback_family: String,
    cache: HashMap<FontRef, Option<Resolved>>,
    issues: HashMap<FontRef, FontIssue>,
}

/// Builds the font database: system fonts plus extra directories (e.g. `<data>/fonts`).
/// On Windows, the system fonts include the fonts every user installed for themselves.
pub(crate) fn load_database(extra_dirs: &[PathBuf], system: bool) -> fontdb::Database {
    let mut db = fontdb::Database::new();
    if system {
        db.load_system_fonts();
        #[cfg(windows)]
        for d in windows_user_font_dirs() {
            db.load_fonts_dir(d);
        }
    }
    for d in extra_dirs {
        if d.is_dir() {
            db.load_fonts_dir(d);
        } else if d.is_file()
            && let Err(e) = db.load_font_file(d)
        {
            log::warn!("render: cannot load font {}: {e}", d.display());
        }
    }
    db
}

/// The per-user font folders of every profile under `profiles` (`C:\Users`) except `own`
/// (fontdb loads the running user's already). Since Windows 10 1809, a font installed with a
/// double click goes to the installing user's folder only, which a server running as
/// SYSTEM (the startup task) would never see, while Oriel, in the operator's session, does.
#[cfg_attr(not(windows), allow(dead_code))] // used on Windows (and in tests)
fn user_font_dirs(profiles: &std::path::Path, own: Option<&std::path::Path>) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(profiles) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for e in rd.flatten() {
        let profile = e.path();
        if own.is_some_and(|o| same_dir(o, &profile)) {
            continue;
        }
        for roam in ["Local", "Roaming"] {
            let d = ["AppData", roam, "Microsoft", "Windows", "Fonts"]
                .iter()
                .fold(profile.clone(), |p, c| p.join(c));
            if d.is_dir() {
                out.push(d);
            }
        }
    }
    out.sort();
    out
}

#[cfg_attr(not(windows), allow(dead_code))] // used on Windows (and in tests)
fn same_dir(a: &std::path::Path, b: &std::path::Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// [`user_font_dirs`] of this Windows machine: the profiles folder is the one holding the
/// Public profile (`%PUBLIC%`), else `%SystemDrive%\Users`.
#[cfg(windows)]
fn windows_user_font_dirs() -> Vec<PathBuf> {
    let env = |v: &str| std::env::var_os(v).map(PathBuf::from);
    let profiles = env("PUBLIC")
        .and_then(|p| p.parent().map(PathBuf::from))
        .or_else(|| {
            std::env::var("SystemDrive")
                .ok()
                .map(|d| PathBuf::from(format!("{d}\\Users")))
        });
    let Some(profiles) = profiles else {
        return Vec::new();
    };
    let dirs = user_font_dirs(&profiles, env("USERPROFILE").as_deref());
    if !dirs.is_empty() {
        log::info!(
            "render: also loading the fonts of {} user font folders",
            dirs.len()
        );
    }
    dirs
}

fn family_names(face: &fontdb::FaceInfo) -> impl Iterator<Item = &str> {
    face.families.iter().map(|(n, _)| n.as_str())
}

impl FontResolver {
    pub fn new(substitutions: FontSubstitutionTable, fallback_family: String) -> Self {
        FontResolver {
            substitutions,
            fallback_family,
            cache: HashMap::new(),
            issues: HashMap::new(),
        }
    }

    pub fn set_substitutions(&mut self, table: FontSubstitutionTable) {
        self.substitutions = table;
        self.cache.clear();
    }

    /// Forgets what was resolved (the font database changed: its faces' ids too).
    pub fn clear_cache(&mut self) {
        self.cache.clear();
    }

    /// Resolves a font and counts the use. `None` only when no font is installed at all.
    pub fn resolve(&mut self, db: &fontdb::Database, font: &FontRef) -> Option<Resolved> {
        if !self.cache.contains_key(font) {
            let r = self.resolve_uncached(db, font);
            self.cache.insert(font.clone(), r);
        }
        let r = self.cache.get(font).cloned().flatten();
        if let Some(r) = &r
            && (r.matched >= FontMatch::Substituted || r.faux_bold || r.faux_italic)
        {
            self.issues
                .entry(font.clone())
                .or_insert_with(|| FontIssue {
                    requested: font.clone(),
                    used_family: r.family.clone(),
                    matched: r.matched,
                    synthetic_bold: r.faux_bold,
                    synthetic_italic: r.faux_italic,
                    uses: 0,
                })
                .uses += 1;
        }
        r
    }

    /// Issues since the last call (cleared).
    pub fn take_issues(&mut self) -> Vec<FontIssue> {
        let mut v: Vec<FontIssue> = self.issues.drain().map(|(_, v)| v).collect();
        v.sort_by(|a, b| {
            b.uses
                .cmp(&a.uses)
                .then(a.requested.family.cmp(&b.requested.family))
        });
        v
    }

    /// Issues so far (not cleared).
    pub fn issues(&self) -> Vec<FontIssue> {
        let mut v: Vec<FontIssue> = self.issues.values().cloned().collect();
        v.sort_by(|a, b| {
            b.uses
                .cmp(&a.uses)
                .then(a.requested.family.cmp(&b.requested.family))
        });
        v
    }

    fn resolve_uncached(&self, db: &fontdb::Database, font: &FontRef) -> Option<Resolved> {
        let want_weight = fontdb::Weight(font.weight.clamp(1, 1000));
        let want_style = if font.italic {
            fontdb::Style::Italic
        } else {
            fontdb::Style::Normal
        };
        // 1. PostScript name.
        if let Some(ps) = font.postscript_name.as_deref().filter(|s| !s.is_empty())
            && let Some(face) = db
                .faces()
                .find(|f| f.post_script_name.eq_ignore_ascii_case(ps))
        {
            return Some(self.finish(face, FontMatch::PostScript, want_weight, want_style, false));
        }
        // 2. Family.
        if let Some(r) = self.query(db, &font.family, want_weight, want_style, FontMatch::Family) {
            return Some(r);
        }
        // 3. Substitution table.
        if let Some(rep) = self.substitutions.substitute(font)
            && let Some(r) = self.query(db, rep, want_weight, want_style, FontMatch::Substituted)
        {
            return Some(r);
        }
        // 4. Fallback family, then any sans-serif, then anything.
        if let Some(r) = self.query(
            db,
            &self.fallback_family,
            want_weight,
            want_style,
            FontMatch::Fallback,
        ) {
            return Some(r);
        }
        let id = db.query(&fontdb::Query {
            families: &[fontdb::Family::SansSerif],
            weight: want_weight,
            stretch: fontdb::Stretch::Normal,
            style: want_style,
        });
        let face = id
            .and_then(|id| db.face(id))
            .or_else(|| db.faces().next())?;
        Some(self.finish(face, FontMatch::Fallback, want_weight, want_style, true))
    }

    fn query(
        &self,
        db: &fontdb::Database,
        family: &str,
        weight: fontdb::Weight,
        style: fontdb::Style,
        matched: FontMatch,
    ) -> Option<Resolved> {
        // fontdb matches family names exactly; find the installed spelling case-insensitively.
        let name = db
            .faces()
            .flat_map(family_names)
            .find(|n| n.eq_ignore_ascii_case(family))?
            .to_string();
        let id = db.query(&fontdb::Query {
            families: &[fontdb::Family::Name(&name)],
            weight,
            stretch: fontdb::Stretch::Normal,
            style,
        })?;
        let face = db.face(id)?;
        Some(self.finish(face, matched, weight, style, true))
    }

    fn finish(
        &self,
        face: &fontdb::FaceInfo,
        matched: FontMatch,
        want_weight: fontdb::Weight,
        want_style: fontdb::Style,
        allow_synthetic: bool,
    ) -> Resolved {
        let family = family_names(face).next().unwrap_or("").to_string();
        Resolved {
            family,
            weight: face.weight,
            style: face.style,
            stretch: face.stretch,
            face: face.id,
            matched,
            faux_bold: allow_synthetic
                && want_weight.0 >= 600
                && face.weight.0 + 150 < want_weight.0,
            faux_italic: allow_synthetic
                && want_style != fontdb::Style::Normal
                && face.style == fontdb::Style::Normal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// X4-5: every other profile's per-user font folders, not the running user's own (fontdb
    /// loads those) and not profiles without any.
    #[test]
    fn every_users_font_folder_is_found() {
        let root = std::env::temp_dir().join(format!("render-userfonts-{}", std::process::id()));
        let fonts = |user: &str, roam: &str| {
            ["AppData", roam, "Microsoft", "Windows", "Fonts"]
                .iter()
                .fold(root.join(user), |p, c| p.join(c))
        };
        for d in [
            fonts("anna", "Local"),
            fonts("anna", "Roaming"),
            fonts("ben", "Local"),
            fonts("me", "Local"),
        ] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::create_dir_all(root.join("nofonts").join("AppData")).unwrap();
        assert_eq!(
            user_font_dirs(&root, Some(&root.join("me"))),
            vec![
                fonts("anna", "Local"),
                fonts("anna", "Roaming"),
                fonts("ben", "Local")
            ]
        );
        assert_eq!(user_font_dirs(&root, None).len(), 4);
        assert!(user_font_dirs(&root.join("missing"), None).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    /// The system's DejaVu files, copied into a "library" folder at test time (nothing
    /// third-party in the repository): `None` where DejaVu isn't installed in the usual Linux
    /// place.
    fn dejavu(name: &str) -> Option<PathBuf> {
        let p = std::path::Path::new("/usr/share/fonts/truetype/dejavu").join(name);
        p.is_file().then_some(p)
    }

    fn library_copy(tag: &str, src: &std::path::Path) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("render-libfonts-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let to = dir.join(format!(
            "Library {}",
            src.file_name().unwrap().to_string_lossy()
        ));
        std::fs::copy(src, &to).unwrap();
        to
    }

    fn families(db: &fontdb::Database) -> Vec<String> {
        let mut v: Vec<String> = db
            .faces()
            .flat_map(family_names)
            .map(str::to_string)
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// A font the library holds is in the database once its files are set, and gone again when
    /// they no longer hold it; built off the calling thread and handed over by `poll`.
    #[test]
    fn the_database_takes_in_and_lets_go_of_a_library_font() {
        let (Some(sans), Some(serif)) = (dejavu("DejaVuSans.ttf"), dejavu("DejaVuSerif.ttf"))
        else {
            eprintln!("DejaVu isn't installed: skipped");
            return;
        };
        let lib_serif = library_copy("reload", &serif);
        let mut base = fontdb::Database::new();
        base.load_font_file(&sans).unwrap();
        let source = LibraryFonts::new();
        let (fs, mut loader) = LibraryLoader::start(base, "en-US".into(), Some(source.clone()));
        assert_eq!(families(fs.db()), vec!["DejaVu Sans".to_string()]);
        assert!(loader.poll().is_none(), "nothing changed");

        let wait = |loader: &mut LibraryLoader| {
            for _ in 0..500 {
                if let Some(fs) = loader.poll() {
                    return fs;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            panic!("the library's fonts were never taken in");
        };
        assert!(source.set(vec![lib_serif.clone()]));
        assert!(
            !source.set(vec![lib_serif.clone()]),
            "the same files: no change"
        );
        let fs = wait(&mut loader);
        assert_eq!(
            families(fs.db()),
            vec!["DejaVu Sans".to_string(), "DejaVu Serif".to_string()]
        );
        let serif_face = fs
            .db()
            .faces()
            .find(|f| family_names(f).any(|n| n == "DejaVu Serif"))
            .unwrap();
        assert!(loader.is_library(serif_face.id));
        let sans_face = fs
            .db()
            .faces()
            .find(|f| family_names(f).any(|n| n == "DejaVu Sans"))
            .unwrap();
        assert!(!loader.is_library(sans_face.id));

        assert!(source.set(Vec::new()));
        let fs = wait(&mut loader);
        assert_eq!(families(fs.db()), vec!["DejaVu Sans".to_string()]);
        assert!(loader.poll().is_none());
        let _ = std::fs::remove_dir_all(lib_serif.parent().unwrap());
    }

    /// A library face replaces the system's face of the same family, weight and style: one
    /// face is left, the library's, and the resolver picks it.
    #[test]
    fn a_library_font_wins_over_the_systems() {
        let Some(sans) = dejavu("DejaVuSans.ttf") else {
            eprintln!("DejaVu isn't installed: skipped");
            return;
        };
        let lib_sans = library_copy("wins", &sans);
        let mut base = fontdb::Database::new();
        base.load_font_file(&sans).unwrap();
        let system_ids: HashSet<fontdb::ID> = base.faces().map(|f| f.id).collect();
        let (db, library) = with_library(&base, std::slice::from_ref(&lib_sans));
        let faces: Vec<&fontdb::FaceInfo> = db
            .faces()
            .filter(|f| family_names(f).any(|n| n == "DejaVu Sans"))
            .collect();
        assert_eq!(faces.len(), 1, "one DejaVu Sans Book left");
        assert!(library.contains(&faces[0].id));
        assert!(!system_ids.contains(&faces[0].id));
        let mut resolver =
            FontResolver::new(FontSubstitutionTable::default(), "DejaVu Sans".into());
        let r = resolver
            .resolve(
                &db,
                &FontRef {
                    family: "DejaVu Sans".into(),
                    weight: 400,
                    italic: false,
                    postscript_name: None,
                },
            )
            .unwrap();
        assert_eq!(r.matched, FontMatch::Family);
        assert!(library.contains(&r.face));
        // A face of another weight stays the system's (only the same face is replaced).
        let mut base2 = base.clone();
        if let Some(bold) = dejavu("DejaVuSans-Bold.ttf") {
            base2.load_font_file(&bold).unwrap();
            let (db2, _) = with_library(&base2, std::slice::from_ref(&lib_sans));
            assert_eq!(
                db2.faces()
                    .filter(|f| family_names(f).any(|n| n == "DejaVu Sans"))
                    .count(),
                2
            );
        }
        let _ = std::fs::remove_dir_all(lib_sans.parent().unwrap());
    }

    /// A library file past the size cap is skipped (never read whole), the others taken in.
    #[test]
    fn a_library_font_past_the_cap_is_skipped() {
        let Some(serif) = dejavu("DejaVuSerif.ttf") else {
            eprintln!("DejaVu isn't installed: skipped");
            return;
        };
        let lib_serif = library_copy("cap", &serif);
        let size = std::fs::metadata(&lib_serif).unwrap().len();
        // A "font" far past the cap, sparse (no disk used).
        let huge = lib_serif.with_file_name("Huge.ttf");
        std::fs::File::create(&huge)
            .unwrap()
            .set_len(model::MAX_FONT_BYTES + 1)
            .unwrap();
        assert!(read_capped(&huge, model::MAX_FONT_BYTES).unwrap().is_none());
        assert!(read_capped(&lib_serif, size).unwrap().is_some());
        assert!(read_capped(&lib_serif, size - 1).unwrap().is_none());
        let base = fontdb::Database::new();
        let (db, library) = with_library(&base, &[huge.clone(), lib_serif.clone()]);
        assert_eq!(families(&db), vec!["DejaVu Serif".to_string()]);
        assert_eq!(library.len(), db.faces().count());
        // Under a cap smaller than the real font, it is skipped too.
        let (db, library) = with_library_capped(&base, std::slice::from_ref(&lib_serif), size - 1);
        assert!(library.is_empty() && db.faces().count() == 0);
        let _ = std::fs::remove_dir_all(lib_serif.parent().unwrap());
    }
}
