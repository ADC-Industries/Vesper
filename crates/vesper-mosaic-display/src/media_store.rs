//! The box's media folder (`<state>/media/`): files the site's server puts (`PUT media/{name}`,
//! the site's logo [`protocol::mosaic_box::LOGO_MEDIA`]; slideshow stills later), listed by
//! hash (`GET media`) so the server sends only what differs. Kept on disk: a screen's logo
//! fallback keeps working with the site's server down and after a restart.
//!
//! Each file is written atomically ([`crate::state::write_atomic`]): a screen shows the new
//! file as soon as it is whole, never half of one. The logo is decoded once per version
//! ([`MediaStore::logo`]) for the screens' fallback ([`crate::fallback`]).

use protocol::mosaic_box::{BoxMedia, BoxMediaList, LOGO_MEDIA};
use protocol::{ApiError, ErrorCode};
use sha2::Digest;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

/// The folder's name in the state folder.
pub const MEDIA_DIR: &str = "media";
/// The largest file, bytes.
pub const MAX_FILE: usize = 32 << 20;
/// The most files kept.
pub const MAX_FILES: usize = 256;
/// The longest name.
pub const MAX_NAME: usize = 64;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// A decoded logo and its version (a new number whenever the file changes).
#[derive(Clone, Debug)]
pub struct Logo {
    /// Changes whenever the file does (the renderer's cache key).
    pub version: u64,
    /// The pixels, straight-alpha sRGB.
    pub image: Arc<image::RgbaImage>,
}

#[derive(Default)]
struct Cache {
    /// SHA-256 by name, with the size and modification time it was taken at.
    hashes: HashMap<String, (u64, Option<SystemTime>, String)>,
    /// The logo as last decoded (`None` inside: there is none, or it can't be decoded), with
    /// the generation it was read at.
    logo: Option<(u64, Option<Logo>)>,
}

/// The media folder (see the module docs).
pub struct MediaStore {
    dir: PathBuf,
    cache: Mutex<Cache>,
    /// Counts puts and deletes: the logo is read again after one.
    generation: Mutex<u64>,
}

/// Whether `name` may be a file of the media folder: letters, digits, `.`, `_`, `-`, starting
/// with a letter or digit, at most [`MAX_NAME`] long, not a temporary file's name.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && !name.ends_with(".tmp")
}

fn bad_name(name: &str) -> ApiError {
    ApiError::invalid(
        "name",
        format!(
            "{name:?} isn't a media name (letters, digits, '.', '_' and '-', at most {MAX_NAME})"
        ),
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl MediaStore {
    /// The media folder of `state_dir` (made when the first file comes).
    pub fn new(state_dir: &Path) -> Arc<MediaStore> {
        Arc::new(MediaStore {
            dir: state_dir.join(MEDIA_DIR),
            cache: Mutex::default(),
            generation: Mutex::new(1),
        })
    }

    /// Where `name` is kept.
    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// `GET media`: every file with its size and hash, by name.
    pub fn list(&self) -> BoxMediaList {
        let mut media = Vec::new();
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return BoxMediaList::default();
        };
        let mut cache = lock(&self.cache);
        let mut seen = Vec::new();
        for e in entries.flatten() {
            let Some(name) = e.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Ok(meta) = e.metadata() else { continue };
            if !meta.is_file() || !valid_name(&name) {
                continue;
            }
            let (size, mtime) = (meta.len(), meta.modified().ok());
            let sha = match cache.hashes.get(&name) {
                Some((s, m, h)) if *s == size && *m == mtime => h.clone(),
                _ => match std::fs::read(e.path()) {
                    Ok(bytes) => {
                        let h = hex(&sha2::Sha256::digest(&bytes));
                        cache.hashes.insert(name.clone(), (size, mtime, h.clone()));
                        h
                    }
                    Err(_) => continue,
                },
            };
            seen.push(name.clone());
            media.push(BoxMedia {
                name,
                size,
                sha256: sha,
            });
        }
        cache.hashes.retain(|n, _| seen.contains(n));
        media.sort_by(|a, b| a.name.cmp(&b.name));
        BoxMediaList { media }
    }

    /// `PUT media/{name}`: keeps `bytes` as `name` (atomically). A logo must be an image the
    /// box can show.
    pub fn put(&self, name: &str, bytes: &[u8]) -> Result<(), ApiError> {
        if !valid_name(name) {
            return Err(bad_name(name));
        }
        if bytes.len() > MAX_FILE {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                format!("a media file is at most {} MB", MAX_FILE >> 20),
            ));
        }
        if name == LOGO_MEDIA {
            image::load_from_memory(bytes).map_err(|e| {
                ApiError::new(
                    ErrorCode::BadRequest,
                    format!("the logo isn't an image this box can show: {e}"),
                )
            })?;
        }
        let exists = self.path(name).is_file();
        if !exists && self.list().media.len() >= MAX_FILES {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!("the box keeps at most {MAX_FILES} media files"),
            ));
        }
        crate::state::write_atomic(&self.path(name), bytes).map_err(|e| {
            ApiError::new(
                ErrorCode::Internal,
                format!("the box couldn't keep {name}: {e}"),
            )
        })?;
        *lock(&self.generation) += 1;
        tracing::info!(name, bytes = bytes.len(), "media kept");
        Ok(())
    }

    /// `DELETE media/{name}` (nothing there: fine).
    pub fn delete(&self, name: &str) -> Result<(), ApiError> {
        if !valid_name(name) {
            return Err(bad_name(name));
        }
        match std::fs::remove_file(self.path(name)) {
            Ok(()) => {
                *lock(&self.generation) += 1;
                tracing::info!(name, "media removed");
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(ApiError::new(
                ErrorCode::Internal,
                format!("the box couldn't remove {name}: {e}"),
            )),
        }
    }

    /// The site's logo, decoded (none: the box has none, or it can't be decoded). Read from
    /// disk again only after a put or delete.
    pub fn logo(&self) -> Option<Logo> {
        let generation = *lock(&self.generation);
        let mut cache = lock(&self.cache);
        if let Some((g, logo)) = &cache.logo
            && *g == generation
        {
            return logo.clone();
        }
        let logo = std::fs::read(self.path(LOGO_MEDIA))
            .ok()
            .and_then(|bytes| match image::load_from_memory(&bytes) {
                Ok(img) => Some(img.to_rgba8()),
                Err(e) => {
                    tracing::warn!("the logo can't be shown: {e}");
                    None
                }
            })
            .map(|img| Logo {
                version: generation,
                image: Arc::new(img),
            });
        cache.logo = Some((generation, logo.clone()));
        logo
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("vesper-mosaic-media-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A small PNG of one colour.
    pub(crate) fn png(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn names_are_plain_file_names() {
        for ok in ["logo.png", "slide-01.png", "a", "Still_2.jpg"] {
            assert!(valid_name(ok), "{ok}");
        }
        let long = "a".repeat(MAX_NAME + 1);
        for bad in [
            "",
            ".hidden",
            "../logo.png",
            "a/b",
            "a\\b",
            "logo.png.1.2.tmp",
            "space name",
            long.as_str(),
        ] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn files_are_kept_listed_by_hash_and_removed() {
        let dir = temp("list");
        let m = MediaStore::new(&dir);
        assert!(m.list().media.is_empty());
        assert!(m.logo().is_none());
        let logo = png(8, 4, [200, 10, 10]);
        m.put(LOGO_MEDIA, &logo).unwrap();
        m.put("still-1.png", b"not checked").unwrap();
        let l = m.list().media;
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].name, LOGO_MEDIA);
        assert_eq!(l[0].size, logo.len() as u64);
        assert_eq!(l[0].sha256, hex(&sha2::Sha256::digest(&logo)));
        let first = m.logo().expect("the logo");
        assert_eq!(first.image.dimensions(), (8, 4));
        assert_eq!(m.logo().unwrap().version, first.version, "decoded once");

        // A new logo is a new version; one that isn't an image is refused, the old kept.
        m.put(LOGO_MEDIA, &png(2, 2, [0, 0, 255])).unwrap();
        let second = m.logo().unwrap();
        assert!(second.version > first.version);
        assert_eq!(second.image.dimensions(), (2, 2));
        let e = m.put(LOGO_MEDIA, b"<html>").unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest);
        assert_eq!(m.logo().unwrap().image.dimensions(), (2, 2));

        assert_eq!(
            m.put("../x", b"x").unwrap_err().field.as_deref(),
            Some("name")
        );
        m.delete(LOGO_MEDIA).unwrap();
        m.delete(LOGO_MEDIA).unwrap();
        assert!(m.logo().is_none());
        assert_eq!(m.list().media.len(), 1);

        // Kept across a restart (the server may be down then).
        m.put(LOGO_MEDIA, &logo).unwrap();
        let again = MediaStore::new(&dir);
        assert_eq!(again.logo().unwrap().image.dimensions(), (8, 4));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
