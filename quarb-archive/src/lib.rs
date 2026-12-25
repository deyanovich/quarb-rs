//! Zip, tar and 7z archive adapter for the Quarb query engine.
//!
//! Formats, every one through a pure-Rust library (so the wasm
//! build reads them too): zip (members deflate, deflate64, bzip2,
//! lzma; stored), tar plain and compressed with gzip, xz, bzip2
//! or zstd, and 7z (LZMA/LZMA2, bzip2 and zstd members excluded).
//! The format is told by its magic bytes, the extension deciding
//! only a plain `.tar`. Two more formats ride beside them: a CHM
//! help file (`ITSF`, through `libchm`, pure Rust): its members
//! under their paths, the HTML pages grafting as HTML, the `.hhc`
//! and `.hhk` sitemaps as members too, the `#SYSTEM` record's
//! locale naming the code page a page without a `<meta charset>`
//! decodes under; and RAR (`Rar!`), behind the opt-in `rar`
//! feature over the `unrar` crate, which binds rarlab's C++
//! library under its own licence — off for the playground and the
//! extension, on for `qua`; without the feature a RAR is refused
//! naming the feature. An MHTML web archive (`.mhtml`, `.mht`: a MIME
//! `multipart/related` envelope, a browser's "save as one file")
//! grafts like an archive too: each part is a member under the
//! path of its `Content-Location` (its `Content-ID`, or its
//! ordinal, when it has none), transfer-decoded and read under
//! the mount's source rule with the part's own charset as the
//! declaration, so the HTML part reads as HTML through the
//! compose graft.
//!
//! An archive is a directory tree in a file: entries become
//! nodes under their path (intermediate directories synthesized),
//! a file entry's content is its value (`::`, text lossily
//! decoded), and `:::size` / `:::compressed` (zip) report the
//! obvious. Half the world's document formats are zip archives —
//! `.jar`, `.docx`, `.xlsx`, `.odt`, `.epub` — and composed with
//! [`quarb-compose`], their inner XML/JSON is directly queryable:
//! `qua "/word/document.xml//'w:t'::" report.docx`.
//!
//! The index (entry list) loads at open; contents load lazily per
//! entry for zip, and in one pass for tar (the format is a
//! stream). Gzip'd tars (`.tar.gz`, `.tgz`) decompress
//! transparently. Read-only, like everything.

pub mod pack;

use quarb::source::SourceDecoding;
use quarb::{ArborAdapter, NodeId, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;

/// An error opening an archive.
#[derive(Debug, thiserror::Error)]
pub enum ArchiveError {
    /// (The two below hold their cause and are no link to it: with
    /// the cause as a source a front end printed the sentence
    /// twice, "0: archive: invalid Zip archive: … 1: invalid Zip
    /// archive: …".)
    #[error("archive: {0}")]
    Io(std::io::Error),
    #[error("archive: {0}")]
    Zip(zip::result::ZipError),
    /// The file ends before its archive does, or is damaged: said in
    /// the file's own terms, where a library's words named its
    /// internals ("Could not find EOCD", "failed to read entire
    /// block", a debug print of an end of file).
    #[error("archive: {0}")]
    Broken(&'static str),
    /// One file of a zip that is split over several.
    #[error(
        "archive: {0} of a split zip archive; a split archive is not read, since its members and its directory are in several files"
    )]
    SplitVolume(&'static str),
    /// A packing this reader does not unpack (`t.tar.lz4`): it fell
    /// to the text reader, "not valid UTF-8 at byte 6".
    #[error(
        "archive: the file is packed with {0}, which this reader does not unpack; it unpacks gzip, xz, lzma, bzip2 and zstd"
    )]
    Packing(&'static str),
    #[error(
        "archive: unrecognized format (expected zip, 7z, rar, chm, mhtml, or tar plain / gzip / xz / bzip2 / zstd)"
    )]
    Format,
    #[error(
        "archive: {name}: the members read so far exceed {limit} bytes decompressed; this reading holds the members of a tar, 7z, rar, chm or mhtml archive in memory"
    )]
    TooLarge { name: String, limit: u64 },
    #[error(
        "archive: the file holds no tar (its first block is no tar header); a compressed file that holds one file mounts as that file when its name ends in the compression's extension, .gz, .xz, .bz2, .zst or .lzma (notes.json.gz)"
    )]
    NotATar,
    #[error("archive: 7z: {0}")]
    SevenZ(String),
    #[error("archive: chm: {0}")]
    Chm(String),
    #[error("archive: rar: {0}")]
    Rar(String),
    #[error(
        "archive: a RAR archive needs the `rar` feature (the unrar library, rarlab's licence); this build reads zip, 7z, tar, chm and mhtml"
    )]
    RarUnavailable,
    #[error(
        "archive: {0} is not valid UTF-8 and declares no encoding; say it with ?encoding=LABEL"
    )]
    Undecoded(String),
    /// An entry name the mount's rule cannot decode (tar carries
    /// bytes; zip names follow zip's own UTF-8 flag).
    #[error("archive: entry name {0}")]
    Name(quarb::source::SourceError),
}

impl From<std::io::Error> for ArchiveError {
    fn from(e: std::io::Error) -> Self {
        ArchiveError::Io(e)
    }
}

impl From<zip::result::ZipError> for ArchiveError {
    fn from(e: zip::result::ZipError) -> Self {
        ArchiveError::Zip(e)
    }
}

/// Whether a read failed because the file ended: by the error's
/// kind, and by the words of the readers that say it in a message
/// alone (tar's "failed to read entire block" and "unexpected EOF
/// during skip", the gzip reader's "unexpected end of file", the
/// zstd reader's printed kind).
fn cut_short(e: &std::io::Error) -> bool {
    let said = e.to_string();
    e.kind() == std::io::ErrorKind::UnexpectedEof
        || said.contains("failed to read entire block")
        || said.contains("unexpected EOF")
        || said.contains("unexpected end of file")
        || said.contains("failed to fill whole buffer")
        || said.contains("decompression not finished but EOF reached")
        || said.contains("UnexpectedEof")
}

/// The sentence for a stream that ends before its packing's end, by
/// the packing.
fn cut_short_words(compression: Compression) -> &'static str {
    match compression {
        Compression::None => "the file is cut short: the tar ends before its last member does",
        Compression::Gzip => "the file is cut short: the gzip stream has no end",
        Compression::Bzip2 => "the file is cut short: the bzip2 stream has no end",
        Compression::Zstd => "the file is cut short: the zstd stream has no end",
        Compression::Xz => "the file is cut short: the xz stream has no end",
        Compression::Lzma => "the file is cut short: the lzma stream has no end",
    }
}

/// A zip that did not open, in the file's own terms where its ends
/// say what it is: `head` its first bytes, `tail` its last (the end
/// record stands in the last 64 KiB and a little).
fn zip_failure(e: zip::result::ZipError, head: &[u8], tail: &[u8]) -> ArchiveError {
    if !matches!(e, zip::result::ZipError::InvalidArchive(_)) {
        return ArchiveError::Zip(e);
    }
    // the mark a split archive's first volume opens with
    if head.starts_with(b"PK\x07\x08") {
        return ArchiveError::SplitVolume("the first volume");
    }
    // the end record, and the number of the volume it stands in
    let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06");
    match end {
        Some(at) => match tail.get(at + 4..at + 6) {
            Some(disk) if u16::from_le_bytes([disk[0], disk[1]]) > 0 => {
                ArchiveError::SplitVolume("the last volume")
            }
            _ => ArchiveError::Zip(e),
        },
        None => ArchiveError::Broken(
            "the zip has no directory at its end: the file is cut short, or it is one volume of a split archive",
        ),
    }
}

/// The first and the last bytes of a file, for [`zip_failure`].
fn ends_of(path: &Path) -> (Vec<u8>, Vec<u8>) {
    use std::io::{Seek, SeekFrom};
    let mut head = vec![0u8; 4];
    let mut tail = Vec::new();
    if let Ok(mut f) = std::fs::File::open(path) {
        let got = f.read(&mut head).unwrap_or(0);
        head.truncate(got);
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let from = len.saturating_sub(66_000);
        if f.seek(SeekFrom::Start(from)).is_ok() {
            let _ = f.read_to_end(&mut tail);
        }
    } else {
        head.clear();
    }
    (head, tail)
}

/// A 7z that did not open or unpack, in a sentence: the library
/// prints its errors as their debug form
/// (`UnsupportedCompressionMethod("ZSTD")`, `Io(Error { kind:
/// UnexpectedEof, … }, "")`).
#[cfg(not(target_arch = "wasm32"))]
fn seven_z(e: sevenz_rust::Error) -> ArchiveError {
    use sevenz_rust::Error as E;
    let said = match e {
        E::Io(io, _) | E::MaybeBadPassword(io) if cut_short(&io) => {
            return ArchiveError::Broken(
                "the file is cut short: the 7z ends before its header says",
            );
        }
        E::Io(io, what) if what.is_empty() => io.to_string(),
        E::Io(io, what) => format!("{what}: {io}"),
        E::FileOpen(io, what) => format!("{what}: {io}"),
        E::UnsupportedCompressionMethod(method) => {
            // (the library names a method it knows of and prints the
            // id of one it does not: 3.4.1 is PPMd)
            // (a block under a password is no packing: the library
            // names its cipher as a method it does not have)
            if method.to_ascii_lowercase().starts_with("aes") {
                return ArchiveError::SevenZ(
                    "a member is encrypted, and this reader takes no password".to_string(),
                );
            }
            let method = match method.as_str() {
                "[3, 4, 1]" => "PPMd".to_string(),
                named if named.starts_with('[') => format!("a method of the id {named}"),
                named => named.to_ascii_lowercase(),
            };
            format!(
                "a member is packed with {method}, which this reader does not unpack; it unpacks LZMA, LZMA2, zstd and members stored as they are"
            )
        }
        E::PasswordRequired => {
            "the archive is encrypted, and this reader takes no password".to_string()
        }
        E::BadSignature(_) => "the file does not open as a 7z".to_string(),
        E::UnsupportedVersion { major, minor } => {
            format!("a 7z of version {major}.{minor}, which this reader does not read")
        }
        E::ChecksumVerificationFailed | E::NextHeaderCrcMismatch => {
            "a checksum of the archive does not hold: the file is damaged or cut short".to_string()
        }
        E::BadTerminatedStreamsInfo(_)
        | E::BadTerminatedUnpackInfo
        | E::BadTerminatedPackInfo(_)
        | E::BadTerminatedSubStreamsInfo
        | E::BadTerminatedheader(_) => "the archive's header is damaged".to_string(),
        E::ExternalUnsupported => {
            "a 7z that keeps its data in another file is not read".to_string()
        }
        E::MaxMemLimited { max_kb, actaul_kb } => format!(
            "a member needs {actaul_kb} KB of memory to unpack, and the reader allows {max_kb}"
        ),
        E::Other(what) | E::Unsupported(what) => what.into_owned(),
        E::MaybeBadPassword(io) => io.to_string(),
    };
    ArchiveError::SevenZ(said)
}

#[derive(Default)]
struct Node {
    name: String,
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    /// A file entry's index into `contents` (`None`: directory).
    entry: Option<usize>,
    size: Option<i64>,
    compressed: Option<i64>,
    /// A symbolic link's target as the archive stores it (`None`: no
    /// link). A link is a node of its own, with no entry: what it
    /// answers is read off the node it names ([`ArchiveAdapter::through`]).
    link: Option<String>,
    /// The member's time where the archive stores one as a point of
    /// the timeline: seconds and nanoseconds since the epoch.
    modified: Option<(i64, u32)>,
    /// The member's mode as a file system has it, the bits of its
    /// type with its permissions', where the archive stores one.
    mode: Option<u32>,
}

/// What the loaders that read every member at the open (a tar, a 7z,
/// a RAR) hold of the members' content.
#[derive(Default)]
struct Held {
    contents: Vec<Option<String>>,
    records: Vec<Option<(String, usize)>>,
    bins: HashMap<usize, std::sync::Arc<[u8]>>,
    raw: HashMap<usize, Vec<u8>>,
    unread: HashMap<usize, Unread>,
}

impl Held {
    /// A member that is listed and whose content is not read, with
    /// the reason (it is encrypted): its value is null and READING
    /// names it, as a zip's is (the user's ruling of 2026-12-21,
    /// lang's L28). The entry's index.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    fn unread_member(&mut self, why: &str) -> usize {
        let idx = self.contents.len();
        self.contents.push(None);
        self.records.push(None);
        self.unread.insert(idx, Unread::Why(why.to_string()));
        idx
    }

    /// One member's bytes: held as its text where it is one under
    /// the mount's rule, and as its bytes where it is none (an
    /// image, a binary). The entry's index.
    ///
    /// The bytes are kept beside the text where the text does not
    /// give them back: an archive inside the archive opens from its
    /// bytes, and a text under another encoding than UTF-8 is read
    /// again from them by a reading that decodes for itself
    /// ([`ArchiveAdapter::member_octets`]).
    fn member(&mut self, name: &str, buf: Vec<u8>, decoding: &SourceDecoding) -> usize {
        let idx = self.contents.len();
        match decoding.decode(name, &buf) {
            Ok(d) => {
                if archive_member(name) || !d.encoding.eq_ignore_ascii_case("utf-8") {
                    self.raw.insert(idx, buf);
                }
                self.contents.push(Some(d.text));
                self.records.push(Some((d.encoding, d.replaced)));
            }
            Err(_) => {
                // no text under the rule: the member's bytes
                self.bins.insert(idx, std::sync::Arc::from(&buf[..]));
                if archive_member(name) {
                    self.raw.insert(idx, buf);
                }
                self.contents.push(None);
                self.records.push(None);
            }
        }
        idx
    }
}

/// A name the archive stores as bytes beside a member's own (a
/// link's target), under the mount's rule, and with its bad bytes
/// replaced where the rule refuses them.
fn stored_name(decoding: &SourceDecoding, bytes: &[u8]) -> String {
    decoding
        .decode("", bytes)
        .map(|d| d.text)
        .unwrap_or_else(|_| String::from_utf8_lossy(bytes).into_owned())
}

/// Why a zip's member, read when it is asked for, gave no bytes.
#[derive(Clone)]
enum Unread {
    /// It is past the bound on a member read into memory
    /// ([`MAX_ARCHIVE_BYTES`]): the words of the refusal, recorded
    /// wherever the member is read. The run ends on it, and READING
    /// is not its warning.
    Refused(String),
    /// Its content cannot be read, encrypted or packed in a way the
    /// reader does not unpack: the reason, in the words READING
    /// tells it by.
    Why(String),
}

/// A zip member's packing by the name its users know it by, for the
/// methods of the format's list that have one; the method's number
/// in that list for any other.
fn zip_packing(method: zip::CompressionMethod) -> String {
    use zip::CompressionMethod as M;
    let named = [
        (M::SHRINK, "shrink"),
        (M::IMPLODE, "implode"),
        (M::DEFLATE, "deflate"),
        (M::DEFLATE64, "deflate64"),
        (M::PKWARE_IMPLODE, "PKWARE's implode"),
        (M::BZIP2, "bzip2"),
        (M::LZMA, "LZMA"),
        (M::ZSTD_DEPRECATED, "zstd"),
        (M::ZSTD, "zstd"),
        (M::MP3, "MP3"),
        (M::XZ, "xz"),
        (M::JPEG, "JPEG"),
        (M::WAVPACK, "WavPack"),
        (M::PPMD, "PPMd"),
    ];
    if let Some((_, name)) = named.iter().find(|(m, _)| *m == method) {
        return name.to_string();
    }
    #[allow(deprecated)]
    let number = method.to_u16();
    format!("the method {number} of the format's list")
}

/// The packings of a zip's member that this build unpacks, as the
/// close of a sentence: the library's own list for the build, and
/// LZMA, which this reader unpacks itself.
fn zip_unpacks() -> String {
    let mut names: Vec<String> = zip::SUPPORTED_COMPRESSION_METHODS
        .iter()
        .filter(|m| **m != zip::CompressionMethod::Stored)
        .map(|m| zip_packing(*m))
        .collect();
    names.push("LZMA".to_string());
    format!(
        "it unpacks {} and members stored as they are",
        names.join(", ")
    )
}

/// Why a zip's member did not open, in a sentence: the library's own
/// words are of the archive (`unsupported Zip archive: Password
/// required to decrypt file`), where one member of it is the matter
/// and the rest reads. `method` is the member's packing as its entry
/// names it, where the entry could be read: a packing that is not
/// unpacked is told by its name, with the ones that are, as a 7z's
/// is (it was "a method this reader does not unpack", which named
/// none; the documents' session's finding of 2026-12-23 on L94's
/// example).
fn member_not_opened(e: zip::result::ZipError, method: Option<zip::CompressionMethod>) -> String {
    use zip::result::ZipError as E;
    match e {
        E::UnsupportedArchive(what) if what == E::PASSWORD_REQUIRED => {
            "it is encrypted, and this reader takes no password".to_string()
        }
        E::UnsupportedArchive("Compression method not supported") => match method {
            Some(zip::CompressionMethod::AES) => {
                "it is encrypted, and this reader takes no password".to_string()
            }
            Some(method) => format!(
                "it is packed with {}, which this reader does not unpack; {}",
                zip_packing(method),
                zip_unpacks()
            ),
            None => format!(
                "it is packed with a method this reader does not unpack; {}",
                zip_unpacks()
            ),
        },
        // (the library prints "i/o error" and keeps the system's
        // words to itself)
        E::Io(io) => io.to_string(),
        other => other.to_string(),
    }
}

/// Why a zip's member, opened, did not unpack to its end, in a
/// sentence. The LZMA library hands a stream's failure over as the
/// debug print of its own error (`LzmaError("LZ distance 3899735 is
/// beyond output size 0")`, of a member Python's `zipfile` wrote):
/// the words inside are told, and where the print holds an I/O
/// error and no words of the library's, what such a failure is.
fn member_not_unpacked(e: &std::io::Error) -> String {
    let said = e.to_string();
    let words = ["LzmaError(\"", "XzError(\""]
        .iter()
        .find_map(|open| said.strip_prefix(open)?.strip_suffix("\")"));
    // (the reader's check at the end of a member's read: the bytes
    // unpacked and are not what the archive's checksum attests)
    if said == "Invalid checksum" {
        return "its checksum does not hold: the member is damaged".to_string();
    }
    match words {
        Some(words) => format!("its packing could not be undone: {words}"),
        None if said.starts_with("IoError(") || said.starts_with("HeaderTooShort(") => {
            "its packing could not be undone: the packed data ends early or is damaged".to_string()
        }
        None => format!("its packing could not be undone: {said}"),
    }
}

enum Source {
    Zip(RefCell<zip::ZipArchive<std::fs::File>>),
    ZipBytes(RefCell<zip::ZipArchive<std::io::Cursor<Vec<u8>>>>),
    /// Tar contents are read up front (streaming format).
    Tar,
}

/// Whether an extension names an archive this crate opens: zip and
/// jar, tar and its compressed forms, 7z, rar. The one list every
/// front-end and the composed view consult.
pub fn archive_extension(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "zip"
            | "jar"
            | "rar"
            | "tar"
            | "tgz"
            | "gz"
            | "7z"
            | "xz"
            | "txz"
            | "bz2"
            | "tbz2"
            | "zst"
            | "tzst"
            // packings the reader does not unpack, which it says
            | "lz4"
            | "lzma"
            | "tlz"
            | "z"
            | "taz"
    )
}

/// Whether an extension names a document container that is an
/// archive underneath (a zip of parts, a MIME envelope, a CHM):
/// opened as an archive when no reader takes the document itself.
pub fn container_extension(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "docx" | "odt" | "sxw" | "epub" | "mhtml" | "mht" | "chm" | "ofd" | "hwpx"
    )
}

/// How a tar stream is compressed, told by its magic bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Compression {
    None,
    Gzip,
    Xz,
    Bzip2,
    Zstd,
    /// The older `.lzma` stream, which has no mark of its own: told
    /// by the file's name ([`lzma_named`]).
    Lzma,
}

/// Whether a file's extension names the older lzma stream
/// (`t.tar.lzma`, `t.tlz`). Ruled on 2026-12-21, lang's L27, "(b)": a
/// tar under lzma is read, the library being linked already.
fn lzma_named(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("lzma") || e.eq_ignore_ascii_case("tlz"))
}

impl Compression {
    fn of(bytes: &[u8]) -> Compression {
        if bytes.starts_with(&[0x1f, 0x8b]) {
            Compression::Gzip
        } else if bytes.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0x00]) {
            Compression::Xz
        } else if bytes.starts_with(b"BZh") {
            Compression::Bzip2
        } else if bytes.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
            Compression::Zstd
        } else {
            Compression::None
        }
    }
}

/// Whether a member's name says archive (its extension).
fn archive_member(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| archive_extension(ext))
}

/// Whether an extension names a compression that wraps one stream
/// (gzip, xz, bzip2, zstd): the stream is a tar, or one file.
pub fn compression_extension(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        // (lzma with the four: what a few lines over a linked library
        // read, the user's ruling of 2026-12-21 on lang's L27, and
        // lang's reading of it for a file compressed alone)
        "gz" | "xz" | "bz2" | "zst" | "lzma"
    )
}

/// Whether a 512-byte block is a tar header: its checksum field
/// holds the sum of its bytes (the field read as spaces), which no
/// text and no other format meets by accident. With `empty`, a block
/// of zeros counts too: an archive of no members begins with one.
fn tar_block(block: &[u8], empty: bool) -> bool {
    if block.len() < 512 {
        return false;
    }
    let block = &block[..512];
    if block.iter().all(|b| *b == 0) {
        return empty;
    }
    let field: String = block[148..156]
        .iter()
        .map(|b| *b as char)
        .filter(|c| c.is_ascii_digit())
        .collect();
    let Ok(declared) = u32::from_str_radix(&field, 8) else {
        return false;
    };
    let sum = |signed: bool| -> i64 {
        block
            .iter()
            .enumerate()
            .map(|(i, b)| match (148..156).contains(&i) {
                true => 32,
                false if signed => *b as i8 as i64,
                false => *b as i64,
            })
            .sum()
    };
    // some old writers summed the bytes as signed
    declared as i64 == sum(false) || declared as i64 == sum(true)
}

/// Whether the first bytes of a file say archive: the magic of a
/// zip, a gzip, xz, bzip2 or zstd stream, a 7z, a RAR, a CHM, or a
/// tar header in the first block. What a front-end asks of a file
/// whose name says nothing (`backup.dat`).
pub fn sniff(head: &[u8]) -> bool {
    head.starts_with(b"PK")
        || head.starts_with(&[0x1f, 0x8b])
        || head.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0x00])
        // "BZh", the level, then the first block's magic: three
        // letters alone could open a text
        || (head.len() >= 10
            && head.starts_with(b"BZh")
            && head[3].is_ascii_digit()
            && head[4..10] == [0x31, 0x41, 0x59, 0x26, 0x53, 0x59])
        || head.starts_with(&[0x28, 0xB5, 0x2F, 0xFD])
        || head.starts_with(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C])
        || head.starts_with(b"Rar!\x1a\x07")
        || head.starts_with(b"ITSF")
        || tar_block(head, false)
}

/// The stream a compression wraps, decoded. The xz decoder holds
/// its whole output in memory and is bounded by `limit` before it
/// starts (the stream's index declares its size); the others
/// stream.
fn decoder<'a, R: Read + 'a>(
    mut f: R,
    compression: Compression,
    limit: u64,
) -> Result<Box<dyn Read + 'a>, ArchiveError> {
    Ok(match compression {
        Compression::None => Box::new(f),
        Compression::Gzip => Box::new(flate2::read::GzDecoder::new(f)),
        Compression::Bzip2 => Box::new(bzip2::read::BzDecoder::new(f)),
        Compression::Zstd => Box::new(
            ruzstd::decoding::StreamingDecoder::new(f)
                .map_err(|e| std::io::Error::other(e.to_string()))?,
        ),
        // lzma-rs decodes a whole stream at once and holds it
        // in memory before writing a byte, so the bound is
        // checked first against what the stream declares: the
        // xz index at the end of the file records every
        // block's uncompressed size. A stream declaring more
        // than the bound (or whose compressed form alone
        // exceeds it) is refused before any decoding; the sink
        // still stops at the bound should a stream lie.
        Compression::Xz => {
            let mut compressed = Vec::new();
            (&mut f).take(limit + 1).read_to_end(&mut compressed)?;
            let declared = xz_uncompressed_size(&compressed);
            // A stream with no index at its end declares nothing:
            // it is cut short. (It was refused in the words of the
            // bound, "the members read so far exceed 1073741824
            // bytes decompressed", for a file of a few bytes.)
            if compressed.len() as u64 <= limit && declared.is_none() {
                return Err(ArchiveError::Broken(
                    "the file is cut short: the xz stream has no index at its end",
                ));
            }
            if compressed.len() as u64 > limit || declared.is_none_or(|d| d > limit) {
                return Err(ArchiveError::TooLarge {
                    name: "(xz stream)".into(),
                    limit,
                });
            }
            let mut input = std::io::Cursor::new(compressed);
            let mut out = Capped {
                buf: Vec::new(),
                limit,
                over: false,
            };
            match lzma_rs::xz_decompress(&mut input, &mut out) {
                Ok(()) => {}
                Err(_) if out.over => {
                    return Err(ArchiveError::TooLarge {
                        name: "(xz stream)".into(),
                        limit,
                    });
                }
                Err(e) => return Err(std::io::Error::other(e.to_string()).into()),
            }
            Box::new(std::io::Cursor::new(out.buf))
        }
        // The older lzma stream is decoded whole as an xz stream is.
        // Its header declares the size where the writer knew it
        // (bytes 5 to 12, all ones where it did not), and the sink
        // stops at the bound whatever is declared.
        Compression::Lzma => {
            let mut compressed = Vec::new();
            (&mut f).take(limit + 1).read_to_end(&mut compressed)?;
            let declared = compressed
                .get(5..13)
                .map(|b| u64::from_le_bytes(b.try_into().expect("eight bytes")))
                .filter(|d| *d != u64::MAX);
            let too_large = || ArchiveError::TooLarge {
                name: "(lzma stream)".into(),
                limit,
            };
            if compressed.len() as u64 > limit || declared.is_some_and(|d| d > limit) {
                return Err(too_large());
            }
            let mut input = std::io::Cursor::new(compressed);
            let mut out = Capped {
                buf: Vec::new(),
                limit,
                over: false,
            };
            match lzma_rs::lzma_decompress(&mut input, &mut out) {
                Ok(()) => {}
                Err(_) if out.over => return Err(too_large()),
                Err(e) => return Err(std::io::Error::other(e.to_string()).into()),
            }
            Box::new(std::io::Cursor::new(out.buf))
        }
    })
}

/// A compressed file that holds one file and no tar
/// (`notes.json.gz`): its decompressed bytes written to `out`, and
/// `true`. `false`, with nothing written, for a file that is not
/// compressed or that holds a tar: an archive, left to
/// [`ArchiveAdapter::open`]. Past `limit` bytes decompressed the
/// file is refused. (An xz stream is decoded in memory, so it is
/// held to [`MAX_ARCHIVE_BYTES`] whatever `limit` allows.)
pub fn decompress_lone(path: &Path, out: &mut dyn Write, limit: u64) -> Result<bool, ArchiveError> {
    let mut f = std::fs::File::open(path)?;
    let mut magic = [0u8; 6];
    let n = f.read(&mut magic)?;
    let compression = match Compression::of(&magic[..n]) {
        Compression::None if lzma_named(path) => Compression::Lzma,
        told => told,
    };
    if compression == Compression::None {
        return Ok(false);
    }
    drop(f);
    // (a stream that ends before its packing's end is told as a file
    // cut short, in the words a tar under the packing has: a bzip2
    // stream cut inside its one block failed here, before the tar
    // was known, in the library's "decompression not finished but
    // EOF reached")
    lone_unpacked(path, compression, out, limit).map_err(|e| match e {
        ArchiveError::Io(io) if cut_short(&io) => {
            ArchiveError::Broken(cut_short_words(compression))
        }
        other => other,
    })
}

fn lone_unpacked(
    path: &Path,
    compression: Compression,
    out: &mut dyn Write,
    limit: u64,
) -> Result<bool, ArchiveError> {
    let f = std::fs::File::open(path)?;
    let bound = match compression {
        Compression::Xz | Compression::Lzma => limit.min(MAX_ARCHIVE_BYTES),
        _ => limit,
    };
    let mut reader = decoder(f, compression, bound)?;
    let mut head = Vec::with_capacity(512);
    (&mut reader).take(512).read_to_end(&mut head)?;
    if tar_block(&head, true) {
        return Ok(false);
    }
    let too_large = || ArchiveError::TooLarge {
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        limit,
    };
    if head.len() as u64 > limit {
        return Err(too_large());
    }
    out.write_all(&head)?;
    let left = limit - head.len() as u64;
    let copied = std::io::copy(&mut (&mut reader).take(left.saturating_add(1)), out)?;
    if copied > left {
        return Err(too_large());
    }
    Ok(true)
}

/// `r` read to its end into memory, `room` bytes at most: `None`
/// where it holds more. The bound is on what is READ and never on
/// what a header declares: a zip member's header may declare ten
/// bytes over fifty mebibytes of data, and a sparse member of a tar
/// a few blocks that read as a terabyte of zeros. Every member read
/// into memory is read here. (The bound stood on the declared size
/// alone: the review of 2026-12-17, adapters B4.)
fn read_bounded(r: &mut dyn Read, room: u64) -> std::io::Result<Option<Vec<u8>>> {
    let mut buf = Vec::new();
    r.take(room.saturating_add(1)).read_to_end(&mut buf)?;
    Ok((buf.len() as u64 <= room).then_some(buf))
}

/// How much a tar or 7z archive may decompress into memory at
/// open, and how large a zip member read on demand may be: 1 GiB.
/// Past it the open (or the read) is refused rather than the
/// process exhausted — a decompression bomb is a few hundred
/// kilobytes on disk.
pub const MAX_ARCHIVE_BYTES: u64 = 1 << 30;

/// What an archive holds, from its member table alone: a zip's
/// central directory (members and their uncompressed sizes, exact,
/// the members untouched); a tar's headers, walked through the
/// stream (a compressed tar is inflated on the way, nothing kept;
/// an xz tar's index declares the size without a walk); a 7z, chm
/// or rar file's size only (its table needs the library's open).
/// Nothing is extracted. `None` when the file cannot be read.
/// The walk stops at the first member past `cap` (or past
/// [`MEMBER_BUDGET`]) and reports a lower bound.
pub fn catalog(path: &Path, cap: quarb::Cap) -> Option<quarb::Catalog> {
    catalog_at(path, &[], cap)
}

/// [`catalog_at`] for a plan's ask: the path, the cap, and the
/// filters a member table applies before counting — `::size`
/// comparisons against the uncompressed size, `<file>` / `<dir>`.
pub fn catalog_for(path: &Path, ask: &quarb::Ask<'_>) -> Option<quarb::Catalog> {
    let sieve = Sieve::of(ask);
    let mut c = catalog_with(path, ask.scope, ask.cap, &sieve)?;
    c.applied = sieve.applied.clone();
    c.traits_applied = sieve.traits_applied;
    Some(c)
}

/// [`catalog_at`] counting through a caller's sieve (quarb-open
/// shares one sieve between a directory listing and an archive).
pub fn catalog_sieved(
    path: &Path,
    scope: &[&str],
    cap: quarb::Cap,
    sieve: &Sieve<'_>,
) -> Option<quarb::Catalog> {
    catalog_with(path, scope, cap, sieve)
}

/// The filters a listing applies while counting: which of the
/// asked conjuncts it takes (`::size`), and the entry kinds the
/// traits keep.
pub struct Sieve<'a> {
    pub sizes: Vec<(quarb::Cmp, &'a Value)>,
    pub applied: Vec<bool>,
    pub files: bool,
    pub dirs: bool,
    pub traits_applied: bool,
}

impl<'a> Sieve<'a> {
    pub fn none() -> Sieve<'static> {
        Sieve {
            sizes: Vec::new(),
            applied: Vec::new(),
            files: true,
            dirs: true,
            traits_applied: false,
        }
    }

    pub fn of(ask: &quarb::Ask<'a>) -> Sieve<'a> {
        let mut s = Sieve::none();
        for c in ask.conjuncts {
            match c {
                quarb::Conjunct::Compare("size", cmp, v) => {
                    s.sizes.push((*cmp, v));
                    s.applied.push(true);
                }
                _ => s.applied.push(false),
            }
        }
        s.traits_applied = !ask.traits.is_empty();
        for t in ask.traits {
            match *t {
                "file" => s.dirs = false,
                "dir" => s.files = false,
                _ => s.traits_applied = false,
            }
        }
        s
    }

    /// Whether a symbolic link passes: it is neither a file nor a
    /// directory, and its size is the size of what it names, which a
    /// listing does not follow. So it is counted where no kind is
    /// asked for and no size compared.
    pub fn keeps_link(&self) -> bool {
        self.files && self.dirs && self.sizes.is_empty()
    }

    /// Whether an entry of `size` bytes (a file) or a directory
    /// passes.
    pub fn keeps(&self, is_file: bool, size: u64) -> bool {
        if is_file && !self.files || !is_file && !self.dirs {
            return false;
        }
        let v = Value::bytes(size as i64);
        self.sizes.iter().all(|(cmp, lit)| cmp.holds(&v, lit))
    }
}

/// How a member's path stands to the literal `scope` the plan
/// records: the member itself, one under it, or elsewhere.
#[derive(PartialEq, Eq, Clone, Copy)]
enum Placing {
    Itself,
    Under,
    Elsewhere,
}

fn placing(member: &str, scope: &[&str]) -> Placing {
    let member = member.trim_start_matches("./").trim_end_matches('/');
    let mut parts = member.split('/').filter(|p| !p.is_empty());
    for want in scope {
        match parts.next() {
            Some(p) if p == *want => {}
            _ => return Placing::Elsewhere,
        }
    }
    if parts.next().is_some() {
        Placing::Under
    } else {
        Placing::Itself
    }
}

/// [`catalog`] narrowed to the literal path `scope` names inside
/// the archive: a member (its size, exact) or the members under a
/// directory. `None` when nothing in the archive answers to the path,
/// and for the formats whose table is not walked (xz, 7z, chm,
/// rar) at any path but the root.
pub fn catalog_at(path: &Path, scope: &[&str], cap: quarb::Cap) -> Option<quarb::Catalog> {
    catalog_with(path, scope, cap, &Sieve::none())
}

fn catalog_with(
    path: &Path,
    scope: &[&str],
    cap: quarb::Cap,
    sieve: &Sieve<'_>,
) -> Option<quarb::Catalog> {
    use quarb::{Catalog, Confidence, Latency};
    let file_size = std::fs::metadata(path).ok()?.len();
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 6];
    let n = f.read(&mut head).ok()?;
    let head = &head[..n];
    let members = |count: u64, bytes: u64, cut: bool| {
        Catalog::plain(
            if cut {
                (count, u64::MAX)
            } else {
                (count, count)
            },
            Some(if cut {
                (bytes, u64::MAX)
            } else {
                (bytes, bytes)
            }),
            Latency::Local,
            if cut {
                Confidence::Bound
            } else {
                Confidence::Exact
            },
        )
    };
    // One member named by the path: a document whose node count is
    // the reading's to say, its bytes exact.
    let member = |size: u64| {
        Catalog::plain(
            (1, u64::MAX),
            Some((size, size)),
            Latency::Local,
            Confidence::Bound,
        )
    };
    let stop = |count: u64, bytes: u64| count >= MEMBER_BUDGET || cap.past(count, bytes);
    if head.starts_with(b"PK") {
        let f = std::fs::File::open(path).ok()?;
        let mut zip = zip::ZipArchive::new(f).ok()?;
        let (mut count, mut bytes, mut cut, mut seen) = (0u64, 0u64, false, false);
        for i in 0..zip.len() {
            let Ok(e) = zip.by_index_raw(i) else {
                continue;
            };
            match placing(e.name(), scope) {
                Placing::Elsewhere => continue,
                Placing::Itself if !e.is_dir() => return Some(member(e.size())),
                Placing::Itself => seen = true,
                Placing::Under if e.is_dir() => {
                    seen = true;
                    if sieve.keeps(false, 0) {
                        count += 1;
                    }
                }
                Placing::Under if e.is_symlink() => {
                    seen = true;
                    if sieve.keeps_link() {
                        count += 1;
                    }
                }
                Placing::Under => {
                    seen = true;
                    if !sieve.keeps(true, e.size()) {
                        continue;
                    }
                    count += 1;
                    bytes += e.size();
                    if stop(count, bytes) {
                        cut = true;
                        break;
                    }
                }
            }
        }
        return seen.then(|| members(count, bytes, cut));
    }
    let compression = if head.starts_with(&[0x1f, 0x8b]) {
        Some(Compression::Gzip)
    } else if head.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0x00]) {
        Some(Compression::Xz)
    } else if head.starts_with(b"BZh") {
        Some(Compression::Bzip2)
    } else if head.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        Some(Compression::Zstd)
    } else if path.extension().and_then(|e| e.to_str()) == Some("tar") {
        Some(Compression::None)
    } else {
        None
    };
    let Some(compression) = compression else {
        return scope.is_empty().then(|| {
            Catalog::plain(
                (0, u64::MAX),
                Some((0, file_size)),
                Latency::Local,
                Confidence::Guess,
            )
        });
    };
    let f = std::fs::File::open(path).ok()?;
    let reader: Box<dyn Read> = match compression {
        Compression::None => Box::new(f),
        Compression::Gzip => Box::new(flate2::read::GzDecoder::new(f)),
        Compression::Bzip2 => Box::new(bzip2::read::BzDecoder::new(f)),
        Compression::Zstd => Box::new(ruzstd::decoding::StreamingDecoder::new(f).ok()?),
        // (never told here: this walk goes by a stream's own mark)
        Compression::Lzma => return None,
        Compression::Xz => {
            if !scope.is_empty() {
                return None;
            }
            let mut f = f;
            let mut compressed = Vec::new();
            f.read_to_end(&mut compressed).ok()?;
            let declared = xz_uncompressed_size(&compressed)?;
            return Some(Catalog::plain(
                (0, u64::MAX),
                Some((0, declared)),
                Latency::Local,
                Confidence::Bound,
            ));
        }
    };
    let mut ar = tar::Archive::new(reader);
    let (mut count, mut bytes, mut cut, mut seen) = (0u64, 0u64, false, false);
    for entry in ar.entries().ok()? {
        let e = entry.ok()?;
        let name = e.path().ok()?.to_string_lossy().into_owned();
        // (a hard-linked name is a file, of a size its header does not
        // say, and a symbolic link a node that is neither kind)
        let kind = e.header().entry_type();
        let is_file = kind.is_file() || kind.is_hard_link();
        match placing(&name, scope) {
            Placing::Elsewhere => continue,
            Placing::Itself if is_file => return Some(member(e.header().size().unwrap_or(0))),
            Placing::Itself => seen = true,
            Placing::Under if !is_file => {
                seen = true;
                if kind.is_dir() && sieve.keeps(false, 0) || kind.is_symlink() && sieve.keeps_link()
                {
                    count += 1;
                }
            }
            Placing::Under => {
                seen = true;
                let size = e.header().size().unwrap_or(0);
                if !sieve.keeps(true, size) {
                    continue;
                }
                count += 1;
                bytes += size;
                if stop(count, bytes) {
                    cut = true;
                    break;
                }
            }
        }
    }
    seen.then(|| members(count, bytes, cut))
}

/// Members a catalog walk counts before it stops: past this many
/// the count is a lower bound.
pub const MEMBER_BUDGET: u64 = 200_000;

/// The total uncompressed size an xz file declares: the sum over
/// its streams (concatenated streams are read from the end, each
/// footer naming its index, each index its blocks' sizes). `None`
/// when the container is not well-formed xz — then nothing is
/// known, and the caller refuses.
fn xz_uncompressed_size(bytes: &[u8]) -> Option<u64> {
    fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
        let mut v: u64 = 0;
        for i in 0..9 {
            let byte = *b.get(*at)?;
            *at += 1;
            v |= u64::from(byte & 0x7f) << (7 * i);
            if byte & 0x80 == 0 {
                return Some(v);
            }
        }
        None
    }
    let mut end = bytes.len();
    let mut total: u64 = 0;
    let mut streams = 0;
    while end >= 12 {
        // Stream padding: four-byte groups of zeros between streams.
        if bytes[end - 4..end] == [0, 0, 0, 0] {
            end -= 4;
            continue;
        }
        let footer = &bytes[end - 12..end];
        if &footer[10..12] != b"YZ" {
            break;
        }
        let backward = u32::from_le_bytes([footer[4], footer[5], footer[6], footer[7]]);
        let index_size = (u64::from(backward) + 1) * 4;
        let index_start = (end as u64 - 12).checked_sub(index_size)? as usize;
        let index = &bytes[index_start..end - 12];
        if index.first() != Some(&0) {
            return None;
        }
        let mut at = 1;
        let records = varint(index, &mut at)?;
        let mut blocks: u64 = 0;
        for _ in 0..records {
            let unpadded = varint(index, &mut at)?;
            let uncompressed = varint(index, &mut at)?;
            blocks = blocks.checked_add(unpadded.div_ceil(4) * 4)?;
            total = total.checked_add(uncompressed)?;
        }
        // Before the blocks: the 12-byte stream header.
        end = (index_start as u64).checked_sub(blocks)?.checked_sub(12)? as usize;
        streams += 1;
    }
    (streams > 0).then_some(total)
}

/// A write sink that refuses past `limit` (the xz stream, which
/// lzma-rs decodes whole).
struct Capped {
    buf: Vec<u8>,
    limit: u64,
    over: bool,
}

impl Write for Capped {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if (self.buf.len() as u64).saturating_add(data.len() as u64) > self.limit {
            self.over = true;
            return Err(std::io::Error::other(
                "decompressed stream exceeds the bound",
            ));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// An archive file, exposed as an arbor.
pub struct ArchiveAdapter {
    nodes: Vec<Node>,
    /// Lazily-filled entry contents (zip); prefilled for tar.
    contents: RefCell<Vec<Option<String>>>,
    /// Entry index → name (decoded under the mount's rule).
    zip_names: Vec<String>,
    /// Entry index → position in the zip's central directory.
    zip_indices: Vec<usize>,
    source: Source,
    /// The mount's rule at the source boundary; every member read
    /// as text decodes under it, and the member answers
    /// `:::encoding` / `:::replaced`.
    decoding: SourceDecoding,
    /// Per entry: the decoding record, once read.
    records: RefCell<Vec<Option<(String, usize)>>>,
    /// The bytes of the members a tar holds that are archives
    /// themselves (by their names): what a nested archive opens
    /// from. A zip reads a member's bytes on demand and keeps none.
    raw: HashMap<usize, Vec<u8>>,
    /// The members that are no text under the mount's rule (an
    /// image, a font, a binary), each as the bytes value its `::`
    /// answers (spec: Bytes). The loaders that read every member at
    /// the open fill it there; a zip fills it as members are read.
    bins: RefCell<HashMap<usize, std::sync::Arc<[u8]>>>,
    /// The members of a zip that were asked for and gave no bytes,
    /// each with why: a member that failed once is not opened and
    /// unpacked again for the next read of it.
    unread: RefCell<HashMap<usize, Unread>>,
    /// The ordinals of the siblings whose names repeat, as the
    /// node's path writes them, listed once a parent however many
    /// of its children are printed ([`quarb::SiblingOrdinals`]).
    ordinals: quarb::SiblingOrdinals,
}

impl ArchiveAdapter {
    /// Open a `.zip`-family or `.tar[.gz]` archive (format by
    /// magic bytes: `PK`, gzip, else tar by extension).
    pub fn open(path: &Path) -> Result<Self, ArchiveError> {
        Self::open_with_decoding(path, SourceDecoding::default())
    }

    /// [`open`](Self::open) under a mount's source-boundary rule
    /// (`?encoding=` and the host's declaration reporter).
    pub fn open_with_decoding(path: &Path, decoding: SourceDecoding) -> Result<Self, ArchiveError> {
        Self::open_bounded(path, decoding, MAX_ARCHIVE_BYTES)
    }

    /// [`open_with_decoding`](Self::open_with_decoding) with the
    /// bound on what a tar or 7z archive may decompress into
    /// memory ([`MAX_ARCHIVE_BYTES`] by default): past it the open
    /// is refused, naming the member it stopped at.
    pub fn open_bounded(
        path: &Path,
        decoding: SourceDecoding,
        limit: u64,
    ) -> Result<Self, ArchiveError> {
        let mut f = std::fs::File::open(path)?;
        let mut magic = [0u8; 2];
        let n = f.read(&mut magic)?;
        drop(f);
        if n == 2 && magic == *b"PK" {
            return Self::open_zip(path, decoding);
        }
        if n == 2 && magic == [0x1f, 0x8b] {
            return Self::open_tar(path, Compression::Gzip, decoding, limit);
        }
        // The longer magics: xz, bzip2, zstd, 7z.
        let mut head = [0u8; 6];
        let mut f = std::fs::File::open(path)?;
        let n = f.read(&mut head)?;
        drop(f);
        let head = &head[..n];
        if head.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0x00]) {
            return Self::open_tar(path, Compression::Xz, decoding, limit);
        }
        if head.starts_with(b"BZh") {
            return Self::open_tar(path, Compression::Bzip2, decoding, limit);
        }
        if head.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
            return Self::open_tar(path, Compression::Zstd, decoding, limit);
        }
        if head.starts_with(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C]) {
            return Self::open_7z(path, decoding, limit);
        }
        if head.starts_with(b"ITSF") {
            return Self::open_chm(path, decoding, limit);
        }
        if head.starts_with(b"Rar!\x1a") {
            return Self::open_rar(path, decoding, limit);
        }
        // A plain tar: by its name, in any case (`P.TAR`), or by its
        // first block under any name.
        let named_tar = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("tar"));
        let mut block = [0u8; 512];
        let mut f = std::fs::File::open(path)?;
        let mut got = 0;
        while got < block.len() {
            match f.read(&mut block[got..])? {
                0 => break,
                k => got += k,
            }
        }
        drop(f);
        if named_tar || tar_block(&block[..got], false) {
            return Self::open_tar(path, Compression::None, decoding, limit);
        }
        // A MIME envelope: by its extension, or by the header
        // lines a browser's web archive opens with.
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        if matches!(ext.as_deref(), Some("mhtml" | "mht")) || looks_like_mime(path)? {
            return Self::open_mhtml(path, decoding, limit);
        }
        // A packing the reader does not unpack: by its first bytes
        // (an lz4 frame, a `compress` file), or by its name.
        let head = &block[..got];
        let packing = if head.starts_with(&[0x04, 0x22, 0x4D, 0x18]) {
            Some("lz4")
        } else if head.starts_with(&[0x1F, 0x9D]) {
            Some("compress (.Z)")
        } else {
            match ext.as_deref() {
                Some("lz4") => Some("lz4"),
                Some("z" | "taz") => Some("compress (.Z)"),
                _ => None,
            }
        };
        // A tar under the older lzma: by its name, the stream having
        // no mark.
        if packing.is_none() && lzma_named(path) {
            return Self::open_tar(path, Compression::Lzma, decoding, limit);
        }
        if let Some(packing) = packing {
            return Err(ArchiveError::Packing(packing));
        }
        Err(ArchiveError::Format)
    }

    /// An MHTML web archive: the parts of the `multipart/related`
    /// envelope as members, each named by its `Content-Location`
    /// (scheme dropped, so `https://example.org/a/b.html` is the
    /// member `example.org/a/b.html`; a text/html part with no
    /// extension gets `.html`), else its `Content-ID`, else its
    /// ordinal. A part's charset parameter is its declaration at
    /// the source boundary; its transfer encoding (base64,
    /// quoted-printable, 7bit/8bit/binary) is undone first. A
    /// single-part file is one member.
    fn open_mhtml(path: &Path, decoding: SourceDecoding, limit: u64) -> Result<Self, ArchiveError> {
        // the envelope is read whole and its parts are no larger
        // than it: the bound is on the file
        if std::fs::metadata(path)?.len() > limit {
            return Err(ArchiveError::TooLarge {
                name: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                limit,
            });
        }
        let bytes = std::fs::read(path)?;
        let parts = mime::parts(&bytes);
        if parts.is_empty() {
            return Err(ArchiveError::Format);
        }
        let mut b = TreeBuilder::new();
        let mut contents = Vec::new();
        let mut bins: HashMap<usize, std::sync::Arc<[u8]>> = HashMap::new();
        let mut records = Vec::new();
        for (k, part) in parts.into_iter().enumerate() {
            let name = part.member_name(k);
            let idx = contents.len();
            let size = part.body.len() as i64;
            let charset = part.charset.clone();
            let declared = decoding.declared;
            let decoded = quarb::source::decode(&part.body, decoding.explicit.as_deref(), |bb| {
                charset
                    .clone()
                    .or_else(|| declared.and_then(|f| f(&name, bb)))
            });
            match decoded {
                Ok(d) => {
                    contents.push(Some(d.text));
                    records.push(Some((d.encoding, d.replaced)));
                }
                Err(_) => {
                    // no text under the rule: the member's bytes
                    bins.insert(idx, std::sync::Arc::from(&part.body[..]));
                    contents.push(None);
                    records.push(None);
                }
            }
            b.file(&name, idx, Some(size), None);
        }
        Ok(ArchiveAdapter {
            ordinals: Default::default(),
            nodes: b.nodes,
            contents: RefCell::new(contents),
            zip_names: Vec::new(),
            zip_indices: Vec::new(),
            source: Source::Tar,
            decoding,
            records: RefCell::new(records),
            raw: HashMap::new(),
            bins: RefCell::new(bins),
            unread: RefCell::default(),
        })
    }

    /// A CHM help file: every normal entry (not the `#`/`$` system
    /// records, not the internal metadata) as a member under its
    /// path, read up front through `libchm`. A page's own
    /// declaration (`<meta charset>`, the host's reporter) wins;
    /// a page without one decodes under the code page of the
    /// `#SYSTEM` record's locale, the format's own declaration of
    /// its text's encoding.
    fn open_chm(path: &Path, decoding: SourceDecoding, limit: u64) -> Result<Self, ArchiveError> {
        let mut chm = libchm::ChmFile::open(path).map_err(|e| ArchiveError::Chm(e.to_string()))?;
        let mut total: u64 = 0;
        let locale_label = chm
            .read_path("/#SYSTEM")
            .ok()
            .and_then(|b| chm_system_lcid(&b))
            .map(code_page_for_lcid);
        let entries = chm
            .entries(libchm::EntrySel::NORMAL | libchm::EntrySel::FILES | libchm::EntrySel::DIRS)
            .map_err(|e| ArchiveError::Chm(e.to_string()))?;
        let mut b = TreeBuilder::new();
        let mut contents = Vec::new();
        let mut bins: HashMap<usize, std::sync::Arc<[u8]>> = HashMap::new();
        let mut records = Vec::new();
        for entry in entries {
            let name = entry.path.trim_start_matches('/').to_string();
            if entry.kind == libchm::EntryKind::Dir {
                b.dir(&name);
                continue;
            }
            // the pages are held in memory: the same bound as a tar's
            total = total.saturating_add(entry.length);
            if total > limit {
                return Err(ArchiveError::TooLarge { name, limit });
            }
            let buf = chm
                .read(&entry)
                .map_err(|e| ArchiveError::Chm(e.to_string()))?;
            let idx = contents.len();
            let declared = decoding.declared;
            let fallback = locale_label.clone();
            let decoded = quarb::source::decode(&buf, decoding.explicit.as_deref(), |bb| {
                declared
                    .and_then(|f| f(&name, bb))
                    .or_else(|| fallback.clone())
            });
            match decoded {
                Ok(d) => {
                    contents.push(Some(d.text));
                    records.push(Some((d.encoding, d.replaced)));
                }
                Err(_) => {
                    // no text under the rule: the member's bytes
                    bins.insert(idx, std::sync::Arc::from(&buf[..]));
                    contents.push(None);
                    records.push(None);
                }
            }
            b.file(&name, idx, Some(entry.length as i64), None);
        }
        Ok(ArchiveAdapter {
            ordinals: Default::default(),
            nodes: b.nodes,
            contents: RefCell::new(contents),
            zip_names: Vec::new(),
            zip_indices: Vec::new(),
            source: Source::Tar,
            decoding,
            records: RefCell::new(records),
            raw: HashMap::new(),
            bins: RefCell::new(bins),
            unread: RefCell::default(),
        })
    }

    /// A RAR archive through the `unrar` library: every file entry
    /// read up front (the format is solid as often as not), under
    /// the mount's rule like tar's.
    #[cfg(feature = "rar")]
    fn open_rar(path: &Path, decoding: SourceDecoding, limit: u64) -> Result<Self, ArchiveError> {
        // The library's own sentence for an archive under a password
        // says none was "specified", and no option takes one.
        let rar = |e: unrar::error::UnrarError| {
            let said = e.to_string();
            ArchiveError::Rar(if said.contains("Password") {
                "the archive is encrypted, and this reader takes no password".to_string()
            } else {
                said
            })
        };
        let mut archive = unrar::Archive::new(path)
            .open_for_processing()
            .map_err(rar)?;
        let mut total: u64 = 0;
        let mut b = TreeBuilder::new();
        let mut held = Held::default();
        loop {
            let Some(at_file) = archive.read_header().map_err(rar)? else {
                break;
            };
            let header = at_file.entry();
            // A later volume of an archive in volumes, mounted alone:
            // its first member goes on from the volume before it. (It
            // was told as "File CRC error", of a file that is whole.)
            if header.is_split_before() {
                return Err(ArchiveError::Rar(
                    "the file is a later volume of an archive in volumes: mount the first volume"
                        .to_string(),
                ));
            }
            // A member under a password is listed from its header and
            // not read: its value is null, READING names it, and the
            // members beside it are read (the user's ruling of
            // 2026-12-21, lang's L28). The library ends the archive
            // at the read that fails, so the whole mount was refused.
            if !header.is_directory() && header.is_encrypted() {
                let name = header.filename.to_string_lossy().replace('\\', "/");
                let size = header.unpacked_size as i64;
                let idx = held.unread_member("it is encrypted, and this reader takes no password");
                b.file(&name, idx, Some(size), None);
                archive = at_file.skip().map_err(rar)?;
                continue;
            }
            let name = header.filename.to_string_lossy().replace('\\', "/");
            if header.is_directory() {
                b.dir(&name);
                archive = at_file.skip().map_err(rar)?;
                continue;
            }
            let size = header.unpacked_size as i64;
            // the members are held in memory: the same bound as a
            // tar's, checked on what the header declares before the
            // member is read
            total = total.saturating_add(header.unpacked_size);
            if total > limit {
                return Err(ArchiveError::TooLarge { name, limit });
            }
            let (buf, next) = at_file.read().map_err(rar)?;
            archive = next;
            // (the bytes of an archive inside this one are kept: it
            // stayed closed, where one inside a zip or a tar opened)
            let idx = held.member(&name, buf, &decoding);
            b.file(&name, idx, Some(size), None);
        }
        Ok(ArchiveAdapter {
            ordinals: Default::default(),
            nodes: b.nodes,
            contents: RefCell::new(held.contents),
            zip_names: Vec::new(),
            zip_indices: Vec::new(),
            source: Source::Tar,
            decoding,
            records: RefCell::new(held.records),
            raw: held.raw,
            bins: RefCell::new(held.bins),
            unread: RefCell::new(held.unread),
        })
    }

    #[cfg(not(feature = "rar"))]
    fn open_rar(
        _path: &Path,
        _decoding: SourceDecoding,
        _limit: u64,
    ) -> Result<Self, ArchiveError> {
        Err(ArchiveError::RarUnavailable)
    }

    /// A 7z archive in the browser build: refused, the reader is
    /// native-only.
    #[cfg(target_arch = "wasm32")]
    fn open_7z(_path: &Path, _decoding: SourceDecoding, _limit: u64) -> Result<Self, ArchiveError> {
        Err(ArchiveError::SevenZ(
            "the 7z reader is not part of the browser build".into(),
        ))
    }

    /// A 7z archive: its entries read up front (the format is
    /// solid by default, so members come in one stream), under the
    /// mount's rule like tar's.
    ///
    /// Read a block at a time, as the library's own walk of the
    /// whole archive does. A block under a password is not read: its
    /// members are listed from the headers, their values null, and
    /// READING names each (the user's ruling of 2026-12-21, lang's
    /// L28), and the other blocks are read. The whole mount was
    /// refused at the first such block. A solid archive is one
    /// block, so there it is every member or none. An archive whose
    /// headers are under the password lists nothing and stays
    /// refused, and so does a block under a packing the reader
    /// lacks, by name, until that is ruled (lang's L94).
    #[cfg(not(target_arch = "wasm32"))]
    fn open_7z(path: &Path, decoding: SourceDecoding, limit: u64) -> Result<Self, ArchiveError> {
        let source = std::fs::File::open(path)?;
        let len = source.metadata()?.len();
        Self::read_7z(source, len, decoding, limit)
    }

    /// A 7z read from any source that reads and seeks: a file, and
    /// the bytes of a member of another archive
    /// ([`from_bytes_with_decoding`](Self::from_bytes_with_decoding)).
    #[cfg(not(target_arch = "wasm32"))]
    fn read_7z<R: Read + std::io::Seek>(
        mut source: R,
        len: u64,
        decoding: SourceDecoding,
        limit: u64,
    ) -> Result<Self, ArchiveError> {
        use sevenz_rust::Error as E;
        // (headers under the password: no member is known, and the
        // library names the cipher as a method it does not have)
        let archive = sevenz_rust::Archive::read(&mut source, len, &[]).map_err(|e| match e {
            E::UnsupportedCompressionMethod(method)
                if method.to_ascii_lowercase().starts_with("aes") =>
            {
                seven_z(E::PasswordRequired)
            }
            other => seven_z(other),
        })?;
        let mut load = SevenZLoad {
            b: TreeBuilder::new(),
            held: Held::default(),
            total: 0,
            too_large: None,
            decoding: &decoding,
            limit,
        };
        for block in 0..archive.folders.len() {
            let first = archive.stream_map.folder_first_file_index[block];
            let count = archive.folders[block].num_unpack_sub_streams;
            let mut read = 0;
            let done = sevenz_rust::BlockDecoder::new(block, &archive, &[], &mut source)
                .for_each_entries(&mut |entry, r| {
                    let more = load.member(entry, r)?;
                    read += 1;
                    Ok(more)
                });
            match done {
                Ok(_) => {}
                Err(E::PasswordRequired | E::MaybeBadPassword(_)) => {
                    load.unread(&archive.files[first + read..first + count]);
                }
                Err(E::UnsupportedCompressionMethod(method))
                    if method.to_ascii_lowercase().starts_with("aes") =>
                {
                    load.unread(&archive.files[first + read..first + count]);
                }
                Err(e) => return Err(seven_z(e)),
            }
            if load.too_large.is_some() {
                break;
            }
        }
        // (the entries that have no bytes of their own stand in no
        // block: a directory, an empty file)
        if load.too_large.is_none() {
            for (at, entry) in archive.files.iter().enumerate() {
                if archive.stream_map.file_folder_index[at].is_none() {
                    let empty: &mut dyn Read = &mut ([0u8; 0].as_slice());
                    if !load.member(entry, empty).map_err(seven_z)? {
                        break;
                    }
                }
            }
        }
        let SevenZLoad {
            b, held, too_large, ..
        } = load;
        if let Some(name) = too_large {
            return Err(ArchiveError::TooLarge { name, limit });
        }
        Ok(ArchiveAdapter {
            ordinals: Default::default(),
            nodes: b.nodes,
            contents: RefCell::new(held.contents),
            zip_names: Vec::new(),
            zip_indices: Vec::new(),
            source: Source::Tar,
            decoding,
            records: RefCell::new(held.records),
            raw: held.raw,
            bins: RefCell::new(held.bins),
            unread: RefCell::new(held.unread),
        })
    }

    fn open_zip(path: &Path, decoding: SourceDecoding) -> Result<Self, ArchiveError> {
        let f = std::fs::File::open(path)?;
        let mut zip = zip::ZipArchive::new(f).map_err(|e| {
            let (head, tail) = ends_of(path);
            zip_failure(e, &head, &tail)
        })?;
        let (nodes, zip_names, zip_indices) = Self::zip_tree(&mut zip, &decoding)?;
        let n = zip_names.len();
        Ok(ArchiveAdapter {
            ordinals: Default::default(),
            nodes,
            contents: RefCell::new(vec![None; n]),
            zip_names,
            zip_indices,
            source: Source::Zip(RefCell::new(zip)),
            decoding,
            records: RefCell::new(vec![None; n]),
            raw: HashMap::new(),
            bins: RefCell::default(),
            unread: RefCell::default(),
        })
    }

    /// A zip held in memory: the form a host has that was handed
    /// the file's bytes (a browser after one fetch, a dropped file).
    pub fn from_zip_bytes(bytes: &[u8]) -> Result<Self, ArchiveError> {
        Self::from_zip_bytes_with_decoding(bytes, SourceDecoding::default())
    }

    /// [`from_zip_bytes`](Self::from_zip_bytes) under a mount's
    /// source-boundary rule.
    pub fn from_zip_bytes_with_decoding(
        bytes: &[u8],
        decoding: SourceDecoding,
    ) -> Result<Self, ArchiveError> {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).map_err(|e| {
            let head = &bytes[..bytes.len().min(4)];
            let tail = &bytes[bytes.len().saturating_sub(66_000)..];
            zip_failure(e, head, tail)
        })?;
        let (nodes, zip_names, zip_indices) = Self::zip_tree(&mut zip, &decoding)?;
        let n = zip_names.len();
        Ok(ArchiveAdapter {
            ordinals: Default::default(),
            nodes,
            contents: RefCell::new(vec![None; n]),
            zip_names,
            zip_indices,
            source: Source::ZipBytes(RefCell::new(zip)),
            decoding,
            records: RefCell::new(vec![None; n]),
            raw: HashMap::new(),
            bins: RefCell::default(),
            unread: RefCell::default(),
        })
    }

    /// An archive held in memory, told by its first bytes: a zip
    /// (`PK`), else a tar, plain or compressed.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ArchiveError> {
        Self::from_bytes_with_decoding(bytes, SourceDecoding::default())
    }

    /// [`from_bytes`](Self::from_bytes) under a mount's
    /// source-boundary rule: what an archive inside an archive
    /// opens with, its members read as its holder's are.
    pub fn from_bytes_with_decoding(
        bytes: &[u8],
        decoding: SourceDecoding,
    ) -> Result<Self, ArchiveError> {
        if bytes.starts_with(b"PK") {
            Self::from_zip_bytes_with_decoding(bytes, decoding)
        } else if bytes.starts_with(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C]) {
            // A 7z inside an archive is opened where it stands, as a
            // zip or a tar inside one is. (It was taken for a tar
            // and told as a file that "holds no tar", so a path into
            // it reached nothing: lang's finding of 2026-12-22,
            // against the manual's "to any depth".)
            Self::from_7z_bytes(bytes, decoding)
        } else if bytes.starts_with(b"Rar!\x1a\x07") {
            // A RAR inside an archive is not opened: its reader, the
            // vendor's library, takes a file on a disk and no bytes.
            // Said so, where it too was told as a file that holds no
            // tar.
            Err(ArchiveError::Rar(
                "a RAR inside another archive is not opened (its reader takes a file, and \
                 this one is a member): unpack it and mount it alone"
                    .to_string(),
            ))
        } else {
            Self::from_tar_bytes_with_decoding(bytes, decoding)
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn from_7z_bytes(bytes: &[u8], decoding: SourceDecoding) -> Result<Self, ArchiveError> {
        Self::read_7z(
            std::io::Cursor::new(bytes),
            bytes.len() as u64,
            decoding,
            MAX_ARCHIVE_BYTES,
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn from_7z_bytes(_bytes: &[u8], _decoding: SourceDecoding) -> Result<Self, ArchiveError> {
        Err(ArchiveError::SevenZ(
            "the 7z reader is not part of the browser build".into(),
        ))
    }

    /// The bytes of a member, as the archive holds them: a zip's
    /// read now, a tar's kept at the open for the members that are
    /// archives themselves. What a nested archive opens from; a
    /// member that is no archive in a tar answers none.
    pub fn member_bytes(&self, node: NodeId) -> Option<Vec<u8>> {
        let node = self.through(node)?;
        let n = self.nodes.get(node.0 as usize)?;
        let entry = n.entry?;
        match &self.source {
            Source::Zip(zip) => self.read_member(&mut zip.borrow_mut(), entry).ok(),
            Source::ZipBytes(zip) => self.read_member(&mut zip.borrow_mut(), entry).ok(),
            Source::Tar if archive_member(&n.name) => self.raw.get(&entry).cloned(),
            Source::Tar => None,
        }
    }

    /// The bytes of a member as the archive stores them, any member
    /// of any format: what a reader that takes a file's bytes is
    /// handed (a Word member under `text:`, any document under
    /// `corpus:`). A zip's are read now. Of a member read at the
    /// open they are the bytes kept beside its text, else the bytes
    /// of a member that is no text, else the text's own: a text held
    /// without its bytes decoded as UTF-8, and its bytes are those,
    /// save a byte-order mark.
    pub fn member_octets(&self, node: NodeId) -> Option<Vec<u8>> {
        let node = self.through(node)?;
        let entry = self.nodes.get(node.0 as usize)?.entry?;
        match &self.source {
            Source::Zip(zip) => self.read_member(&mut zip.borrow_mut(), entry).ok(),
            Source::ZipBytes(zip) => self.read_member(&mut zip.borrow_mut(), entry).ok(),
            Source::Tar => {
                if let Some(raw) = self.raw.get(&entry) {
                    return Some(raw.clone());
                }
                if let Some(octets) = self.bins.borrow().get(&entry) {
                    return Some(octets.to_vec());
                }
                self.contents.borrow()[entry]
                    .as_ref()
                    .map(|text| text.as_bytes().to_vec())
            }
        }
    }

    /// The node a read of `node` goes through to: the node itself,
    /// and for a symbolic link the node it names, by the path a file
    /// system would walk (a link on the way followed, a chain to its
    /// end). `None` for a link that names nothing in the archive: a
    /// target is looked for inside the archive and nowhere else
    /// (ruled 2026-12-21, lang's L25), so an absolute one and one
    /// that climbs out of the root lead to nothing.
    fn through(&self, node: NodeId) -> Option<NodeId> {
        self.followed(node, 0)
    }

    fn followed(&self, node: NodeId, hops: u8) -> Option<NodeId> {
        let n = self.nodes.get(node.0 as usize)?;
        let Some(target) = &n.link else {
            return Some(node);
        };
        // (forty links in one walk, the bound a Linux kernel has)
        if hops >= 40 || target.is_empty() || target.starts_with('/') {
            return None;
        }
        let mut at = n.parent?;
        for step in target.split('/') {
            match step {
                "" | "." => {}
                ".." => {
                    at = self.followed(at, hops + 1)?;
                    at = self.nodes[at.0 as usize].parent?;
                }
                name => {
                    at = self.followed(at, hops + 1)?;
                    at = self.nodes[at.0 as usize]
                        .children
                        .iter()
                        .copied()
                        .find(|c| self.nodes[c.0 as usize].name == name)?;
                }
            }
        }
        self.followed(at, hops + 1)
    }

    /// The path a symbolic link points at, as the archive stores it,
    /// where the link leads to nothing in the archive. `None` for a
    /// link that names a member, and for a node that is no link.
    pub fn link_to_nothing(&self, node: NodeId) -> Option<String> {
        let target = self.nodes.get(node.0 as usize)?.link.as_ref()?;
        self.through(node).is_none().then(|| target.clone())
    }

    /// Why a member's content cannot be read, where it cannot: it is
    /// encrypted, or packed in a way this reader does not unpack.
    /// `None` for a member that reads, for a directory, and for a
    /// member past the bound on its size, which is refused and not
    /// told of. The member is read to learn it, and what was read is
    /// kept as its value's is, so the value asked next is not read
    /// again. For a layer that opens members under their notations
    /// and tells of one it could not open in words of its own, where
    /// the value's READING speaks of a null.
    pub fn member_unread(&self, node: NodeId) -> Option<String> {
        let node = self.through(node)?;
        let entry = self.nodes.get(node.0 as usize)?.entry?;
        match self.value_of(entry) {
            Err(Unread::Why(why)) => Some(why),
            _ => None,
        }
    }

    /// A file entry's value, read on first touch and kept: its text,
    /// or its bytes where it is no text under the mount's rule
    /// (spec: Bytes; until 0.76.0 such a member answered nothing).
    /// `Ok(None)` for a member of a tar that holds neither.
    fn value_of(&self, entry: usize) -> Result<Option<Value>, Unread> {
        if let Some(text) = self.content(entry) {
            return Ok(Some(Value::Str(text)));
        }
        if let Some(octets) = self.bins.borrow().get(&entry) {
            return Ok(Some(Value::Bytes(octets.clone())));
        }
        let buf = match &self.source {
            Source::Zip(zip) => self.read_member(&mut zip.borrow_mut(), entry)?,
            Source::ZipBytes(zip) => self.read_member(&mut zip.borrow_mut(), entry)?,
            // (a member that the open listed and did not read)
            Source::Tar => {
                return match self.unread.borrow().get(&entry) {
                    Some(why) => Err(why.clone()),
                    None => Ok(None),
                };
            }
        };
        let octets: std::sync::Arc<[u8]> = std::sync::Arc::from(buf);
        self.bins.borrow_mut().insert(entry, octets.clone());
        Ok(Some(Value::Bytes(octets)))
    }

    /// The members of a zip as the tree, with each file's name and
    /// its index in the archive.
    #[allow(clippy::type_complexity)]
    fn zip_tree<R: Read + std::io::Seek>(
        zip: &mut zip::ZipArchive<R>,
        decoding: &SourceDecoding,
    ) -> Result<(Vec<Node>, Vec<String>, Vec<usize>), ArchiveError> {
        let mut b = TreeBuilder::new();
        let mut zip_names = Vec::new();
        let mut zip_indices = Vec::new();
        for i in 0..zip.len() {
            let e = zip.by_index_raw(i)?;
            // An entry name is bytes: the mount's rule decodes it
            // (`?encoding=` for an archive written under a legacy
            // code page, else strict UTF-8), never the CP437 guess
            // the format's own flag would leave for an unflagged
            // name.
            let name = decoding
                .decode("", e.name_raw())
                .map(|d| d.text)
                .map_err(ArchiveError::Name)?;
            // What the archive stores of the member beside its bytes.
            // Its time, where the Unix extra field or the NTFS one
            // holds it: that is an instant, and the plain time of a
            // zip is a local time with no zone, which answers none. Its mode, the bits of
            // its type with its permissions'.
            let modified = e
                .extra_data_fields()
                .find_map(|f| match f {
                    zip::ExtraField::ExtendedTimestamp(t) => {
                        t.mod_time().map(|secs| (i64::from(secs), 0))
                    }
                    _ => None,
                })
                .or_else(|| {
                    // (the NTFS field holds one too, in ticks of a
                    // hundred nanoseconds since 1601: a zip written
                    // on Windows has this field and not the other)
                    e.extra_data_fields().find_map(|f| match f {
                        zip::ExtraField::Ntfs(t) => {
                            let nanos = i128::from(t.mtime()) * 100 - 11_644_473_600_000_000_000;
                            Some((
                                nanos.div_euclid(1_000_000_000) as i64,
                                nanos.rem_euclid(1_000_000_000) as u32,
                            ))
                        }
                        _ => None,
                    })
                });
            let mode = e.unix_mode();
            if e.is_dir() {
                let at = b.dir(&name);
                b.stored(at, modified, mode);
                continue;
            }
            let (size, compressed, link) = (e.size(), e.compressed_size(), e.is_symlink());
            drop(e);
            // A symbolic link is a node of its own, and its content
            // is the path it names. (It was listed as a file that
            // holds the target's path as its text.) One whose path
            // cannot be read stays the file it was.
            if link {
                let target = zip
                    .by_index(i)
                    .ok()
                    .and_then(|mut m| read_bounded(&mut m, 4096).ok().flatten());
                if let Some(target) = target {
                    b.link(&name, stored_name(decoding, &target));
                    continue;
                }
            }
            let idx = zip_names.len();
            zip_names.push(name.clone());
            zip_indices.push(i);
            if let Some(at) = b.file(&name, idx, Some(size as i64), Some(compressed as i64)) {
                b.stored(at, modified, mode);
            }
        }
        Ok((b.nodes, zip_names, zip_indices))
    }

    /// A tar, plain or compressed, held in memory — the form a
    /// browser has after one fetch.
    pub fn from_tar_bytes(bytes: &[u8]) -> Result<Self, ArchiveError> {
        Self::from_tar_bytes_with_decoding(bytes, SourceDecoding::default())
    }

    /// [`from_tar_bytes`](Self::from_tar_bytes) under a mount's
    /// source-boundary rule.
    pub fn from_tar_bytes_with_decoding(
        bytes: &[u8],
        decoding: SourceDecoding,
    ) -> Result<Self, ArchiveError> {
        Self::read_tar(
            std::io::Cursor::new(bytes),
            Compression::of(bytes),
            decoding,
            MAX_ARCHIVE_BYTES,
        )
    }

    fn open_tar(
        path: &Path,
        compression: Compression,
        decoding: SourceDecoding,
        limit: u64,
    ) -> Result<Self, ArchiveError> {
        Self::read_tar(std::fs::File::open(path)?, compression, decoding, limit)
    }

    /// A tar read from a stream. A read that failed because the
    /// stream ended is told as a file cut short, by its packing.
    fn read_tar<'a, R: Read + 'a>(
        f: R,
        compression: Compression,
        decoding: SourceDecoding,
        limit: u64,
    ) -> Result<Self, ArchiveError> {
        Self::read_tar_whole(f, compression, decoding, limit).map_err(|e| match e {
            ArchiveError::Io(io) if cut_short(&io) => {
                ArchiveError::Broken(cut_short_words(compression))
            }
            other => other,
        })
    }

    fn read_tar_whole<'a, R: Read + 'a>(
        f: R,
        compression: Compression,
        decoding: SourceDecoding,
        limit: u64,
    ) -> Result<Self, ArchiveError> {
        let mut reader = decoder(f, compression, limit)?;
        // The first block says whether this is a tar at all. A
        // stream of nothing is an archive of no members; a stream
        // whose first block is no header (a compressed file that
        // holds one file) is said to be no tar, where the tar
        // reader said "failed to read entire block".
        let mut head = Vec::with_capacity(512);
        (&mut reader).take(512).read_to_end(&mut head)?;
        if !head.is_empty() && !tar_block(&head, true) {
            return Err(ArchiveError::NotATar);
        }
        let reader = std::io::Cursor::new(head).chain(reader);
        let mut ar = tar::Archive::new(reader);
        let mut b = TreeBuilder::new();
        let mut held = Held::default();
        let mut total: u64 = 0;
        for entry in ar.entries()? {
            let mut e = entry?;
            // A tar name is bytes: the mount's rule decodes it
            // (`?encoding=`, else strict UTF-8), no guessing.
            let name = decoding
                .decode("", &e.path_bytes())
                .map(|d| d.text)
                .map_err(ArchiveError::Name)?;
            // What the archive stores of the member beside its bytes:
            // its time, and its mode, which a file system has with
            // the bits of the file's type and a tar without them.
            let kind = e.header().entry_type();
            let modified = e.header().mtime().ok().map(|secs| (secs as i64, 0));
            let permissions = e.header().mode().ok().map(|m| m & 0o7777);
            if kind.is_dir() {
                let at = b.dir(&name);
                b.stored(at, modified, permissions.map(|p| 0o040000 | p));
                continue;
            }
            // A symbolic link is a node of its own. (It was passed
            // by, and the tree had no word of it.)
            if kind.is_symlink() {
                if let Some(target) = e.link_name_bytes() {
                    b.link(&name, stored_name(&decoding, &target));
                }
                continue;
            }
            // A name hard-linked to a member read before it is a file
            // with that member's content. (It was passed by too, and
            // the content had one name where the tree has two.)
            if kind.is_hard_link() {
                if let Some(of) = e.link_name_bytes()
                    && let Some(at) = b.alias(&name, &stored_name(&decoding, &of))
                {
                    b.stored(at, modified, permissions.map(|p| 0o100000 | p));
                }
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let before = total;
            total = total.saturating_add(e.header().size().unwrap_or(0));
            if total > limit {
                return Err(ArchiveError::TooLarge { name, limit });
            }
            // (what is read counts: a sparse member reads longer
            // than the blocks its header counts)
            let Some(buf) = read_bounded(&mut e, limit - before)? else {
                return Err(ArchiveError::TooLarge { name, limit });
            };
            total = before.saturating_add(buf.len() as u64);
            let size = buf.len() as i64;
            // (a member that does not decode under the rule has no
            // text, an image, a binary: the leaf stays a leaf)
            let idx = held.member(&name, buf, &decoding);
            if let Some(at) = b.file(&name, idx, Some(size), None) {
                b.stored(at, modified, permissions.map(|p| 0o100000 | p));
            }
        }
        // The stream is read to its end. A tar ends at its two empty
        // blocks, and the packing's own check of the whole stream
        // stands after them, in the trailer of a gzip or a bzip2
        // stream: left unread it was never held, and a tar whose
        // checksum is wrong, or whose last bytes are cut off, was
        // read with nothing said, where the same damage is refused
        // under xz, in a 7z and in a lone compressed file (lang's
        // finding of 2026-12-21). What follows the last member counts
        // against the bound as the members do.
        let mut rest = ar.into_inner();
        let room = limit.saturating_sub(total);
        let after = std::io::copy(
            &mut (&mut rest).take(room.saturating_add(1)),
            &mut std::io::sink(),
        )
        .map_err(|e| {
            if cut_short(&e) {
                ArchiveError::Io(e)
            } else {
                ArchiveError::Broken(
                    "a checksum of the archive does not hold: the file is damaged or cut short",
                )
            }
        })?;
        if after > room {
            return Err(ArchiveError::TooLarge {
                name: "what follows the last member".to_string(),
                limit,
            });
        }
        Ok(ArchiveAdapter {
            ordinals: Default::default(),
            nodes: b.nodes,
            contents: RefCell::new(held.contents),
            zip_names: Vec::new(),
            zip_indices: Vec::new(),
            source: Source::Tar,
            decoding,
            records: RefCell::new(held.records),
            raw: held.raw,
            bins: RefCell::new(held.bins),
            unread: RefCell::new(held.unread),
        })
    }

    /// A human-readable locator: the entry path, each name as a path
    /// step writes it (`"[Content_Types].xml"` in quotes) and with
    /// its ordinal where two entries of a directory share a name, so
    /// the locator reads as a query. For printing: the path an entry
    /// is stored under is [`entry_path`](Self::entry_path).
    pub fn locator(&self, node: NodeId) -> String {
        // The node's path (spec: Data Provenance, "A node prints as
        // this locator on every mount"), as `:path` answers it: a
        // name a bare step does not spell in quotes, an ordinal
        // wherever a name repeats.
        // (The adapter wrote the names alone, and two entries of one
        // name under one directory printed as one path, `/d` and `/d`.)
        quarb::locator_path_held(self, node, &self.ordinals)
    }

    /// An entry's path as the archive holds it: its names as they
    /// are, joined by `/`, with no leading one. What a store over
    /// the archive keys its files by. It was read off the locator,
    /// and when the locator took to writing a name in quotes where a
    /// bare step would not spell it, a store was handed
    /// `wiki/"Emma_(Austen).html"` for the page
    /// `wiki/Emma_(Austen).html`: the page was no page, its directory's
    /// name held the quote marks, and every link into it was dead.
    pub fn entry_path(&self, node: NodeId) -> String {
        self.steps(node, str::to_string).join("/")
    }

    /// The names from the archive's root down to `node`, each as
    /// `written` writes it.
    fn steps(&self, node: NodeId, written: impl Fn(&str) -> String) -> Vec<String> {
        let mut parts = Vec::new();
        let mut cur = Some(node);
        while let Some(n) = cur {
            let nd = &self.nodes[n.0 as usize];
            if !nd.name.is_empty() {
                parts.push(written(&nd.name));
            }
            cur = nd.parent;
        }
        parts.reverse();
        parts
    }

    /// Every file entry as `(path, text)`, in archive order —
    /// the form a store over the archive builds from.
    pub fn files(&self) -> Vec<(String, String)> {
        self.sized_files()
            .into_iter()
            .map(|(path, text, _)| (path, text))
            .collect()
    }

    /// [`files`](Self::files) with each entry's length in bytes as
    /// the archive records it (`:::size`): the member as stored,
    /// before any decoding of its text.
    pub fn sized_files(&self) -> Vec<(String, String, Option<u64>)> {
        let mut out = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let Some(entry) = n.entry else { continue };
            if let Some(text) = self.content(entry) {
                out.push((
                    self.entry_path(NodeId(i as u64)),
                    text,
                    n.size.and_then(|s| u64::try_from(s).ok()),
                ));
            }
        }
        out
    }

    /// The file entries whose bytes did not decode under the mount's
    /// rule (binary members, or text in an undeclared encoding), by
    /// path — for a store that must not drop them silently.
    pub fn undecoded(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let Some(entry) = n.entry else { continue };
            if self.content(entry).is_none() {
                out.push(self.entry_path(NodeId(i as u64)));
            }
        }
        out
    }

    /// An entry's text content, reading it on first touch (zip).
    fn content(&self, entry: usize) -> Option<String> {
        if let Some(c) = &self.contents.borrow()[entry] {
            return Some(c.clone());
        }
        let buf = match &self.source {
            Source::Zip(zip) => self.read_member(&mut zip.borrow_mut(), entry).ok()?,
            Source::ZipBytes(zip) => self.read_member(&mut zip.borrow_mut(), entry).ok()?,
            Source::Tar => return None,
        };
        let d = self.decoding.decode(&self.zip_names[entry], &buf).ok()?;
        self.records.borrow_mut()[entry] = Some((d.encoding, d.replaced));
        self.contents.borrow_mut()[entry] = Some(d.text.clone());
        Some(d.text)
    }

    /// A zip's member read into memory, or why it gave no bytes. A
    /// member that failed is not opened again: what it failed for is
    /// kept, and the refusal of one past the bound is recorded again
    /// from what is kept, every run that reads it being refused.
    fn read_member<R: Read + std::io::Seek>(
        &self,
        zip: &mut zip::ZipArchive<R>,
        entry: usize,
    ) -> Result<Vec<u8>, Unread> {
        if let Some(failed) = self.unread.borrow().get(&entry) {
            if let Unread::Refused(why) = failed {
                quarb::record_refusal(why.clone());
            }
            return Err(failed.clone());
        }
        let read = self.read_member_now(zip, entry);
        if let Err(failed) = &read {
            self.unread.borrow_mut().insert(entry, failed.clone());
        }
        read
    }

    /// A zip's member under LZMA, unpacked from its packed bytes.
    /// `None` for a member under another method, and for one the
    /// ordinary read refuses or tells of in its own words (a member
    /// under a password, one past the bound on its size).
    ///
    /// The zip library reads the head of such a member's stream as a
    /// `.lzma` file's, five bytes of properties and a size of eight,
    /// where a zip's member opens with a head of its own: two bytes
    /// of the packer's version, two of the properties' length, the
    /// properties, and no size, the member's size standing in the
    /// archive's directory (APPNOTE 5.8.8). So every member under
    /// LZMA failed in the middle of its stream, "LZ distance … is
    /// beyond output size 0", also one that Python's `zipfile` wrote
    /// whole, and the line read as damage (lang's use of the fourth
    /// working pin, 2026-12-23). The stream is unpacked here to the
    /// size the directory gives, and held to the directory's
    /// checksum as the library holds every other member.
    fn read_lzma_member<R: Read + std::io::Seek>(
        &self,
        zip: &mut zip::ZipArchive<R>,
        entry: usize,
    ) -> Option<Result<Vec<u8>, Unread>> {
        use lzma_rs::decompress::{Options, UnpackedSize};
        let mut raw = zip.by_index_raw(self.zip_indices[entry]).ok()?;
        if raw.compression() != zip::CompressionMethod::Lzma
            || raw.encrypted()
            || raw.size() > MAX_ARCHIVE_BYTES
        {
            return None;
        }
        let (size, attested) = (raw.size(), raw.crc32());
        let unpacked = (|| {
            let mut head = [0u8; 4];
            raw.read_exact(&mut head)?;
            if u16::from_le_bytes([head[2], head[3]]) != 5 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "the head of its LZMA stream is none this reader knows",
                ));
            }
            let options = Options {
                unpacked_size: UnpackedSize::UseProvided(Some(size)),
                memlimit: Some(MAX_ARCHIVE_BYTES as usize),
                allow_incomplete: false,
            };
            let mut out = Vec::new();
            lzma_rs::lzma_decompress_with_options(
                &mut std::io::BufReader::new(raw),
                &mut out,
                &options,
            )
            .map_err(std::io::Error::from)?;
            let mut sum = flate2::Crc::new();
            sum.update(&out);
            if sum.sum() != attested {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Invalid checksum",
                ));
            }
            Ok(out)
        })();
        Some(unpacked.map_err(|e| Unread::Why(member_not_unpacked(&e))))
    }

    fn read_member_now<R: Read + std::io::Seek>(
        &self,
        zip: &mut zip::ZipArchive<R>,
        entry: usize,
    ) -> Result<Vec<u8>, Unread> {
        if let Some(read) = self.read_lzma_member(zip, entry) {
            return read;
        }
        // (the packing as the entry names it, for the words of a
        // member that does not open)
        let method = zip
            .by_index_raw(self.zip_indices[entry])
            .ok()
            .map(|raw| raw.compression());
        let mut e = zip
            .by_index(self.zip_indices[entry])
            .map_err(|e| Unread::Why(member_not_opened(e, method)))?;
        // A member past the bound is refused, not read: the query
        // errors instead of the process filling memory.
        if e.size() > MAX_ARCHIVE_BYTES {
            let why = format!(
                "archive: {}: {} bytes decompressed exceeds the {MAX_ARCHIVE_BYTES}-byte bound on a member read into memory",
                self.zip_names[entry],
                e.size()
            );
            quarb::record_refusal(why.clone());
            return Err(Unread::Refused(why));
        }
        // (and the header's word is not taken for the read)
        match read_bounded(&mut e, MAX_ARCHIVE_BYTES)
            .map_err(|e| Unread::Why(member_not_unpacked(&e)))?
        {
            Some(buf) => Ok(buf),
            None => {
                let why = format!(
                    "archive: {}: more than {MAX_ARCHIVE_BYTES} bytes decompressed, where its header declares {}: exceeds the bound on a member read into memory",
                    self.zip_names[entry],
                    e.size()
                );
                quarb::record_refusal(why.clone());
                Err(Unread::Refused(why))
            }
        }
    }
}

/// What the read of a 7z gathers, a member at a time.
#[cfg(not(target_arch = "wasm32"))]
struct SevenZLoad<'a> {
    b: TreeBuilder,
    held: Held,
    total: u64,
    too_large: Option<String>,
    decoding: &'a SourceDecoding,
    limit: u64,
}

#[cfg(not(target_arch = "wasm32"))]
impl SevenZLoad<'_> {
    /// What the archive stores of a member beside its bytes: its
    /// time, and a Unix mode where the writer set the mark for one in
    /// the attributes (the upper half then holds it, as p7zip and 7zz
    /// write).
    fn stored(entry: &sevenz_rust::SevenZArchiveEntry) -> (Option<(i64, u32)>, Option<u32>) {
        let modified = entry.has_last_modified_date.then(|| {
            let nanos = entry.last_modified_date.to_unix_time_nanos();
            (
                nanos.div_euclid(1_000_000_000) as i64,
                nanos.rem_euclid(1_000_000_000) as u32,
            )
        });
        let mode = (entry.has_windows_attributes && entry.windows_attributes & 0x8000 != 0)
            .then(|| entry.windows_attributes >> 16);
        (modified, mode)
    }

    /// One entry with its bytes. `false` where the bound is passed.
    fn member(
        &mut self,
        entry: &sevenz_rust::SevenZArchiveEntry,
        r: &mut dyn Read,
    ) -> Result<bool, sevenz_rust::Error> {
        let name = entry.name().replace('\\', "/");
        let (modified, mode) = Self::stored(entry);
        if entry.is_directory() {
            let at = self.b.dir(&name);
            self.b.stored(at, modified, mode);
            return Ok(true);
        }
        let before = self.total;
        self.total = self.total.saturating_add(entry.size());
        if self.total > self.limit {
            self.too_large = Some(name);
            return Ok(false);
        }
        // (what is read counts, whatever the entry declared)
        let Some(buf) = read_bounded(r, self.limit - before)? else {
            self.too_large = Some(name);
            return Ok(false);
        };
        self.total = before.saturating_add(buf.len() as u64);
        // A symbolic link is a node of its own, and its content is
        // the path it names. (It was listed as a file that holds the
        // target's path as its text.)
        if mode.is_some_and(|m| m & 0o170000 == 0o120000) {
            self.b.link(&name, stored_name(self.decoding, &buf));
            return Ok(true);
        }
        let size = buf.len() as i64;
        // (the bytes of an archive inside this one are kept: it
        // stayed closed, where one inside a zip or a tar opened)
        let idx = self.held.member(&name, buf, self.decoding);
        if let Some(at) = self.b.file(&name, idx, Some(size), None) {
            self.b.stored(at, modified, mode);
        }
        Ok(true)
    }

    /// The members of a block that was not read, for its password:
    /// each listed with the size its header declares.
    fn unread(&mut self, entries: &[sevenz_rust::SevenZArchiveEntry]) {
        for entry in entries {
            let name = entry.name().replace('\\', "/");
            let (modified, mode) = Self::stored(entry);
            let idx = self
                .held
                .unread_member("it is encrypted, and this reader takes no password");
            if let Some(at) = self.b.file(&name, idx, Some(entry.size() as i64), None) {
                self.b.stored(at, modified, mode);
            }
        }
    }
}

/// Builds the path tree from entry names.
struct TreeBuilder {
    nodes: Vec<Node>,
    by_path: HashMap<String, usize>,
}

/// Normalize an entry path: split on `/`, dropping empty and `.`
/// segments and collapsing `..`. GNU tar (`tar -c -C dir .`)
/// stores `./`-prefixed names; without this a spurious `.` node
/// is interned and everything lands beneath it, breaking
/// absolute-path navigation that works for the equivalent zip.
/// The locale id in a CHM's `#SYSTEM` record: a version word,
/// then records of `(code u16, length u16, data)`; code 4 holds
/// the LCID in its first four bytes.
fn chm_system_lcid(bytes: &[u8]) -> Option<u32> {
    let mut i = 4;
    while i + 4 <= bytes.len() {
        let code = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        let len = u16::from_le_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        let data = bytes.get(i + 4..i + 4 + len)?;
        if code == 4 && data.len() >= 4 {
            return Some(u32::from_le_bytes([data[0], data[1], data[2], data[3]]));
        }
        i += 4 + len;
    }
    None
}

/// The Windows code page of a locale id's text, as the Encoding
/// Standard's label.
fn code_page_for_lcid(lcid: u32) -> String {
    let primary = lcid & 0x3FF;
    match primary {
        0x19 | 0x02 | 0x22 | 0x23 | 0x1A | 0x2F | 0x43 | 0x40 | 0x3F | 0x50 | 0x28 | 0x44
        | 0x46 => "windows-1251",
        0x05 | 0x0E | 0x15 | 0x1B | 0x24 | 0x18 | 0x1C => "windows-1250",
        0x08 => "windows-1253",
        0x1F => "windows-1254",
        0x0D => "windows-1255",
        0x01 | 0x20 | 0x29 => "windows-1256",
        0x25..=0x27 => "windows-1257",
        0x2A => "windows-1258",
        0x1E => "windows-874",
        0x11 => "shift_jis",
        0x04 if lcid == 0x0804 || lcid == 0x1004 => "gbk",
        0x04 => "big5",
        0x12 => "euc-kr",
        _ => "windows-1252",
    }
    .to_string()
}

/// Whether the file opens with MIME header lines — a browser's
/// web archive begins `From: <Saved by Blink>` or
/// `MIME-Version:`, a mail-shaped one with any header.
fn looks_like_mime(path: &Path) -> std::io::Result<bool> {
    let mut f = std::fs::File::open(path)?;
    let mut head = [0u8; 512];
    let n = f.read(&mut head)?;
    let head = String::from_utf8_lossy(&head[..n]);
    let mut lines = head.lines().take(8).peekable();
    let Some(first) = lines.peek() else {
        return Ok(false);
    };
    let is_header = |l: &str| {
        l.split_once(':').is_some_and(|(k, _)| {
            !k.is_empty() && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    };
    if !is_header(first) && !first.starts_with("From ") {
        return Ok(false);
    }
    Ok(lines.any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("mime-version:") || l.starts_with("content-type:")
    }))
}

/// The MIME envelope: headers, boundaries, transfer encodings.
/// Enough of RFC 2045/2046/2557 for a web archive; nothing is
/// guessed.
mod mime {
    /// One part: its decoded body and the headers that name it.
    pub struct Part {
        pub body: Vec<u8>,
        pub location: Option<String>,
        pub id: Option<String>,
        pub content_type: Option<String>,
        pub charset: Option<String>,
    }

    impl Part {
        /// The member path: the location's path (scheme and query
        /// dropped), a content id, or `part-N`; an HTML part
        /// without an extension gets `.html`.
        pub fn member_name(&self, k: usize) -> String {
            let (mut name, from_location) = match (&self.location, &self.id) {
                (Some(loc), _) if !loc.is_empty() => (location_path(loc), true),
                (_, Some(id)) if !id.is_empty() => (id.trim_matches(['<', '>']).to_string(), false),
                _ => (format!("part-{}", k + 1), false),
            };
            if name.is_empty() || name.ends_with('/') {
                name.push_str("index");
            }
            // A location's basename has its own extension or none;
            // a content id is no path, and gets the type's.
            let base = name.rsplit('/').next().unwrap_or("");
            if !from_location || !base.contains('.') {
                let ext = self
                    .content_type
                    .as_deref()
                    .map(|t| t.to_ascii_lowercase())
                    .and_then(|t| match t.as_str() {
                        "text/html" | "application/xhtml+xml" => Some("html"),
                        "text/css" => Some("css"),
                        "text/javascript" | "application/javascript" => Some("js"),
                        "text/plain" => Some("txt"),
                        "image/png" => Some("png"),
                        "image/jpeg" => Some("jpg"),
                        "image/gif" => Some("gif"),
                        "image/svg+xml" => Some("svg"),
                        "application/json" => Some("json"),
                        "text/xml" | "application/xml" => Some("xml"),
                        _ => None,
                    });
                if let Some(ext) = ext {
                    name.push('.');
                    name.push_str(ext);
                }
            }
            name
        }
    }

    /// `https://example.org/a/b.html?x#y` → `example.org/a/b.html`;
    /// `cid:…` and `file:///` likewise lose their scheme.
    fn location_path(loc: &str) -> String {
        let loc = loc.split(['?', '#']).next().unwrap_or(loc);
        let rest = match loc.split_once("://") {
            Some((_, r)) => r,
            None => loc.split_once(':').map_or(loc, |(_, r)| r),
        };
        rest.trim_start_matches('/').to_string()
    }

    /// Split the envelope into its parts, recursively through
    /// nested multiparts; a single-part message is one part.
    pub fn parts(bytes: &[u8]) -> Vec<Part> {
        let mut out = Vec::new();
        collect(bytes, &mut out, 0);
        out
    }

    fn collect(bytes: &[u8], out: &mut Vec<Part>, depth: usize) {
        let Some((headers, body)) = split_headers(bytes) else {
            return;
        };
        let ctype = header(&headers, "content-type");
        let boundary = ctype.as_deref().and_then(|c| param(c, "boundary"));
        if let Some(b) = boundary
            && depth < 8
        {
            let delim = format!("--{b}");
            let mut sections = split_by_boundary(body, delim.as_bytes());
            // The preamble before the first boundary is not a part.
            if !sections.is_empty() {
                sections.remove(0);
            }
            for sec in sections {
                collect(sec, out, depth + 1);
            }
            return;
        }
        let cte = header(&headers, "content-transfer-encoding")
            .map(|v| v.trim().to_ascii_lowercase())
            .unwrap_or_default();
        let decoded = match cte.as_str() {
            "base64" => quarb::base64_decode(&String::from_utf8_lossy(body)).unwrap_or_default(),
            "quoted-printable" => quoted_printable(body),
            _ => body.to_vec(),
        };
        let mime_type = ctype.as_deref().map(|c| {
            c.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        });
        out.push(Part {
            body: decoded,
            location: header(&headers, "content-location").map(|v| v.trim().to_string()),
            id: header(&headers, "content-id").map(|v| v.trim().to_string()),
            charset: ctype.as_deref().and_then(|c| param(c, "charset")),
            content_type: mime_type,
        });
    }

    type Headers = Vec<(String, String)>;

    /// Headers (unfolded, `name: value` per line) and the body
    /// after the first blank line.
    fn split_headers(bytes: &[u8]) -> Option<(Headers, &[u8])> {
        let mut i = 0;
        // A leading blank line or two is tolerated.
        while bytes.get(i) == Some(&b'\r') || bytes.get(i) == Some(&b'\n') {
            i += 1;
        }
        let text_end = find_blank_line(&bytes[i..]).map(|e| i + e)?;
        let head = String::from_utf8_lossy(&bytes[i..text_end]);
        let mut headers: Vec<(String, String)> = Vec::new();
        for line in head.lines() {
            if (line.starts_with(' ') || line.starts_with('\t'))
                && let Some(last) = headers.last_mut()
            {
                last.1.push(' ');
                last.1.push_str(line.trim());
                continue;
            }
            if let Some((k, v)) = line.split_once(':') {
                headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
            }
        }
        // Past the blank line: the line end that closed the headers,
        // then the empty line's own.
        let mut body_start = text_end;
        for _ in 0..2 {
            if bytes.get(body_start) == Some(&b'\r') {
                body_start += 1;
            }
            if bytes.get(body_start) == Some(&b'\n') {
                body_start += 1;
            }
        }
        Some((headers, &bytes[body_start.min(bytes.len())..]))
    }

    fn find_blank_line(bytes: &[u8]) -> Option<usize> {
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\n' {
                if bytes.get(i + 1) == Some(&b'\n') {
                    return Some(i);
                }
                if bytes.get(i + 1) == Some(&b'\r') && bytes.get(i + 2) == Some(&b'\n') {
                    return Some(i);
                }
            }
            i += 1;
        }
        None
    }

    fn header(headers: &[(String, String)], name: &str) -> Option<String> {
        headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    }

    /// A parameter of a `Content-Type` value, unquoted.
    fn param(value: &str, name: &str) -> Option<String> {
        value.split(';').skip(1).find_map(|p| {
            let (k, v) = p.split_once('=')?;
            (k.trim().eq_ignore_ascii_case(name)).then(|| v.trim().trim_matches('"').to_string())
        })
    }

    /// The sections between boundary lines; the closing
    /// `--boundary--` ends the last one.
    fn split_by_boundary<'a>(body: &'a [u8], delim: &[u8]) -> Vec<&'a [u8]> {
        let mut sections = Vec::new();
        let mut start = 0;
        let mut i = 0;
        while i + delim.len() <= body.len() {
            let at_line_start = i == 0 || body[i - 1] == b'\n';
            if at_line_start && body[i..].starts_with(delim) {
                let mut end = i;
                // The CRLF before a boundary belongs to it.
                if end > start && body[end - 1] == b'\n' {
                    end -= 1;
                    if end > start && body[end - 1] == b'\r' {
                        end -= 1;
                    }
                }
                sections.push(&body[start..end]);
                let after = i + delim.len();
                let closing = body.get(after..after + 2) == Some(b"--");
                // Skip to the end of the boundary line.
                let mut j = after;
                while j < body.len() && body[j] != b'\n' {
                    j += 1;
                }
                j = (j + 1).min(body.len());
                if closing {
                    return sections;
                }
                start = j;
                i = j;
                continue;
            }
            i += 1;
        }
        sections.push(&body[start..]);
        sections
    }

    /// RFC 2045 quoted-printable: `=XX` a byte, `=\r\n` a soft
    /// break, trailing spaces before a break dropped.
    fn quoted_printable(body: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(body.len());
        let mut i = 0;
        while i < body.len() {
            let c = body[i];
            if c == b'=' {
                if body.get(i + 1) == Some(&b'\r') && body.get(i + 2) == Some(&b'\n') {
                    i += 3;
                    continue;
                }
                if body.get(i + 1) == Some(&b'\n') {
                    i += 2;
                    continue;
                }
                if let Some(hex) = body.get(i + 1..i + 3)
                    && let Ok(v) = u8::from_str_radix(&String::from_utf8_lossy(hex), 16)
                {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
            if c == b'\n' || c == b'\r' {
                // Trailing whitespace before a line end is padding.
                while out.last().is_some_and(|b| *b == b' ' || *b == b'\t') {
                    out.pop();
                }
            }
            out.push(c);
            i += 1;
        }
        out
    }
}

fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

impl TreeBuilder {
    fn new() -> Self {
        TreeBuilder {
            nodes: vec![Node::default()],
            by_path: HashMap::new(),
        }
    }

    /// The node for a directory path, creating the chain.
    fn dir(&mut self, path: &str) -> usize {
        let path = normalize(path);
        if path.is_empty() {
            return 0;
        }
        if let Some(&i) = self.by_path.get(&path) {
            return i;
        }
        let (parent, name) = match path.rsplit_once('/') {
            Some((p, n)) => (self.dir(p), n.to_string()),
            None => (0, path.clone()),
        };
        let id = self.nodes.len();
        self.nodes.push(Node {
            name,
            parent: Some(NodeId(parent as u64)),
            ..Node::default()
        });
        self.nodes[parent].children.push(NodeId(id as u64));
        self.by_path.insert(path, id);
        id
    }

    /// What the archive stores of a node's time and mode.
    fn stored(&mut self, at: usize, modified: Option<(i64, u32)>, mode: Option<u32>) {
        self.nodes[at].modified = modified;
        self.nodes[at].mode = mode;
    }

    /// A file member: its node, which is new or the one its path
    /// already has. `None` for a path that names no member.
    fn file(
        &mut self,
        path: &str,
        entry: usize,
        size: Option<i64>,
        compressed: Option<i64>,
    ) -> Option<usize> {
        let at = self.leaf(path)?;
        let n = &mut self.nodes[at];
        n.entry = Some(entry);
        n.size = size;
        n.compressed = compressed;
        n.link = None;
        Some(at)
    }

    /// A symbolic link: a node of its own that holds the target as
    /// the archive stores it, with no content of its own.
    fn link(&mut self, path: &str, target: String) -> Option<usize> {
        let at = self.leaf(path)?;
        let n = &mut self.nodes[at];
        n.link = Some(target);
        n.entry = None;
        n.size = None;
        n.compressed = None;
        Some(at)
    }

    /// A name hard-linked to the member at `of` (a tar): a file of
    /// that name with the member's content and size. `None` where
    /// `of` names no file read before it.
    fn alias(&mut self, path: &str, of: &str) -> Option<usize> {
        let &at = self.by_path.get(&normalize(of))?;
        let (entry, size) = (self.nodes[at].entry?, self.nodes[at].size);
        self.file(path, entry, size, None)
    }

    /// The node of a member's path, made with its directories where
    /// the path is new.
    fn leaf(&mut self, path: &str) -> Option<usize> {
        let path = normalize(path);
        // A member whose path names the archive's own root, or climbs
        // out of it (`d/..`), names no file: it became a child of the
        // root with no name.
        if path.is_empty() {
            return None;
        }
        // A member named twice is one file, the later member's (a tar
        // appended to: what extracting it leaves). A tar listed two
        // nodes of one name where a zip lists one.
        //
        // And a member named as a directory that members stand under
        // is that node, a file with children, as it is where the
        // file comes first (`f`, then `f/under.txt`). It was folded
        // only where the earlier node was a file, so `d` after
        // `d/y.json` made a second node of the one name, `/d[1]` a
        // directory and `/d[2]` a file. (The review of 2026-12-17,
        // adapters W9.)
        if let Some(&at) = self.by_path.get(&path) {
            return Some(at);
        }
        let (parent, name) = match path.rsplit_once('/') {
            Some((p, n)) => (self.dir(p), n.to_string()),
            None => (0, path.clone()),
        };
        let id = self.nodes.len();
        self.nodes.push(Node {
            name,
            parent: Some(NodeId(parent as u64)),
            ..Node::default()
        });
        self.nodes[parent].children.push(NodeId(id as u64));
        self.by_path.insert(path, id);
        Some(id)
    }
}

impl ArborAdapter for ArchiveAdapter {
    /// The member table knows how many members a step reaches and
    /// their uncompressed sizes; nothing is decoded.
    fn estimate(&self, scope: &[&str], plan: &quarb::StepPlan<'_>) -> Option<quarb::Estimate> {
        let bytes_of = |n: NodeId| self.nodes.get(n.0 as usize)?.size.map(|b| b.max(0) as u64);
        quarb::adapter::arena_estimate(self, scope, plan, quarb::Latency::Memory, Some(&bytes_of))
    }

    /// This source defines no references to resolve.
    fn resolves_references(&self) -> bool {
        false
    }

    fn root(&self) -> NodeId {
        NodeId(0)
    }

    /// In memory: an unscoped reverse resolution or value match may
    /// walk the arbor.
    fn walks_for_references(&self) -> bool {
        true
    }

    fn children(&self, node: NodeId) -> Vec<NodeId> {
        self.nodes[node.0 as usize].children.clone()
    }

    /// The members of an archive and of a directory in it are a set
    /// under their names, as a directory's entries are on the disk
    /// (spec: Digests, "The chain and the nesting"): the order they
    /// were packed in is no part of the data. A node that has
    /// children here is the archive or a directory.
    fn children_stand(&self, node: NodeId) -> Option<quarb::adapter::ChildrenStand> {
        (!self.nodes[node.0 as usize].children.is_empty())
            .then_some(quarb::adapter::ChildrenStand::Members)
    }

    fn name(&self, node: NodeId) -> Option<String> {
        let n = &self.nodes[node.0 as usize].name;
        (!n.is_empty()).then(|| n.clone())
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.nodes[node.0 as usize].parent
    }

    /// The kind (spec: Traits): `<archive>` at the root, and under
    /// it what a file of a directory bears (ruled 2026-12-21, lang's
    /// L25, "(a)": a member reads as a file of a directory does):
    /// `<file>`, `<dir>` or `<symlink>`, then the class of the
    /// name's extension and the language, the extension itself on a
    /// file, and `<hidden>` on a name that begins with a dot. Until
    /// 0.80 a member bore its kind alone, so `//*<data>` and
    /// `//*<hidden>` selected nothing in an archive of the directory
    /// they select in.
    fn traits(&self, node: NodeId) -> Vec<String> {
        if node.0 == 0 {
            return vec!["archive".to_string()];
        }
        let n = &self.nodes[node.0 as usize];
        let is_file = n.link.is_none() && n.entry.is_some();
        let kind = if n.link.is_some() {
            "symlink"
        } else if is_file {
            "file"
        } else {
            "dir"
        };
        let mut out = vec![kind.to_string()];
        // (a directory's name gives it nothing, as on the disk)
        if kind != "dir" {
            quarb::adapter::file_name_traits(Path::new(&n.name), is_file, &mut out);
        }
        // (every member is listed, a dot file too: what an archive
        // holds is what someone packed)
        if n.name.starts_with('.') {
            out.push("hidden".into());
        }
        out
    }

    /// A symbolic link to a directory of the archive lends that
    /// directory's children to an explicit child step, as the file
    /// system's does. A link that names nothing hosts nothing new.
    fn child_host(&self, node: NodeId) -> NodeId {
        match self.nodes[node.0 as usize].link {
            Some(_) => self.through(node).unwrap_or(node),
            None => node,
        }
    }

    /// A symbolic link has one outgoing crosslink, labelled `target`,
    /// to the node it names, where that node is in the archive.
    fn links(&self, node: NodeId) -> Vec<(String, NodeId)> {
        if self.nodes[node.0 as usize].link.is_none() {
            return Vec::new();
        }
        match self.through(node) {
            Some(target) => vec![("target".to_string(), target)],
            None => Vec::new(),
        }
    }

    /// Incoming crosslinks: the symbolic links of the archive that
    /// name `node`.
    fn backlinks(&self, node: NodeId) -> Vec<(String, NodeId)> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.link.is_some())
            .map(|(i, _)| NodeId(i as u64))
            .filter(|&link| self.through(link) == Some(node))
            .map(|link| ("target".to_string(), link))
            .collect()
    }

    /// A file entry's content: its text, or its bytes where it is
    /// no text under the mount's rule.
    ///
    /// A member whose content cannot be read, because the reader
    /// does not read its encryption or its packing, has the value
    /// null, and READING, the warning, names it with the reason (the
    /// user's ruling of 2026-12-21, lang's L28). It was listed and
    /// answered null with nothing said. The member is named by its
    /// path in the archive, the one name it has, and told of once a
    /// run. A member past the bound on its size is refused where it
    /// is read, and nothing more is said of it here.
    ///
    /// A symbolic link answers what the file it names answers.
    fn default_value(&self, node: NodeId) -> Option<Value> {
        let Some(node) = self.through(node) else {
            // A symbolic link that leads to nothing in the archive
            // has no value, and READING says so in the link's own
            // words, as the composing layer does where a path enters
            // it (lang's reading of the ruling of READING,
            // 2026-12-23). It read null with no word.
            if let Some(points_at) = self.link_to_nothing(node) {
                let at = quarb::name_path(self, node);
                quarb::warn_once_from_source(
                    quarb::diagnostic::READING,
                    &at,
                    &format!("'{at}' "),
                    &format!(
                        "is a symbolic link to nothing (it points at '{points_at}'); its value \
                         is null"
                    ),
                );
            }
            return None;
        };
        let entry = self.nodes[node.0 as usize].entry?;
        match self.value_of(entry) {
            Ok(value) => value,
            Err(Unread::Why(why)) => {
                let at = quarb::name_path(self, node);
                quarb::warn_once_from_source(
                    quarb::diagnostic::READING,
                    &at,
                    &format!("'{at}' "),
                    &format!("could not be read: {why}; its value is null"),
                );
                None
            }
            Err(Unread::Refused(_)) => None,
        }
    }

    /// The `:::` keys this adapter answers (`:meta` lists the ones
    /// a node answers).
    fn metadata_catalogue(&self) -> &'static [&'static str] {
        &[
            "size",
            "is-dir",
            "is-file",
            "modified",
            "extension",
            "mode",
            "permissions",
            "encoding",
            "compressed",
        ]
    }

    /// An entry has no `::` properties of its own (its content, when
    /// it grafts, has them, and data wins), so the adapter's fields
    /// mirror as data properties where no conflict is possible (the
    /// user's mirroring rule, ruling #29): `::size` and
    /// `::compressed` on an entry, `::n-entries` on the root, as the
    /// file system mirrors `::size`.
    ///
    /// And what the file system mirrors of a file a member mirrors
    /// too: `::extension`, `::modified`, `::is-dir`, `::is-file`,
    /// `::mode`, `::permissions`.
    fn aliased_metadata(&self, _node: NodeId) -> &'static [&'static str] {
        &[
            "size",
            "modified",
            "extension",
            "is-dir",
            "is-file",
            "mode",
            "permissions",
            "compressed",
            "n-entries",
        ]
    }

    /// `:::size`, `:::compressed` (zip), `:::n-entries` (root), and
    /// what a file of a directory answers: `:::extension`,
    /// `:::is-dir`, `:::is-file`, and of `:::modified`, `:::mode` and
    /// `:::permissions` what the archive stores (a time as an
    /// instant, a Unix mode). A member has no pathname, so
    /// `:::fspath` answers none.
    ///
    /// A symbolic link answers of the node it names, as a file
    /// system's does, and nothing where it names nothing. Its
    /// extension is its own name's.
    fn metadata(&self, node: NodeId, key: &str) -> Option<Value> {
        // A member whose content is there and cannot be read, encrypted
        // or packed in a way this reader does not unpack: such a node
        // has no digest ([`quarb::adapter::CONTENT_UNREAD`]). The
        // member is read to learn it, as its value's read does.
        if key == quarb::adapter::CONTENT_UNREAD {
            return self.member_unread(node).map(|_| Value::Bool(true));
        }
        let own = &self.nodes[node.0 as usize];
        let n = &self.nodes[self.through(node)?.0 as usize];
        if matches!(key, "encoding" | "replaced")
            && let Some(entry) = n.entry
        {
            // The decoding record for a member read as text
            // (reading it if it has not been).
            if self.records.borrow()[entry].is_none() {
                self.content(entry)?;
            }
            let records = self.records.borrow();
            let (enc, replaced) = records[entry].as_ref()?;
            return Some(match key {
                "encoding" => Value::Str(enc.clone()),
                _ => Value::Int(*replaced as i64),
            });
        }
        match key {
            "size" => n.size.map(Value::bytes),
            "compressed" => n.compressed.map(Value::bytes),
            "n-entries" if node.0 == 0 => Some(Value::Int(self.nodes.len() as i64 - 1)),
            "is-dir" => Some(Value::Bool(n.entry.is_none())),
            "is-file" => Some(Value::Bool(n.entry.is_some())),
            "extension" => Path::new(&own.name)
                .extension()
                .map(|e| Value::Str(e.to_string_lossy().into_owned())),
            // an epoch, a point of the timeline, as a file's time is
            "modified" => n.modified.map(|(secs, nanos)| Value::Instant {
                secs,
                nanos,
                offset_min: Some(0),
                calendar: Default::default(),
            }),
            "mode" => n.mode.map(|m| Value::Int(i64::from(m))),
            "permissions" => n.mode.map(|m| Value::Str(format!("{:o}", m & 0o7777))),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stream that fails while a member is unpacked is told of in
    /// words, never in the debug print the LZMA library hands over.
    #[test]
    fn a_failed_stream_is_told_in_words() {
        use lzma_rs::error::Error as E;
        let told = |e: std::io::Error| member_not_unpacked(&e);
        // the library's words, out of the print around them
        assert_eq!(
            told(E::LzmaError("LZ distance 9 is beyond output size 0".into()).into()),
            "its packing could not be undone: LZ distance 9 is beyond output size 0"
        );
        assert_eq!(
            told(E::XzError("Invalid footer CRC32".into()).into()),
            "its packing could not be undone: Invalid footer CRC32"
        );
        // a print that holds an I/O error and no words of its own
        let cut = || std::io::Error::from(std::io::ErrorKind::UnexpectedEof);
        for e in [E::IoError(cut()), E::HeaderTooShort(cut())] {
            assert_eq!(
                told(e.into()),
                "its packing could not be undone: the packed data ends early or is damaged"
            );
        }
        // another reader's words are a sentence already
        assert_eq!(
            told(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "corrupt deflate stream"
            )),
            "its packing could not be undone: corrupt deflate stream"
        );
    }

    /// The bound of a member read into memory is on what is read:
    /// a reader that gives more than its room is refused whatever a
    /// header said of it, and one that fits is whole.
    #[test]
    fn a_member_is_bounded_by_what_is_read() {
        let data = vec![7u8; 4096];
        let fits = read_bounded(&mut data.as_slice(), 4096).unwrap();
        assert_eq!(fits.map(|b| b.len()), Some(4096));
        assert!(read_bounded(&mut data.as_slice(), 4095).unwrap().is_none());
        assert!(read_bounded(&mut data.as_slice(), 0).unwrap().is_none());
        let empty: &[u8] = &[];
        assert_eq!(
            read_bounded(&mut { empty }, 0).unwrap().map(|b| b.len()),
            Some(0)
        );
        // an endless reader is cut one byte past its room
        assert!(
            read_bounded(&mut std::io::repeat(0), 1 << 16)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn normalize_drops_dot_and_dotdot_segments() {
        assert_eq!(normalize("./"), "");
        assert_eq!(normalize("./a.txt"), "a.txt");
        assert_eq!(normalize("./word/document.xml"), "word/document.xml");
        assert_eq!(normalize("word/document.xml"), "word/document.xml");
        assert_eq!(normalize("a/./b"), "a/b");
        assert_eq!(normalize("a/../b"), "b");
        assert_eq!(normalize("../x"), "x");
    }

    /// A member named twice is one node, the later member's, and a
    /// member whose path comes to nothing is none (the review of
    /// 2026-11-23): a tar listed `x.json` twice where a zip lists it
    /// once, and `d/..` was a child of the root with no name.
    #[test]
    fn a_repeated_member_is_one_node_and_an_empty_path_none() {
        let mut b = TreeBuilder::new();
        b.file("x.json", 0, Some(3), None);
        b.file("d/y.json", 1, Some(4), None);
        b.file("./x.json", 2, Some(5), None);
        b.file("d/..", 3, Some(0), None);
        b.file("..", 4, Some(0), None);
        let root = &b.nodes[0];
        let names: Vec<&str> = root
            .children
            .iter()
            .map(|c| b.nodes[c.0 as usize].name.as_str())
            .collect();
        assert_eq!(names, ["x.json", "d"]);
        let x = &b.nodes[root.children[0].0 as usize];
        assert_eq!((x.entry, x.size), (Some(2), Some(5)));
        assert!(b.nodes.iter().skip(1).all(|n| !n.name.is_empty()));
    }

    /// A member named as a directory that other members stand under
    /// is one node in either order: the file, with those members its
    /// children. `d` after `d/y.json` made a second node of the name
    /// (the review of 2026-12-17, adapters W9).
    #[test]
    fn a_member_named_as_a_directory_is_one_node_in_either_order() {
        let names = |b: &TreeBuilder, of: usize| -> Vec<String> {
            b.nodes[of]
                .children
                .iter()
                .map(|c| b.nodes[c.0 as usize].name.clone())
                .collect()
        };
        // the members under it first
        let mut b = TreeBuilder::new();
        b.file("d/y.json", 0, Some(4), None);
        b.file("d", 1, Some(9), None);
        assert_eq!(names(&b, 0), ["d"]);
        let d = b.nodes[0].children[0].0 as usize;
        assert_eq!((b.nodes[d].entry, b.nodes[d].size), (Some(1), Some(9)));
        assert_eq!(names(&b, d), ["y.json"]);
        // the file first, as before
        let mut b = TreeBuilder::new();
        b.file("f", 0, Some(9), None);
        b.file("f/under.txt", 1, Some(4), None);
        assert_eq!(names(&b, 0), ["f"]);
        let f = b.nodes[0].children[0].0 as usize;
        assert_eq!((b.nodes[f].entry, b.nodes[f].size), (Some(0), Some(9)));
        assert_eq!(names(&b, f), ["under.txt"]);
    }

    #[test]
    fn dot_prefixed_tar_entries_land_under_root() {
        // GNU tar (`tar -c -C dir .`) stores `./` and `./a.txt`;
        // no spurious `.` node must be interned, and the file must
        // hang directly off the root as it does for the equal zip.
        let mut b = TreeBuilder::new();
        b.dir("./");
        b.file("./a.txt", 0, Some(3), None);
        let root = &b.nodes[0];
        assert_eq!(root.children.len(), 1);
        let child = &b.nodes[root.children[0].0 as usize];
        assert_eq!(child.name, "a.txt");
        assert_eq!(child.parent, Some(NodeId(0)));
        assert!(b.nodes.iter().all(|n| n.name != "."));
    }
}

#[cfg(test)]
mod xz_tests {
    use super::xz_uncompressed_size;

    #[test]
    fn the_xz_index_declares_the_uncompressed_size() {
        let plain: Vec<u8> = b"Sing, goddess, the wrath. ".repeat(2000);
        let mut xz = Vec::new();
        lzma_rs::xz_compress(&mut std::io::Cursor::new(&plain), &mut xz).unwrap();
        assert_eq!(xz_uncompressed_size(&xz), Some(plain.len() as u64));
        assert_eq!(xz_uncompressed_size(b"not xz at all"), None);
        // Two concatenated streams add up.
        let mut twice = xz.clone();
        twice.extend_from_slice(&xz);
        assert_eq!(xz_uncompressed_size(&twice), Some(2 * plain.len() as u64));
    }

    /// A 7z that does not open says so in a sentence: the library
    /// prints its errors as their debug form, and the open handed
    /// that on (`UnsupportedCompressionMethod("ZSTD")`, `Io(Error {
    /// kind: UnexpectedEof, message: "failed to fill whole buffer"
    /// }, "")`).
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_7z_that_does_not_open_says_so_in_a_sentence() {
        use sevenz_rust::Error as E;
        let said = |e: E| super::seven_z(e).to_string();
        let unpacks = "which this reader does not unpack; it unpacks LZMA, LZMA2, zstd and members \
                       stored as they are";
        assert_eq!(
            said(E::UnsupportedCompressionMethod("BZIP2".into())),
            format!("archive: 7z: a member is packed with bzip2, {unpacks}")
        );
        assert_eq!(
            said(E::UnsupportedCompressionMethod("[3, 4, 1]".into())),
            format!("archive: 7z: a member is packed with PPMd, {unpacks}")
        );
        let end = || {
            std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "failed to fill whole buffer",
            )
        };
        assert_eq!(
            said(E::Io(end(), "".into())),
            "archive: the file is cut short: the 7z ends before its header says"
        );
        assert_eq!(
            said(E::PasswordRequired),
            "archive: 7z: the archive is encrypted, and this reader takes no password"
        );
    }
}
