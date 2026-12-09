//! Writing: the files a result names, checked and packed.
//!
//! A query writes nothing. A tool may write what a result holds
//! (spec: materialization), and where the result's records name
//! files it writes one file for each: a record with the fields
//! `path` and `content`, which `| file(PATH)` makes and a hand may
//! build (the user's ruling of 2026-12-03). The content is a text,
//! written as UTF-8, or base64 where the record says so with
//! `encoding = "base64"`, or bytes, written as they are.
//!
//! [`files`] reads the records and refuses what cannot be written
//! safely or at all; [`pack`] puts the files into one archive, a
//! tar, a gzipped tar or a zip. `qua --save NAME` and the browser
//! build's download are the two callers, so the two write the same
//! bytes for the same result.

use quarb::Value;
use std::collections::HashMap;
use std::io::Write as _;

/// A file to be written: its path under the archive or the directory,
/// its parts separated by `/`, and its bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileOut {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// The archive a name asks for by its extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Packing {
    Tar,
    TarGz,
    Zip,
}

impl Packing {
    /// `.tar.gz` and `.tgz`, `.tar`, `.zip`, in any case; `None`
    /// for another name.
    pub fn of_name(name: &str) -> Option<Packing> {
        let name = name.to_ascii_lowercase();
        if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
            Some(Packing::TarGz)
        } else if name.ends_with(".tar") {
            Some(Packing::Tar)
        } else if name.ends_with(".zip") {
            Some(Packing::Zip)
        } else {
            None
        }
    }
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Str(_) => "a text",
        Value::Bytes(_) => "bytes",
        Value::Int(_) | Value::Float(_) => "a number",
        Value::Bool(_) => "a truth value",
        Value::List(_) => "a list",
        Value::Record(_) => "a record",
        Value::Table(_) => "a table",
        _ => "a value of another kind",
    }
}

/// The path as it is written: `./` dropped. Refused: an empty path,
/// an absolute one, one with `..`, with a backslash, with an empty
/// part, and one that ends in `/`. Every one of them either names
/// no file or names a place outside the archive or the directory.
fn clean_path(path: &str) -> Result<String, &'static str> {
    if path.is_empty() {
        return Err("is empty");
    }
    if path.contains('\0') {
        return Err("holds a NUL character");
    }
    if path.contains('\\') {
        return Err("holds a backslash: the parts of a path are separated by '/'");
    }
    if path.starts_with('/') {
        return Err("is absolute: a file is written under the archive or the directory");
    }
    if path.ends_with('/') {
        return Err("ends in '/': it names a directory and no file");
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" => return Err("holds an empty part ('//')"),
            "." => {}
            ".." => return Err("holds '..': a file is written under the archive or the directory"),
            part => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err("names no file");
    }
    Ok(parts.join("/"))
}

/// The files a result's values name, in the result's order. Every
/// value must be a record with the fields `path` and `content`,
/// both texts; `encoding = "base64"` says the content is base64 of
/// the file's bytes. Refused, naming the result by its ordinal and
/// its path: a value that is no such record, a path [`clean_path`]
/// refuses, the same path twice, and a path that is both a file and
/// the directory of another.
pub fn files(values: &[Value]) -> Result<Vec<FileOut>, String> {
    let mut out: Vec<FileOut> = Vec::with_capacity(values.len());
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (i, v) in values.iter().enumerate() {
        let n = i + 1;
        let Value::Record(r) = v else {
            return Err(format!(
                "result {n} is {}: a file is a record with the fields 'path' and 'content' \
                 ('| file(PATH)' makes one)",
                kind(v)
            ));
        };
        let written = match r.get("path") {
            Some(Value::Str(p)) => p,
            Some(other) => {
                return Err(format!(
                    "result {n}: the path is {}, and a file's path is a text",
                    kind(other)
                ));
            }
            None => {
                return Err(format!(
                    "result {n} is a record without the field 'path': a file is a record with \
                     the fields 'path' and 'content' ('| file(PATH)' makes one)"
                ));
            }
        };
        // a text, written as UTF-8, or bytes, written as they are
        let content: &[u8] = match r.get("content") {
            Some(Value::Str(c)) => c.as_bytes(),
            Some(Value::Bytes(b)) => b,
            Some(other) => {
                return Err(format!(
                    "result {n} ({written:?}): the content is {}, and a file's content is a \
                     text or bytes",
                    kind(other)
                ));
            }
            None => {
                return Err(format!(
                    "result {n} ({written:?}) is a record without the field 'content': a file is \
                     a record with the fields 'path' and 'content' ('| file(PATH)' makes one)"
                ));
            }
        };
        let bytes = match r.get("encoding") {
            None | Some(Value::Null) => content.to_vec(),
            Some(Value::Str(e)) if e == "base64" => std::str::from_utf8(content)
                .ok()
                .and_then(quarb::base64_decode)
                .ok_or_else(|| {
                    format!(
                        "result {n} ({written:?}): the content is declared base64 and is not \
                         written in it"
                    )
                })?,
            Some(other) => {
                return Err(format!(
                    "result {n} ({written:?}): the encoding {other} is not read: a content is a \
                     text, or base64 under encoding = \"base64\""
                ));
            }
        };
        let path =
            clean_path(written).map_err(|why| format!("result {n}: the path {written:?} {why}"))?;
        if let Some(first) = seen.insert(path.clone(), n) {
            return Err(format!(
                "results {first} and {n} name the same file {path:?}"
            ));
        }
        out.push(FileOut { path, bytes });
    }
    // a path that is a file and another file's directory
    for f in &out {
        let mut at = 0;
        while let Some(slash) = f.path[at..].find('/') {
            let directory = &f.path[..at + slash];
            if let Some(n) = seen.get(directory) {
                return Err(format!(
                    "result {n} names {directory:?} as a file, and {:?} is written under it as a \
                     directory",
                    f.path
                ));
            }
            at += slash + 1;
        }
    }
    Ok(out)
}

/// The files as one archive's bytes. Every member is a regular
/// file of mode 0644 stamped `mtime` (seconds since the epoch): the
/// run's instant, or 0 under a reproducible run, where the same
/// result then packs to the same bytes.
pub fn pack(files: &[FileOut], packing: Packing, mtime: u64) -> Result<Vec<u8>, String> {
    match packing {
        Packing::Tar => tar_bytes(files, mtime),
        Packing::TarGz => {
            let tar = tar_bytes(files, mtime)?;
            // no name and no clock of its own in the gzip header
            let mut gz = flate2::GzBuilder::new()
                .mtime(u32::try_from(mtime).unwrap_or(0))
                .write(Vec::new(), flate2::Compression::default());
            gz.write_all(&tar).map_err(|e| format!("gzip: {e}"))?;
            gz.finish().map_err(|e| format!("gzip: {e}"))
        }
        Packing::Zip => zip_bytes(files, mtime),
    }
}

fn tar_bytes(files: &[FileOut], mtime: u64) -> Result<Vec<u8>, String> {
    let mut tar = tar::Builder::new(Vec::new());
    for f in files {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(f.bytes.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(mtime);
        tar.append_data(&mut header, &f.path, &f.bytes[..])
            .map_err(|e| format!("tar: {}: {e}", f.path))?;
    }
    tar.into_inner().map_err(|e| format!("tar: {e}"))
}

/// The civil date and time of `secs` since the epoch, in UTC, as a
/// zip's stamp. A zip counts from 1980: an earlier instant (the 0 of
/// a reproducible run) is its first day.
fn zip_stamp(secs: u64) -> zip::DateTime {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // days since 1970-01-01 to a civil date (Howard Hinnant's
    // algorithm, the proleptic Gregorian calendar)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    zip::DateTime::from_date_and_time(
        u16::try_from(year).unwrap_or(0),
        month as u8,
        day as u8,
        (rem / 3_600) as u8,
        (rem % 3_600 / 60) as u8,
        (rem % 60) as u8,
    )
    .unwrap_or_default()
}

fn zip_bytes(files: &[FileOut], mtime: u64) -> Result<Vec<u8>, String> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o644)
        .last_modified_time(zip_stamp(mtime));
    for f in files {
        zip.start_file(f.path.as_str(), options)
            .map_err(|e| format!("zip: {}: {e}", f.path))?;
        zip.write_all(&f.bytes)
            .map_err(|e| format!("zip: {}: {e}", f.path))?;
    }
    zip.finish()
        .map(std::io::Cursor::into_inner)
        .map_err(|e| format!("zip: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, content: &str) -> Value {
        Value::record(vec![
            ("path".to_string(), Value::Str(path.to_string())),
            ("content".to_string(), Value::Str(content.to_string())),
        ])
    }

    #[test]
    fn a_name_asks_for_its_archive() {
        assert_eq!(Packing::of_name("site.tar.gz"), Some(Packing::TarGz));
        assert_eq!(Packing::of_name("SITE.TGZ"), Some(Packing::TarGz));
        assert_eq!(Packing::of_name("site.tar"), Some(Packing::Tar));
        assert_eq!(Packing::of_name("site.zip"), Some(Packing::Zip));
        assert_eq!(Packing::of_name("site.db"), None);
        assert_eq!(Packing::of_name("site.gz"), None);
    }

    #[test]
    fn records_name_files() {
        let got = files(&[
            file("./inferno/canto-1.md", "Nel mezzo"),
            file("paradiso.md", ""),
            Value::record(vec![
                ("path".to_string(), Value::Str("seal.bin".to_string())),
                ("content".to_string(), Value::Str("AAEC/w==".to_string())),
                ("encoding".to_string(), Value::Str("base64".to_string())),
            ]),
        ])
        .unwrap();
        assert_eq!(
            got,
            [
                FileOut {
                    path: "inferno/canto-1.md".to_string(),
                    bytes: b"Nel mezzo".to_vec()
                },
                FileOut {
                    path: "paradiso.md".to_string(),
                    bytes: Vec::new()
                },
                FileOut {
                    path: "seal.bin".to_string(),
                    bytes: vec![0, 1, 2, 255]
                },
            ]
        );
        assert_eq!(files(&[]).unwrap(), []);
    }

    /// A content that is bytes is written as it is (spec: Bytes).
    #[test]
    fn bytes_are_a_files_content() {
        let got = files(&[Value::record(vec![
            ("path".to_string(), Value::Str("seal.bin".to_string())),
            ("content".to_string(), Value::bin(vec![0u8, 1, 2, 255])),
        ])])
        .unwrap();
        assert_eq!(
            got,
            [FileOut {
                path: "seal.bin".to_string(),
                bytes: vec![0, 1, 2, 255]
            }]
        );
    }

    #[test]
    fn what_is_no_file_is_refused() {
        let refused = |values: &[Value]| files(values).unwrap_err();
        assert_eq!(
            refused(&[Value::Str("Nel mezzo".to_string())]),
            "result 1 is a text: a file is a record with the fields 'path' and 'content' \
             ('| file(PATH)' makes one)"
        );
        assert_eq!(
            refused(&[file("a.md", "x"), Value::Null]),
            "result 2 is null: a file is a record with the fields 'path' and 'content' \
             ('| file(PATH)' makes one)"
        );
        assert!(
            refused(&[Value::record(vec![(
                "path".to_string(),
                Value::Str("a.md".to_string())
            )])])
            .starts_with("result 1 (\"a.md\") is a record without the field 'content'")
        );
        assert!(
            refused(&[Value::record(vec![(
                "content".to_string(),
                Value::Str("x".to_string())
            )])])
            .starts_with("result 1 is a record without the field 'path'")
        );
        assert_eq!(
            refused(&[Value::record(vec![
                ("path".to_string(), Value::Str("a.md".to_string())),
                ("content".to_string(), Value::Int(7)),
            ])]),
            "result 1 (\"a.md\"): the content is a number, and a file's content is a text or \
             bytes"
        );
        for (path, why) in [
            ("/etc/passwd", "is absolute"),
            ("../up.md", "holds '..'"),
            ("a/../../up.md", "holds '..'"),
            ("a\\b.md", "holds a backslash"),
            ("a//b.md", "holds an empty part"),
            ("a/", "ends in '/'"),
            ("", "is empty"),
            (".", "names no file"),
        ] {
            let said = refused(&[file(path, "x")]);
            assert!(
                said.starts_with(&format!("result 1: the path {path:?} {why}")),
                "{path}: {said}"
            );
        }
        assert_eq!(
            refused(&[file("a.md", "x"), file("b.md", "y"), file("./a.md", "z")]),
            "results 1 and 3 name the same file \"a.md\""
        );
        assert_eq!(
            refused(&[file("a", "x"), file("a/b.md", "y")]),
            "result 1 names \"a\" as a file, and \"a/b.md\" is written under it as a directory"
        );
        assert!(
            refused(&[Value::record(vec![
                ("path".to_string(), Value::Str("s.bin".to_string())),
                ("content".to_string(), Value::Str("not base64!".to_string())),
                ("encoding".to_string(), Value::Str("base64".to_string())),
            ])])
            .starts_with("result 1 (\"s.bin\"): the content is declared base64")
        );
        assert!(
            refused(&[Value::record(vec![
                ("path".to_string(), Value::Str("s.bin".to_string())),
                ("content".to_string(), Value::Str("00".to_string())),
                ("encoding".to_string(), Value::Str("hex".to_string())),
            ])])
            .starts_with("result 1 (\"s.bin\"): the encoding hex is not read")
        );
    }

    #[test]
    fn a_reproducible_run_packs_the_same_bytes() {
        let fs = files(&[file("a/b.md", "one"), file("c.md", "two")]).unwrap();
        for packing in [Packing::Tar, Packing::TarGz, Packing::Zip] {
            assert_eq!(
                pack(&fs, packing, 0).unwrap(),
                pack(&fs, packing, 0).unwrap(),
                "{packing:?}"
            );
        }
    }

    #[test]
    fn a_zip_counts_from_1980() {
        let stamp = zip_stamp(1_764_747_000); // 2025-12-03 07:30:00 UTC
        assert_eq!(
            (
                stamp.year(),
                stamp.month(),
                stamp.day(),
                stamp.hour(),
                stamp.minute()
            ),
            (2025, 12, 3, 7, 30)
        );
        let first = zip_stamp(0);
        assert_eq!((first.year(), first.month(), first.day()), (1980, 1, 1));
    }
}
