//! The content file: one presentation, playlist or theme as a file of the Codex's media
//! library, the content of its entry in a collection's part set ([`super::content_sets`];
//! the richer-sets plan, owner 2026-12-17); and a media bin's own settings, the content of
//! the entry in the bin's set ([`super::bin_sets`]).
//!
//! **The file** is compact, deterministic JSON (keys sorted at every level, no spaces), so
//! the same document always gives the same bytes and the same SHA-256:
//!
//! ```text
//! {"assets":{ID:{"item","kind","name","sha256"}},"document":{…},"format":"vesper.presentation",
//!  "formatVersion":1}
//! ```
//!
//! `format` is `vesper.presentation`, `vesper.playlist`, `vesper.theme` or `vesper.bin`
//! ([`ContentFormat`]);
//! `document` the Vesper document as stored (its own `schemaVersion` inside); `assets` the
//! media assets it uses, by asset id, each with its library item, that item's SHA-256, its
//! kind and name, so another campus can find the media again. A file of a newer
//! [`FORMAT_VERSION`] is refused with a sentence that says so ([`ContentFileError::Newer`]),
//! never half read.
//!
//! **Its name** in the library: `"<name> (<8 hex>).json"` ([`file_name`]): the document's
//! name made safe for Windows and Linux file systems, and the first 8 hex digits of its id,
//! so two documents of one name stay two files. A document's name is 1 to [`MAX_NAME`]
//! characters, never empty ([`check_name`]: IDN's entry names, and the owner's rule that a
//! presentation or playlist always has a name).
//!
//! **The entry's data** ([`EntryData`]): what the Codex reads without opening the file:
//! `{"v", "id", "schema", "rev", "sha256", "size"}` and a few listing fields
//! ([`Listing`]: what library lists sort and search by). It aims at [`DATA_TARGET`] bytes
//! (listing fields are dropped to stay within it) and is refused above [`DATA_MAX`].

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// The content file format this Codex writes and reads (a newer one is refused).
pub const FORMAT_VERSION: u32 = 1;
/// The entry data's own version (`"v"`).
pub const DATA_VERSION: u32 = 1;
/// A document's name: at most this many characters (IDN's entry names; never empty).
pub const MAX_NAME: usize = idn_library::index::MAX_SET_ENTRY_NAME;
/// An entry's data aims at this many bytes (listing fields dropped to stay within it)…
pub const DATA_TARGET: usize = 1024;
/// …and is refused above this many.
pub const DATA_MAX: usize = 2048;
/// The document's name in a file name: at most this many bytes (UTF-8), cut at a character,
/// so the whole name (with ` (12345678).json`) stays well within the 255 bytes Linux and the
/// 255 UTF-16 units Windows allow.
pub const MAX_FILE_STEM: usize = 150;
/// A listing field's text: at most this many characters.
pub const MAX_LISTING_TEXT: usize = 100;

/// What a content file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ContentFormat {
    Presentation,
    Playlist,
    Theme,
    /// A media bin's items' own settings ([`super::bin_sets`]), not a document of a part.
    MediaBin,
}

impl ContentFormat {
    /// Every format.
    pub const ALL: [ContentFormat; 4] = [
        ContentFormat::Presentation,
        ContentFormat::Playlist,
        ContentFormat::Theme,
        ContentFormat::MediaBin,
    ];

    /// Its `format` in the file (`vesper.presentation`).
    pub fn as_str(self) -> &'static str {
        match self {
            ContentFormat::Presentation => "vesper.presentation",
            ContentFormat::Playlist => "vesper.playlist",
            ContentFormat::Theme => "vesper.theme",
            ContentFormat::MediaBin => "vesper.bin",
        }
    }

    /// The format a file's `format` names (`None`: not one of Vesper's).
    pub fn parse(s: &str) -> Option<ContentFormat> {
        ContentFormat::ALL.into_iter().find(|f| f.as_str() == s)
    }

    /// The word for one, in sentences ("presentation").
    pub fn noun(self) -> &'static str {
        match self {
            ContentFormat::Presentation => "presentation",
            ContentFormat::Playlist => "playlist",
            ContentFormat::Theme => "theme",
            ContentFormat::MediaBin => "media bin",
        }
    }

    /// A file name's stem when the name leaves nothing a file system takes.
    fn fallback_stem(self) -> &'static str {
        match self {
            ContentFormat::Presentation => "Presentation",
            ContentFormat::Playlist => "Playlist",
            ContentFormat::Theme => "Theme",
            ContentFormat::MediaBin => "Bin",
        }
    }
}

impl std::fmt::Display for ContentFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A media asset a document uses, as its content file names it: the library item, that
/// item's SHA-256 (to find the media again where the item's id is unknown), the asset's
/// kind (`video`, `image`, `audio`) and name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AssetRef {
    pub item: String,
    pub sha256: String,
    pub kind: String,
    pub name: String,
}

/// A content file: a document and the media assets it uses.
#[derive(Clone, Debug, PartialEq)]
pub struct ContentFile {
    pub format: ContentFormat,
    /// The Vesper document as stored (its `schemaVersion` inside).
    pub document: Value,
    /// The media assets it uses, by asset id.
    pub assets: BTreeMap<String, AssetRef>,
}

/// Why a content file, its name or its entry's data was refused. Each says it in a sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContentFileError {
    /// Written by a newer Vesper: its `formatVersion`.
    Newer { format_version: u64 },
    /// Not a content file Vesper can read (why).
    Unreadable(String),
    /// A file of another kind than asked for: what it is.
    OtherFormat {
        wanted: ContentFormat,
        found: ContentFormat,
    },
    /// The document's name can't be an entry's (why).
    Name(String),
    /// The entry's data would be this many bytes, more than [`DATA_MAX`].
    DataTooBig(usize),
}

impl std::fmt::Display for ContentFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ContentFileError::Newer { format_version } => write!(
                f,
                "this was saved by a newer Vesper (content file format {format_version}; this Codex reads format {FORMAT_VERSION}): update this server to open it"
            ),
            ContentFileError::Unreadable(why) => {
                write!(f, "this is not a content file Vesper can read: {why}")
            }
            ContentFileError::OtherFormat { wanted, found } => write!(
                f,
                "this content file holds a {}, not a {}",
                found.noun(),
                wanted.noun()
            ),
            ContentFileError::Name(why) => f.write_str(why),
            ContentFileError::DataTooBig(n) => write!(
                f,
                "the entry's data would be {n} bytes, more than the {DATA_MAX} it may have"
            ),
        }
    }
}

impl std::error::Error for ContentFileError {}

impl ContentFile {
    /// Document `doc` (any Vesper document that serializes) as a content file of `format`.
    pub fn of<T: Serialize>(
        format: ContentFormat,
        doc: &T,
        assets: BTreeMap<String, AssetRef>,
    ) -> Result<ContentFile, ContentFileError> {
        let document =
            serde_json::to_value(doc).map_err(|e| ContentFileError::Unreadable(e.to_string()))?;
        if !document.is_object() {
            return Err(ContentFileError::Unreadable(
                "its document is not an object".into(),
            ));
        }
        Ok(ContentFile {
            format,
            document,
            assets,
        })
    }

    /// The file's bytes: compact, keys sorted at every level (the same document, the same
    /// bytes).
    pub fn encode(&self) -> Vec<u8> {
        let assets: Map<String, Value> = self
            .assets
            .iter()
            .map(|(k, a)| {
                (
                    k.clone(),
                    json!({"item": a.item, "kind": a.kind, "name": a.name, "sha256": a.sha256}),
                )
            })
            .collect();
        let v = json!({
            "format": self.format.as_str(),
            "formatVersion": FORMAT_VERSION,
            "document": self.document,
            "assets": assets,
        });
        canonical_bytes(&v)
    }

    /// A content file read back from `bytes`: refused when it isn't one, or when a newer
    /// Vesper wrote it ([`ContentFileError::Newer`]).
    pub fn decode(bytes: &[u8]) -> Result<ContentFile, ContentFileError> {
        let v: Value = serde_json::from_slice(bytes)
            .map_err(|e| ContentFileError::Unreadable(format!("not JSON ({e})")))?;
        let Some(o) = v.as_object() else {
            return Err(ContentFileError::Unreadable("not a JSON object".into()));
        };
        let format = o
            .get("format")
            .and_then(Value::as_str)
            .ok_or_else(|| ContentFileError::Unreadable("it names no format".into()))?;
        let format = ContentFormat::parse(format).ok_or_else(|| {
            ContentFileError::Unreadable(format!("its format {format:?} is not Vesper's"))
        })?;
        let version = o
            .get("formatVersion")
            .and_then(Value::as_u64)
            .ok_or_else(|| ContentFileError::Unreadable("it names no format version".into()))?;
        if version > u64::from(FORMAT_VERSION) {
            return Err(ContentFileError::Newer {
                format_version: version,
            });
        }
        if version == 0 {
            return Err(ContentFileError::Unreadable(
                "its format version is 0".into(),
            ));
        }
        let document = match o.get("document") {
            Some(d) if d.is_object() => d.clone(),
            _ => {
                return Err(ContentFileError::Unreadable(
                    "its document is missing or not an object".into(),
                ));
            }
        };
        let assets = match o.get("assets") {
            None | Some(Value::Null) => BTreeMap::new(),
            Some(a) => serde_json::from_value::<BTreeMap<String, AssetRef>>(a.clone())
                .map_err(|e| ContentFileError::Unreadable(format!("its assets: {e}")))?,
        };
        Ok(ContentFile {
            format,
            document,
            assets,
        })
    }

    /// [`decode`](Self::decode), refused when the file holds another kind than `wanted`.
    pub fn decode_as(bytes: &[u8], wanted: ContentFormat) -> Result<ContentFile, ContentFileError> {
        let f = ContentFile::decode(bytes)?;
        if f.format != wanted {
            return Err(ContentFileError::OtherFormat {
                wanted,
                found: f.format,
            });
        }
        Ok(f)
    }

    /// The document as Vesper's type `T`.
    pub fn document_as<T: serde::de::DeserializeOwned>(&self) -> Result<T, ContentFileError> {
        serde_json::from_value(self.document.clone())
            .map_err(|e| ContentFileError::Unreadable(format!("its document: {e}")))
    }

    /// The document's id (`"id"`), when it has one.
    pub fn id(&self) -> Option<&str> {
        self.document.get("id").and_then(Value::as_str)
    }

    /// The document's name (`"name"`; none: empty).
    pub fn name(&self) -> &str {
        self.document
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    /// The document's schema version (`"schemaVersion"`; none: 1, as Vesper reads it).
    pub fn schema(&self) -> u32 {
        self.document
            .get("schemaVersion")
            .and_then(Value::as_u64)
            .and_then(|s| u32::try_from(s).ok())
            .unwrap_or(1)
    }
}

/// `v` with every object's keys in order (whatever order the JSON map keeps).
pub fn canonical(v: &Value) -> Value {
    match v {
        Value::Object(o) => {
            let mut keys: Vec<&String> = o.keys().collect();
            keys.sort();
            let mut m = Map::new();
            for k in keys {
                m.insert(k.clone(), canonical(&o[k]));
            }
            Value::Object(m)
        }
        Value::Array(a) => Value::Array(a.iter().map(canonical).collect()),
        other => other.clone(),
    }
}

/// `v` as compact JSON with its keys in order: the same value, the same bytes.
pub fn canonical_bytes(v: &Value) -> Vec<u8> {
    serde_json::to_vec(&canonical(v)).unwrap_or_default()
}

/// The SHA-256 of `bytes`, as 64 lowercase hex digits (the library's form).
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Whether `name` may be a document's name (an entry's): 1 to [`MAX_NAME`] characters, not
/// only spaces, no control characters. The sentence when not.
pub fn check_name(format: ContentFormat, name: &str) -> Result<(), ContentFileError> {
    if name.trim().is_empty() {
        return Err(ContentFileError::Name(format!(
            "a {} needs a name",
            format.noun()
        )));
    }
    if name.chars().count() > MAX_NAME {
        return Err(ContentFileError::Name(format!(
            "a {}'s name has at most {MAX_NAME} characters",
            format.noun()
        )));
    }
    if name.chars().any(char::is_control) {
        return Err(ContentFileError::Name(format!(
            "a {}'s name can't hold control characters",
            format.noun()
        )));
    }
    Ok(())
}

/// The content file's name in the library: `"<name> (<8 hex>).json"`: `name` made safe for
/// Windows and Linux file systems (no `/ \ < > : " | ? *` or control characters, no dots or
/// spaces at its ends, at most [`MAX_FILE_STEM`] bytes), and the first 8 hex digits of `id`
/// (a UUID's; an id without 8 hex digits: of its SHA-256). Refused for a name a document
/// can't have ([`check_name`]).
pub fn file_name(format: ContentFormat, name: &str, id: &str) -> Result<String, ContentFileError> {
    check_name(format, name)?;
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_control() || r#"/\<>:"|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut stem = String::new();
    for c in safe.trim().chars() {
        if stem.len() + c.len_utf8() > MAX_FILE_STEM {
            break;
        }
        stem.push(c);
    }
    let stem = stem
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' '])
        .to_string();
    let stem = if stem.is_empty() {
        format.fallback_stem().to_string()
    } else {
        stem
    };
    Ok(format!("{stem} ({}).json", short_id(id)))
}

/// The first 8 hex digits of `id` (lowercase; an id with fewer: of its SHA-256).
pub fn short_id(id: &str) -> String {
    let hex: String = id
        .chars()
        .filter(char::is_ascii_hexdigit)
        .take(8)
        .collect::<String>()
        .to_ascii_lowercase();
    if hex.len() == 8 {
        hex
    } else {
        sha256_hex(id.as_bytes())[..8].to_string()
    }
}

/// An entry's listing fields: what library lists sort and search by without opening the
/// file. Each optional; texts at most [`MAX_LISTING_TEXT`] characters. Never an order
/// (library content has none).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Listing {
    /// A presentation's library (shelf) id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<String>,
    /// A presentation's category.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// A presentation's language (BCP 47).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// A song's CCLI number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ccli: Option<String>,
    /// A song's artist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    /// A playlist's purpose (`service`, `audio`…).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    /// How many items a playlist holds, or slides a presentation or theme has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
}

impl Listing {
    /// The listing fields of `document` (a document of `format`, as stored).
    pub fn of(format: ContentFormat, document: &Value) -> Listing {
        let text = |v: &Value| -> Option<String> {
            v.as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(MAX_LISTING_TEXT).collect())
        };
        match format {
            ContentFormat::Presentation => Listing {
                library: text(&document["library"]),
                category: text(&document["category"]),
                language: text(&document["language"]),
                ccli: text(&document["songInfo"]["ccliNumber"]),
                artist: text(&document["songInfo"]["artist"]),
                count: document["sections"].as_array().map(|sections| {
                    sections
                        .iter()
                        .map(|s| s["slides"].as_array().map_or(0, Vec::len) as u64)
                        .sum()
                }),
                ..Listing::default()
            },
            ContentFormat::Playlist => Listing {
                purpose: text(&document["kind"]["purpose"]),
                count: document["kind"]["items"]
                    .as_array()
                    .map(|a| a.len() as u64)
                    .or_else(|| (document["kind"]["type"] == "playlist").then_some(0)),
                ..Listing::default()
            },
            ContentFormat::Theme => Listing {
                count: document["slides"].as_array().map(|a| a.len() as u64),
                ..Listing::default()
            },
            ContentFormat::MediaBin => Listing {
                count: document["items"].as_array().map(|a| a.len() as u64),
                ..Listing::default()
            },
        }
    }

    /// Drops the field least needed for lists (the longest text first; the count last).
    /// Whether one was dropped.
    fn drop_one(&mut self) -> bool {
        let texts: [&mut Option<String>; 6] = [
            &mut self.artist,
            &mut self.category,
            &mut self.ccli,
            &mut self.language,
            &mut self.purpose,
            &mut self.library,
        ];
        if let Some(longest) = texts
            .into_iter()
            .filter(|t| t.is_some())
            .max_by_key(|t| t.as_ref().map_or(0, String::len))
        {
            *longest = None;
            return true;
        }
        self.count.take().is_some()
    }
}

/// A content entry's data (IDN's entry `data`, the Codex's own JSON): what the Codex knows
/// of the file without opening it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EntryData {
    /// This data's own version ([`DATA_VERSION`]).
    pub v: u32,
    /// The document's id.
    pub id: String,
    /// The document's schema version.
    pub schema: u32,
    /// The document's revision (Vesper's: 16 hex digits of the SHA-256 of its JSON).
    pub rev: String,
    /// The content file's SHA-256 and size.
    pub sha256: String,
    pub size: u64,
    /// Listing fields.
    #[serde(flatten)]
    pub listing: Listing,
}

impl EntryData {
    /// The data for content file `file` encoded as `bytes`, the document's revision `rev`
    /// (Vesper's), with its listing fields.
    pub fn for_file(file: &ContentFile, bytes: &[u8], rev: &str) -> EntryData {
        EntryData {
            v: DATA_VERSION,
            id: file.id().unwrap_or_default().to_string(),
            schema: file.schema(),
            rev: rev.to_string(),
            sha256: sha256_hex(bytes),
            size: bytes.len() as u64,
            listing: Listing::of(file.format, &file.document),
        }
    }

    /// As the entry carries it: listing fields dropped until it is within [`DATA_TARGET`]
    /// bytes; refused when it is still more than [`DATA_MAX`].
    pub fn to_value(&self) -> Result<Value, ContentFileError> {
        let mut d = self.clone();
        loop {
            let v = serde_json::to_value(&d).unwrap_or(Value::Null);
            let size = canonical_bytes(&v).len();
            if size <= DATA_TARGET || !d.listing.drop_one() {
                if size > DATA_MAX {
                    return Err(ContentFileError::DataTooBig(size));
                }
                return Ok(canonical(&v));
            }
        }
    }

    /// An entry's data as read (`None`: not a content entry's: no id or no SHA-256).
    pub fn from_value(v: &Value) -> Option<EntryData> {
        let d: EntryData = serde_json::from_value(v.clone()).ok()?;
        (!d.id.is_empty() && !d.sha256.is_empty()).then_some(d)
    }

    /// Whether a newer Vesper wrote this data.
    pub fn is_newer(&self) -> bool {
        self.v > DATA_VERSION
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "3f2a9c41-7d0e-4b5a-9c11-2e8f6a0b1d22";

    fn presentation() -> Value {
        json!({
            "schemaVersion": 2,
            "id": ID,
            "name": "Morning Light (Invented)",
            "library": "0b7d1e44-2c55-4c61-8f00-aa11bb22cc33",
            "category": "Hymn-like",
            "songInfo": {"ccliNumber": "0000001", "artist": "The Example Singers"},
            "sections": [
                {"name": "Verse 1", "slides": [{"text": "line one"}, {"text": "line two"}]},
                {"name": "Chorus", "slides": [{"text": "line three"}]}
            ]
        })
    }

    fn assets() -> BTreeMap<String, AssetRef> {
        [(
            "9d0c8b7a-6f5e-4d3c-2b1a-0f9e8d7c6b5a".to_string(),
            AssetRef {
                item: "00aa11bb22cc33dd".into(),
                sha256: "ab".repeat(32),
                kind: "image".into(),
                name: "Sunrise backdrop".into(),
            },
        )]
        .into_iter()
        .collect()
    }

    #[test]
    fn a_content_file_round_trips_and_its_bytes_are_deterministic() {
        let f = ContentFile::of(ContentFormat::Presentation, &presentation(), assets()).unwrap();
        let bytes = f.encode();
        // Compact, keys sorted at every level.
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(text.starts_with(r#"{"assets":{"#), "{text}");
        assert!(!text.contains(": ") && !text.contains(", "), "{text}");
        assert!(text.contains(r#""format":"vesper.presentation","formatVersion":1}"#));
        let back = ContentFile::decode(&bytes).unwrap();
        assert_eq!(back, f);
        // The same document with its keys in another order: the same bytes.
        let mut reordered = Map::new();
        let doc = presentation();
        let o = doc.as_object().unwrap();
        let mut keys: Vec<&String> = o.keys().collect();
        keys.reverse();
        for k in keys {
            reordered.insert(k.clone(), o[k].clone());
        }
        let g = ContentFile::of(
            ContentFormat::Presentation,
            &Value::Object(reordered),
            assets(),
        )
        .unwrap();
        assert_eq!(g.encode(), bytes);
        assert_eq!(sha256_hex(&g.encode()), sha256_hex(&bytes));
        assert_eq!(back.id(), Some(ID));
        assert_eq!(back.name(), "Morning Light (Invented)");
        assert_eq!(back.schema(), 2);
    }

    #[test]
    fn a_newer_format_version_is_refused_with_a_sentence() {
        let v = json!({"format": "vesper.theme", "formatVersion": 2, "document": {"id": ID}, "assets": {}});
        let e = ContentFile::decode(&serde_json::to_vec(&v).unwrap()).unwrap_err();
        assert_eq!(e, ContentFileError::Newer { format_version: 2 });
        let s = e.to_string();
        assert!(s.contains("newer Vesper") && s.contains("format 2"), "{s}");
    }

    #[test]
    fn files_that_are_not_content_files_are_refused() {
        for (bytes, why) in [
            (b"not json".to_vec(), "not JSON"),
            (b"[1,2]".to_vec(), "not a JSON object"),
            (
                br#"{"formatVersion":1,"document":{}}"#.to_vec(),
                "no format",
            ),
            (
                br#"{"format":"other.thing","formatVersion":1,"document":{}}"#.to_vec(),
                "not Vesper's",
            ),
            (
                br#"{"format":"vesper.playlist","document":{}}"#.to_vec(),
                "no format version",
            ),
            (
                br#"{"format":"vesper.playlist","formatVersion":1,"document":[]}"#.to_vec(),
                "not an object",
            ),
        ] {
            let e = ContentFile::decode(&bytes).unwrap_err();
            assert!(
                matches!(&e, ContentFileError::Unreadable(w) if w.contains(why)),
                "{why}: {e:?}"
            );
        }
        let theme = ContentFile::of(
            ContentFormat::Theme,
            &json!({"id": ID, "name": "Plain"}),
            BTreeMap::new(),
        )
        .unwrap()
        .encode();
        assert_eq!(
            ContentFile::decode_as(&theme, ContentFormat::Playlist).unwrap_err(),
            ContentFileError::OtherFormat {
                wanted: ContentFormat::Playlist,
                found: ContentFormat::Theme
            }
        );
        assert!(ContentFile::decode_as(&theme, ContentFormat::Theme).is_ok());
    }

    #[test]
    fn file_names_are_safe_on_windows_and_linux_and_carry_the_id() {
        let p = ContentFormat::Presentation;
        assert_eq!(
            file_name(p, "Morning Light", ID).unwrap(),
            "Morning Light (3f2a9c41).json"
        );
        assert_eq!(
            file_name(p, r#"A/B\C<D>E:F"G|H?I*J"#, ID).unwrap(),
            "A_B_C_D_E_F_G_H_I_J (3f2a9c41).json"
        );
        assert_eq!(
            file_name(p, "  ..Hidden start. ", ID).unwrap(),
            "Hidden start (3f2a9c41).json"
        );
        // Nothing a file system takes left: the kind's word.
        assert_eq!(
            file_name(ContentFormat::Playlist, "...", ID).unwrap(),
            "Playlist (3f2a9c41).json"
        );
        // A long name in many bytes: cut at a character, within the stem's bytes.
        let long: String = "é".repeat(MAX_NAME);
        let n = file_name(p, &long, ID).unwrap();
        assert!(
            n.len() <= MAX_FILE_STEM + " (12345678).json".len(),
            "{}",
            n.len()
        );
        assert!(n.ends_with(" (3f2a9c41).json"));
        // No names that aren't names.
        assert!(matches!(
            file_name(p, "", ID),
            Err(ContentFileError::Name(_))
        ));
        assert!(matches!(
            file_name(p, "   ", ID),
            Err(ContentFileError::Name(_))
        ));
        assert!(matches!(
            file_name(p, &"x".repeat(MAX_NAME + 1), ID),
            Err(ContentFileError::Name(_))
        ));
        assert!(matches!(
            file_name(p, "tab\there", ID),
            Err(ContentFileError::Name(_))
        ));
        assert!(file_name(p, &"x".repeat(MAX_NAME), ID).is_ok());
        // An id without 8 hex digits: of its SHA-256.
        assert_eq!(short_id("zz"), sha256_hex(b"zz")[..8].to_string());
        assert_eq!(short_id(ID), "3f2a9c41");
    }

    #[test]
    fn entry_data_carries_the_file_and_listing_fields_within_its_limits() {
        let f = ContentFile::of(ContentFormat::Presentation, &presentation(), assets()).unwrap();
        let bytes = f.encode();
        let d = EntryData::for_file(&f, &bytes, "0123456789abcdef");
        assert_eq!(d.v, DATA_VERSION);
        assert_eq!(d.id, ID);
        assert_eq!(d.schema, 2);
        assert_eq!(d.size, bytes.len() as u64);
        assert_eq!(d.sha256, sha256_hex(&bytes));
        assert_eq!(d.listing.ccli.as_deref(), Some("0000001"));
        assert_eq!(d.listing.category.as_deref(), Some("Hymn-like"));
        assert_eq!(d.listing.count, Some(3));
        let v = d.to_value().unwrap();
        assert!(canonical_bytes(&v).len() <= DATA_TARGET);
        assert_eq!(v["ccli"], "0000001");
        assert!(
            v.get("sortKey").is_none(),
            "library content carries no order"
        );
        assert_eq!(EntryData::from_value(&v), Some(d.clone()));
        assert_eq!(
            EntryData::from_value(&json!({"part": "themes", "v": 1})),
            None
        );
        // Over the target: listing fields go, the core stays.
        let mut big = d.clone();
        big.listing.category = Some("c".repeat(MAX_LISTING_TEXT));
        big.listing.artist = Some("a".repeat(MAX_LISTING_TEXT));
        big.listing.language = Some("l".repeat(MAX_LISTING_TEXT));
        big.listing.purpose = Some("p".repeat(MAX_LISTING_TEXT));
        big.listing.library = Some("b".repeat(MAX_LISTING_TEXT));
        big.listing.ccli = Some("9".repeat(MAX_LISTING_TEXT));
        big.id = "i".repeat(400);
        let v = big.to_value().unwrap();
        assert!(canonical_bytes(&v).len() <= DATA_TARGET, "{v}");
        assert_eq!(v["id"], big.id);
        // A core past the most: refused.
        big.id = "i".repeat(DATA_MAX);
        assert!(matches!(
            big.to_value(),
            Err(ContentFileError::DataTooBig(_))
        ));
    }

    #[test]
    fn listing_fields_of_playlists_and_themes() {
        let pl = json!({"id": ID, "name": "Sunday Example", "kind": {"type": "playlist", "purpose": "service", "items": [{}, {}]}});
        let l = Listing::of(ContentFormat::Playlist, &pl);
        assert_eq!((l.purpose.as_deref(), l.count), (Some("service"), Some(2)));
        let empty = json!({"id": ID, "name": "Empty Example", "kind": {"type": "playlist"}});
        assert_eq!(Listing::of(ContentFormat::Playlist, &empty).count, Some(0));
        let th = json!({"id": ID, "name": "Plain", "slides": [{}, {}, {}]});
        assert_eq!(Listing::of(ContentFormat::Theme, &th).count, Some(3));
        assert_eq!(
            ContentFormat::parse("vesper.playlist"),
            Some(ContentFormat::Playlist)
        );
        assert_eq!(
            ContentFormat::parse("vesper.bin"),
            Some(ContentFormat::MediaBin)
        );
        assert_eq!(ContentFormat::parse("vesper.timer"), None);
    }
}
