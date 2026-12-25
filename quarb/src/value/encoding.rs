//! Hashing and binary-to-text encodings for the standard library:
//! SHA-256 (FIPS 180-4, hand-rolled — the one hash the stdlib
//! promises) and RFC 4648 base64 / base64url.

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// SHA-256 (FIPS 180-4) fed in pieces: the engine's one
/// implementation. A text that is written a piece at a time, a
/// node's record with a property's value among the pieces (spec:
/// Digests), is hashed as it is written, and no copy of a message is
/// made to pad it: the last block is the only one that is held.
pub(crate) struct Sha256 {
    state: [u32; 8],
    /// The bytes of the block that is not full yet.
    block: [u8; 64],
    held: usize,
    /// The bytes fed so far.
    length: u64,
}

impl Sha256 {
    pub(crate) fn new() -> Sha256 {
        Sha256 {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            block: [0; 64],
            held: 0,
            length: 0,
        }
    }

    /// Hash `data` after what was fed before.
    pub(crate) fn feed(&mut self, mut data: &[u8]) {
        self.length = self.length.wrapping_add(data.len() as u64);
        if self.held > 0 {
            let take = (64 - self.held).min(data.len());
            self.block[self.held..self.held + take].copy_from_slice(&data[..take]);
            self.held += take;
            data = &data[take..];
            if self.held < 64 {
                return;
            }
            let block = self.block;
            Sha256::compress(&mut self.state, &block);
            self.held = 0;
        }
        let mut blocks = data.chunks_exact(64);
        for block in &mut blocks {
            Sha256::compress(&mut self.state, block);
        }
        let rest = blocks.remainder();
        self.block[..rest.len()].copy_from_slice(rest);
        self.held = rest.len();
    }

    /// The digest of everything fed, as 32 raw bytes.
    pub(crate) fn finish(mut self) -> [u8; 32] {
        let bits = self.length.wrapping_mul(8);
        // one bit, then zeros up to the eight bytes of the length
        let mut pad = [0u8; 64];
        pad[0] = 0x80;
        let zeros = if self.held < 56 {
            56 - self.held
        } else {
            120 - self.held
        };
        self.feed(&pad[..zeros]);
        self.feed(&bits.to_be_bytes());
        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(state: &mut [u32; 8], block: &[u8]) {
        let mut w = [0u32; 64];
        for (i, c) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (word, add) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *word = word.wrapping_add(add);
        }
    }
}

/// The SHA-256 digest of `data`, as 32 raw bytes (FIPS 180-4).
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.feed(data);
    hasher.finish()
}

/// The SHA-256 digest of `data`, as lowercase hex.
pub fn sha256_hex(data: &[u8]) -> String {
    sha256(data).iter().map(|b| format!("{b:02x}")).collect()
}

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const B64URL: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn b64_with(data: &[u8], alphabet: &[u8], pad: bool) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        let idx = [(n >> 18) & 63, (n >> 12) & 63, (n >> 6) & 63, n & 63];
        let keep = chunk.len() + 1;
        for (i, &ix) in idx.iter().enumerate() {
            if i < keep {
                out.push(alphabet[ix as usize] as char);
            } else if pad {
                out.push('=');
            }
        }
    }
    out
}

/// RFC 4648 base64, padded.
pub fn base64(data: &[u8]) -> String {
    b64_with(data, B64, true)
}

/// RFC 4648 §5 URL-safe base64, unpadded (the JWT convention).
pub fn base64url(data: &[u8]) -> String {
    b64_with(data, B64URL, false)
}

/// RFC 4648 base64 decoding (standard alphabet, padding and
/// whitespace tolerated). `None` on any other character.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut acc: u32 = 0;
    let mut bits = 0;
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

const B32: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// RFC 4648 base32, padded.
pub fn base32(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(5) * 8);
    for chunk in data.chunks(5) {
        let mut buf = [0u8; 5];
        buf[..chunk.len()].copy_from_slice(chunk);
        let n = u64::from_be_bytes([0, 0, 0, buf[0], buf[1], buf[2], buf[3], buf[4]]);
        // 8 output symbols per 5 input bytes; a partial chunk of
        // 1/2/3/4 bytes keeps 2/4/5/7 symbols.
        let keep = [0, 2, 4, 5, 7, 8][chunk.len()];
        for i in 0..8 {
            if i < keep {
                let ix = ((n >> (35 - 5 * i)) & 31) as usize;
                out.push(B32[ix] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

const CROCKFORD: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Crockford's Base32: the RFC 4648 bit layout with Crockford's
/// alphabet (no I, L, O, U — the human-transcription set, as in
/// ULIDs), unpadded.
pub fn crockford32(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(5) * 8);
    for chunk in data.chunks(5) {
        let mut buf = [0u8; 5];
        buf[..chunk.len()].copy_from_slice(chunk);
        let n = u64::from_be_bytes([0, 0, 0, buf[0], buf[1], buf[2], buf[3], buf[4]]);
        let keep = [0, 2, 4, 5, 7, 8][chunk.len()];
        for i in 0..keep {
            let ix = ((n >> (35 - 5 * i)) & 31) as usize;
            out.push(CROCKFORD[ix] as char);
        }
    }
    out
}

/// Lowercase hex.
pub fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

/// Decode one of the reversible encodings (base64, base64url,
/// base32, crockford32, hex) back to bytes. Returns `None` on
/// malformed input; each scheme accepts its lenient conventions.
pub fn decode(scheme: &str, s: &str) -> Option<Vec<u8>> {
    match scheme {
        "base64" | "base64url" => decode_base64(s),
        "base32" => decode_base32(s, false),
        "crockford32" => decode_base32(s, true),
        "hex" => decode_hex(s),
        _ => None,
    }
}

/// Whether a scheme name can be decoded (`sha256` cannot — a
/// digest is one-way). The parser uses this to reject `dec(...)`
/// of a non-reversible scheme.
pub fn is_decodable(scheme: &str) -> bool {
    matches!(
        scheme,
        "base64" | "base64url" | "base32" | "crockford32" | "hex"
    )
}

fn b64_val(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

// Both base64 alphabets, padding and whitespace tolerated.
fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let syms: Vec<u8> = s
        .bytes()
        .filter(|&c| c != b'=' && !c.is_ascii_whitespace())
        .collect();
    let mut out = Vec::with_capacity(syms.len() * 3 / 4);
    for chunk in syms.chunks(4) {
        // A trailing quantum of a single symbol carries fewer than
        // 8 bits — no encoder emits it; reject rather than drop it.
        if chunk.len() == 1 {
            return None;
        }
        let mut acc = 0u32;
        for &c in chunk {
            acc = (acc << 6) | b64_val(c)? as u32;
        }
        // A trailing chunk of k symbols carries k-1 bytes.
        acc <<= 6 * (4 - chunk.len());
        let bytes = chunk.len().saturating_sub(1);
        for i in 0..bytes {
            out.push((acc >> (16 - 8 * i)) as u8);
        }
    }
    Some(out)
}

fn b32_val(c: u8, crockford: bool) -> Option<u8> {
    let c = c.to_ascii_uppercase();
    if crockford {
        match c {
            b'0' | b'O' => Some(0),
            b'1' | b'I' | b'L' => Some(1),
            b'2'..=b'9' => Some(c - b'0'),
            // A-Z minus I L O U, in value order.
            _ => CROCKFORD.iter().position(|&x| x == c).map(|p| p as u8),
        }
    } else {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'2'..=b'7' => Some(c - b'2' + 26),
            _ => None,
        }
    }
}

// RFC 4648 base32 and Crockford; padding, whitespace, and (for
// Crockford) hyphens tolerated.
fn decode_base32(s: &str, crockford: bool) -> Option<Vec<u8>> {
    let syms: Vec<u8> = s
        .bytes()
        .filter(|&c| c != b'=' && c != b'-' && !c.is_ascii_whitespace())
        .collect();
    // 1, 3, or 6 symbols past a full quantum encode fewer than 8
    // whole bits — no byte count produces them, so the input is
    // corrupt (the base64 decoder rejects its impossible length
    // the same way) rather than truncatable.
    if matches!(syms.len() % 8, 1 | 3 | 6) {
        return None;
    }
    let mut acc = 0u64;
    let mut bits = 0u32;
    let mut out = Vec::with_capacity(syms.len() * 5 / 8);
    for &c in &syms {
        acc = (acc << 5) | b32_val(c, crockford)? as u64;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let syms: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if syms.len() % 2 != 0 {
        return None;
    }
    syms.chunks(2)
        .map(|p| {
            let hi = (p[0] as char).to_digit(16)?;
            let lo = (p[1] as char).to_digit(16)?;
            Some((hi * 16 + lo) as u8)
        })
        .collect()
}

/// Parse JSON text into a [`Value`]: object → record (key order
/// preserved), array → list, and the scalars map directly. `None`
/// on malformed JSON — the decode(json) command nulls it.
#[cfg(feature = "decode-formats")]
pub fn json_to_value(text: &str) -> Option<crate::value::Value> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    Some(from_serde(&v))
}

/// Parse YAML text into a [`Value`] (the JSON data model applies).
/// A float that is no finite number, `.inf` and `.nan` in the
/// spellings YAML has for them, is that float, as a mount of the
/// same text has it (the user's ruling AS238 of 2026-12-10, which
/// names the notation: the docs session's reading). It was null.
#[cfg(feature = "decode-formats")]
pub fn yaml_to_value(text: &str) -> Option<crate::value::Value> {
    // (the one reader of YAML: what a mount of the same text reads,
    // a key written twice making the text no YAML. Read into the
    // parser's own value, which keeps such a float: the JSON value
    // it was read into has no number for one.)
    let v = crate::value::yaml::document_typed(text).ok()?;
    Some(from_yaml(v))
}

/// A YAML value as a [`Value`]: what [`from_serde`] makes of the
/// same document in the JSON value, a whole number past `i64` a
/// float there too, and a float that is no finite number kept.
#[cfg(feature = "decode-formats")]
fn from_yaml(v: serde_yaml_ng::Value) -> crate::value::Value {
    use crate::value::Value;
    use serde_yaml_ng::Value as Yaml;
    match v {
        Yaml::Null => Value::Null,
        Yaml::Bool(b) => Value::Bool(b),
        Yaml::Number(n) => n
            .as_i64()
            .map(Value::Int)
            .or_else(|| n.as_f64().map(Value::Float))
            .unwrap_or(Value::Null),
        Yaml::String(s) => Value::Str(s),
        Yaml::Sequence(items) => Value::list(items.into_iter().map(from_yaml).collect()),
        Yaml::Mapping(map) => Value::Record(
            map.into_iter()
                .map(|(k, v)| (crate::value::yaml::yaml_key_to_string(k), from_yaml(v)))
                .collect(),
        ),
        Yaml::Tagged(tagged) => from_yaml(tagged.value),
    }
}

/// Parse TOML text into a [`Value`]. Datetimes — which the toml
/// crate tunnels to foreign formats as a magic single-key map —
/// surface as the TOML mount reads them out of a file, so that the
/// notation has one reading (spec: Encodings and digests; the user's
/// ruling of 2026-12-23, L98: "(a) - make the time behavior
/// consistent, toml like the rest"): a date-time written with its
/// offset is an [`Value::Instant`], and a date-time, a date or a
/// time written with none is the text as it is written, which names
/// no moment. Never the `$__toml_private_datetime` record. Until
/// 0.80 a date-time and a date with no offset were instants here,
/// and texts at the mount. A float that is no finite
/// number, `inf` and `nan` under either sign, is that float, as a
/// mount of the same text has it (the user's ruling AS238 of
/// 2026-12-10, which names the notation: the docs session's
/// reading). It was null.
#[cfg(feature = "decode-formats")]
pub fn toml_to_value(text: &str) -> Option<crate::value::Value> {
    use serde::de::DeserializeSeed;
    TomlValue
        .deserialize(toml::Deserializer::parse(text).ok()?)
        .ok()
}

/// One value of a TOML document, read as the JSON value's own
/// reader read it and [`from_serde`] then made a [`Value`] of it
/// (a document went that way), but for the one thing that value
/// cannot write: a float that is no finite number is the float,
/// where it had null. Everything else is as it was, a whole number
/// past `i64` a float, one past `u64` the text's refusal, and a
/// date-time, which arrives as a table of one key, the crate's own
/// over the date-time's text: the instant that text reads as where
/// it says an offset, and the text where it says none.
#[cfg(feature = "decode-formats")]
struct TomlValue;

#[cfg(feature = "decode-formats")]
impl<'de> serde::de::DeserializeSeed<'de> for TomlValue {
    type Value = crate::value::Value;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_any(self)
    }
}

#[cfg(feature = "decode-formats")]
impl<'de> serde::de::Visitor<'de> for TomlValue {
    type Value = crate::value::Value;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a TOML value")
    }
    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
        Ok(crate::value::Value::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
        Ok(crate::value::Value::Int(v))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
        Ok(i64::try_from(v)
            .map(crate::value::Value::Int)
            .unwrap_or(crate::value::Value::Float(v as f64)))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
        Ok(crate::value::Value::Float(v))
    }
    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
        Ok(crate::value::Value::Str(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<Self::Value, E> {
        Ok(crate::value::Value::Str(v))
    }
    fn visit_seq<A: serde::de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = seq.next_element_seed(TomlValue)? {
            items.push(item);
        }
        Ok(crate::value::Value::list(items))
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        use crate::value::Value;
        let mut fields: Vec<(String, Value)> = Vec::new();
        while let Some(key) = map.next_key::<String>()? {
            fields.push((key, map.next_value_seed(TomlValue)?));
        }
        // a date-time, under the crate's own key: of the four kinds
        // the one whose text says an offset is an instant, as the
        // mount has it (quarb-json's `Kept::instant`), and the three
        // local forms are that text
        if let [(key, Value::Str(s))] = fields.as_slice()
            && key == "$__toml_private_datetime"
        {
            return Ok(match crate::temporal::parse_iso(s) {
                Some((secs, nanos, offset_min @ Some(_))) => Value::Instant {
                    secs,
                    nanos,
                    offset_min,
                    calendar: Default::default(),
                },
                _ => Value::Str(s.clone()),
            });
        }
        Ok(Value::Record(fields.into_iter().collect()))
    }
}

/// Parse XML text into a [`Value`], by a fixed convention: a
/// text-only element (no attributes, no child elements) is its
/// text; otherwise a record whose attributes are `@name` keys,
/// child elements their tag names (a tag repeated within one
/// parent collects into a list), and any non-whitespace text the
/// field under the empty name, where a node's default projection
/// stands in its record (spec: Value Commands, Encodings and
/// digests, "the element's own text under the empty name"; the
/// user's ruling of 2026-12-23 on IM44: "I believe the default
/// projection fits the value in HTML/XML better: %("@currency" =
/// "EUR"; "" = "12.50")"). Until 0.80 the text stood under `#text`.
/// `None` on malformed XML.
#[cfg(feature = "decode-formats")]
pub fn xml_to_value(text: &str) -> Option<crate::value::Value> {
    use quick_xml::Reader;
    use quick_xml::events::Event;
    let reader_ = Reader::from_str(text);
    let mut reader = reader_;

    // A frame per open element: its attribute/child fields (in
    // order) and accumulated text.
    struct Frame {
        fields: Vec<(String, crate::value::Value)>,
        text: String,
    }
    let mut stack: Vec<Frame> = vec![Frame {
        fields: Vec::new(),
        text: String::new(),
    }];

    let attrs = |e: &quick_xml::events::BytesStart| -> Vec<(String, crate::value::Value)> {
        let mut out = Vec::new();
        for a in e.attributes().flatten() {
            let key = String::from_utf8_lossy(a.key.as_ref()).into_owned();
            let val = a
                .unescape_value()
                .ok()
                .map(|v| v.into_owned())
                .unwrap_or_default();
            out.push((format!("@{key}"), crate::value::Value::Str(val)));
        }
        out
    };

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let mut f = Frame {
                    fields: Vec::new(),
                    text: String::new(),
                };
                f.fields.extend(attrs(&e));
                stack.push(f);
            }
            Ok(Event::Empty(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let a = attrs(&e);
                let v = if a.is_empty() {
                    crate::value::Value::Str(String::new())
                } else {
                    crate::value::Value::Record(a.into())
                };
                push_field(&mut stack.last_mut()?.fields, tag, v);
            }
            Ok(Event::Text(t)) => {
                let s = t.xml_content().ok()?;
                stack.last_mut()?.text.push_str(&s);
            }
            Ok(Event::CData(t)) => {
                stack
                    .last_mut()?
                    .text
                    .push_str(&String::from_utf8_lossy(t.as_ref()));
            }
            Ok(Event::GeneralRef(e)) => {
                let frame = stack.last_mut()?;
                if let Ok(Some(ch)) = e.resolve_char_ref() {
                    frame.text.push(ch);
                } else {
                    let name = e.decode().ok()?;
                    frame
                        .text
                        .push_str(quick_xml::escape::resolve_predefined_entity(&name)?);
                }
            }
            Ok(Event::End(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let frame = stack.pop()?;
                let v = frame_to_value(frame.fields, frame.text);
                push_field(&mut stack.last_mut()?.fields, tag, v);
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    // The document element is the lone field of the synthetic root.
    // Anything else is malformed: an element left open at EOF (the
    // stack still holds its frame), a second root, or stray text
    // outside the root — returning "the first root" would silently
    // drop content.
    if stack.len() != 1 {
        return None;
    }
    let root = stack.pop()?;
    if root.fields.len() > 1 || !root.text.trim().is_empty() {
        return None;
    }
    match root.fields.into_iter().next() {
        Some((_, v)) => Some(v),
        None => Some(crate::value::Value::Null),
    }
}

/// Fold an element's fields and text into its value.
#[cfg(feature = "decode-formats")]
fn frame_to_value(fields: Vec<(String, crate::value::Value)>, text: String) -> crate::value::Value {
    if fields.is_empty() {
        return crate::value::Value::Str(text);
    }
    let mut fields = fields;
    if !text.trim().is_empty() {
        fields.push((String::new(), crate::value::Value::Str(text)));
    }
    crate::value::Value::Record(fields.into())
}

/// Add `(key, value)` to a field list, collecting a repeated key
/// into a list (in document order).
#[cfg(feature = "decode-formats")]
fn push_field(
    fields: &mut Vec<(String, crate::value::Value)>,
    key: String,
    value: crate::value::Value,
) {
    if let Some((_, existing)) = fields.iter_mut().find(|(k, _)| *k == key) {
        match existing {
            crate::value::Value::List(items) => std::sync::Arc::make_mut(items).push(value),
            other => {
                let prev = std::mem::replace(other, crate::value::Value::Null);
                *other = crate::value::Value::list(vec![prev, value]);
            }
        }
    } else {
        fields.push((key, value));
    }
}

/// Whether `fmt` decodes a document into a structured value
/// (record/list) rather than the byte encodings' text.
pub fn is_structured_format(fmt: &str) -> bool {
    matches!(fmt, "json" | "yaml" | "toml" | "xml")
}

/// Whether the structured readings are compiled in (the
/// `decode-formats` feature).
pub fn structured_formats_available() -> bool {
    cfg!(feature = "decode-formats")
}

/// A JSON value as a [`Value`]. (A TOML document came this way too,
/// its date-time tunnel unwrapped here; it is read by a visitor of
/// its own now, [`TomlValue`], and a JSON document that holds the
/// crate's key is left alone, as it was.)
#[cfg(feature = "decode-formats")]
fn from_serde(v: &serde_json::Value) -> crate::value::Value {
    use crate::value::Value;
    match v {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => n
            .as_i64()
            .map(Value::Int)
            .or_else(|| n.as_f64().map(Value::Float))
            .unwrap_or(Value::Null),
        serde_json::Value::String(s) => Value::Str(s.clone()),
        serde_json::Value::Array(a) => Value::list(a.iter().map(from_serde).collect()),
        serde_json::Value::Object(o) => {
            Value::Record(o.iter().map(|(k, v)| (k.clone(), from_serde(v))).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_vectors() {
        // FIPS 180-4 / NIST test vectors.
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // the message of two blocks, and the million letters
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            sha256_hex(&vec![b'a'; 1_000_000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    /// A message fed in pieces answers as the message fed whole does:
    /// every length across three blocks, in pieces of every size that
    /// crosses a block's edge and the padding's. The whole of the 200
    /// bytes is held against the system's `sha256sum` of them.
    #[test]
    fn sha256_fed_in_pieces() {
        let data: Vec<u8> = (0..200u32).map(|i| (i * 7 + 3) as u8).collect();
        assert_eq!(
            sha256_hex(&data),
            "2c7e18c942ef065b526a2d4e5546283749cd3ddfb51d8fc71f42717363685f46"
        );
        for len in 0..=data.len() {
            let message = &data[..len];
            let whole = sha256(message);
            for piece in [1, 3, 55, 56, 63, 64, 65, 119, 120] {
                let mut hasher = Sha256::new();
                for chunk in message.chunks(piece) {
                    hasher.feed(chunk);
                }
                assert_eq!(hasher.finish(), whole, "{len} bytes, in pieces of {piece}");
            }
        }
    }

    #[test]
    fn base64_vectors() {
        // RFC 4648 §10.
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64url(b"fo"), "Zm8");
        // The url-safe alphabet: 0xfb 0xff encodes with - and _.
        assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
        assert_eq!(hex(b"quarb"), "7175617262");
        // RFC 4648 §10 base32 vectors.
        assert_eq!(base32(b""), "");
        assert_eq!(base32(b"f"), "MY======");
        assert_eq!(base32(b"fo"), "MZXQ====");
        assert_eq!(base32(b"foo"), "MZXW6===");
        assert_eq!(base32(b"foob"), "MZXW6YQ=");
        assert_eq!(base32(b"fooba"), "MZXW6YTB");
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI======");
        // Crockford: same bit layout, transcription-safe alphabet,
        // no padding.
        assert_eq!(crockford32(b"foobar"), "CSQPYRK1E8");
        assert_eq!(crockford32(b"f"), "CR");
        assert_eq!(crockford32(b""), "");
    }

    #[test]
    fn base32_dangling_symbol_rejected() {
        // 1, 3, or 6 symbols past a quantum encode no whole byte:
        // corrupt input, not truncatable (mirrors base64's rule).
        assert_eq!(decode_base32("A", false), None);
        assert_eq!(decode_base32("MZXW6YTBA", false), None);
        // Every legal length still decodes.
        assert_eq!(
            decode_base32("MZXQ====", false).as_deref(),
            Some(b"fo".as_slice())
        );
    }

    #[test]
    #[cfg(feature = "decode-formats")]
    fn toml_datetime_unwraps_typed() {
        use crate::value::Value;
        // The toml crate's private datetime tunnel must never leak
        // as a `$__toml_private_datetime` record: a date-time
        // written with its offset mints an Instant, and one written
        // with none, a date and a time stay their texts, as the
        // mount reads them.
        let v = toml_to_value("when = 1979-05-27T07:32:00Z\nn = 5").unwrap();
        let Value::Record(fields) = v else {
            panic!("expected a record");
        };
        let when = fields.iter().find(|(k, _)| k == "when").unwrap();
        assert!(matches!(when.1, Value::Instant { .. }), "got {:?}", when.1);
        for written in ["1979-05-27T07:32:00", "1979-05-27", "07:32:00"] {
            let v = toml_to_value(&format!("t = {written}")).unwrap();
            let Value::Record(fields) = v else {
                panic!("expected a record");
            };
            assert_eq!(fields[0].1, Value::Str(written.into()));
        }
    }

    /// `decode(yaml)` and `decode(toml)` keep a float that is no
    /// finite number (the user's ruling AS238 of 2026-12-10: it was
    /// null in both), in a mapping, in a list and under a table.
    #[test]
    #[cfg(feature = "decode-formats")]
    fn yaml_and_toml_keep_a_float_that_is_no_finite_number() {
        use crate::value::Value;
        let floats = |v: Option<Value>| -> Vec<f64> {
            let Some(Value::List(items)) = v else {
                panic!("no list: {v:?}");
            };
            items
                .iter()
                .map(|item| match item {
                    Value::Float(f) => *f,
                    other => panic!("no float: {other:?}"),
                })
                .collect()
        };
        let read = floats(yaml_to_value("[.inf, -.inf, .nan, 1.5]"));
        assert_eq!(read[..2], [f64::INFINITY, f64::NEG_INFINITY]);
        assert!(read[2].is_nan());
        assert_eq!(read[3], 1.5);
        let Some(Value::Record(fields)) = toml_to_value("v = [inf, -inf, nan, 1.5]") else {
            panic!("no record");
        };
        let read = floats(Some(fields[0].1.clone()));
        assert_eq!(read[..2], [f64::INFINITY, f64::NEG_INFINITY]);
        assert!(read[2].is_nan());
        assert_eq!(read[3], 1.5);
    }

    /// A document that holds no such float reads as it did, through
    /// the JSON value: the keys in their order, a whole number past
    /// `i64` a float, minus zero, and a text that is refused null
    /// still. (A TOML date-time is held apart, in
    /// `toml_datetime_unwraps_typed` and in tests/decode_floats.rs:
    /// the JSON value has it as the crate's table.)
    #[test]
    #[cfg(feature = "decode-formats")]
    fn yaml_and_toml_read_a_plain_document_as_through_the_json_value() {
        for text in [
            "",
            "title: Iliad\nbooks: 24\nscore: 4.5\ndraft: false\nnote: ~\n",
            "0x1F: a\n\"31\": b\nTrue: [1, -2, 2.50, 1e3, 0o17, ~, yes]\n",
            "n: 18446744073709551615\nm: -9223372036854775808\nz: -0.0\n",
            "[1, 2]: pair\n0x1F: a\n",
            "base: &b\n  room: east\nepic:\n  <<: *b\n  title: Iliad\n",
            "scroll: !scroll Theogony\nwhy: read it!\n",
            "a: 1\n---\nb: 2\n---\n- [x, {y: 1}]\n",
        ] {
            let json = crate::value::yaml::document(text).unwrap();
            assert_eq!(
                yaml_to_value(text).map(|v| v.to_quarb()),
                Some(from_serde(&json).to_quarb()),
                "{text:?}"
            );
        }
        for text in ["a: 1\na: 2\n", "a: [1\n", "a: 1\n---\nb: [1, 2\n"] {
            assert!(crate::value::yaml::document(text).is_err(), "{text:?}");
            assert_eq!(yaml_to_value(text), None, "{text:?}");
        }
        for text in [
            "",
            "name = \"quarb\"\ncount = 3\nok = true\n",
            "zeta = 1\nalpha = 2\nmu = 3\n[omega]\nb = 1\na = 2\n",
            "whole = [0, -7, 9223372036854775807, -9223372036854775808, 0x1F, 0o17, 0b101]\n\
             float = [0.0, -0.0, 1.5, 1e3, 6.02e23, 1_000.5]\n",
            "wide = 18446744073709551615\n",
            "title = \"Iliad\"\nlines = '''\nSing, goddess,\nthe anger'''\nodd = \"\\u00e9\\t\"\n",
            "keeper.name = \"Callimachus\"\nkeeper.since = -260\n\
             door = { side = \"east\", width = 2.5 }\nempty = {}\nnone = []\n",
            "[[shelves]]\nsubject = \"epic\"\nscrolls = [\"Iliad\", \"Odyssey\"]\n\
             [[shelves]]\nsubject = \"lyric\"\nscrolls = []\n[hours.summer]\nopens = \"08:00\"\n",
            "x = { \"$__toml_private_datetime\" = 1, y = 2 }\n",
        ] {
            let json: serde_json::Value = toml::from_str(text).unwrap();
            assert_eq!(
                toml_to_value(text).map(|v| v.to_quarb()),
                Some(from_serde(&json).to_quarb()),
                "{text:?}"
            );
        }
        for text in [
            "wider = 18446744073709551616\n",
            "x = 1e999\n",
            "x = Inf\n",
            "x = [1, 2\n",
            "a = 1\na = 2\n",
        ] {
            assert!(
                toml::from_str::<serde_json::Value>(text).is_err(),
                "{text:?}"
            );
            assert_eq!(toml_to_value(text), None, "{text:?}");
        }
    }

    #[test]
    #[cfg(feature = "decode-formats")]
    fn xml_rejects_multiple_roots_and_trailing_content() {
        use crate::value::Value;
        assert_eq!(xml_to_value("<a>1</a><b>2</b>"), None);
        assert_eq!(xml_to_value("<a>x</a>trailing"), None);
        assert_eq!(xml_to_value("<a><b>x"), None); // left open at EOF
        assert_eq!(xml_to_value("<a>1</a>"), Some(Value::Str("1".into())));
    }

    #[test]
    #[cfg(feature = "decode-formats")]
    fn decode_round_trips() {
        for s in [b"".as_slice(), b"f", b"fo", b"foobar", &[0xfb, 0xff]] {
            assert_eq!(decode("base64", &base64(s)).as_deref(), Some(s));
            assert_eq!(decode("base64url", &base64url(s)).as_deref(), Some(s));
            assert_eq!(decode("base32", &base32(s)).as_deref(), Some(s));
            assert_eq!(decode("crockford32", &crockford32(s)).as_deref(), Some(s));
            assert_eq!(decode("hex", &hex(s)).as_deref(), Some(s));
        }
        // Crockford leniency: lowercase, O/I/L aliases, hyphens.
        assert_eq!(
            decode("crockford32", "csqpyrk1e8"),
            decode("crockford32", "CSQPYRK1E8")
        );
        assert_eq!(
            decode("crockford32", "C5-QP"),
            decode("crockford32", "C5QP")
        );
        // Unpadded base64 still decodes.
        assert_eq!(decode("base64", "Zm8"), Some(b"fo".to_vec()));
        // Malformed: odd hex, bad symbol.
        assert_eq!(decode("hex", "abc"), None);
        assert_eq!(decode("base32", "1"), None);
        // Base64 lengths ≡ 1 (mod 4) are impossible encoder output;
        // reject rather than silently dropping the dangling symbol.
        assert_eq!(decode("base64", "A"), None);
        assert_eq!(decode("base64", "Zm9vY"), None);
        assert!(!is_decodable("sha256"));
        // Structured decode: json/yaml/toml → Value.
        use crate::value::Value;
        assert_eq!(
            json_to_value("[1,2]"),
            Some(Value::list(vec![Value::Int(1), Value::Int(2)]))
        );
        assert!(matches!(yaml_to_value("a: 1"), Some(Value::Record(_))));
        assert!(matches!(toml_to_value("a = 1"), Some(Value::Record(_))));
        assert_eq!(json_to_value("{bad"), None);
        assert!(is_structured_format("yaml") && is_structured_format("toml"));
        // XML: text-only element → scalar; attrs → @keys; repeated
        // tags → list; entities resolved.
        assert_eq!(xml_to_value("<p>hi</p>"), Some(Value::Str("hi".into())));
        assert_eq!(
            xml_to_value("<p>a &amp; b</p>"),
            Some(Value::Str("a & b".into()))
        );
        assert!(matches!(
            xml_to_value("<b id='1'><t>x</t></b>"),
            Some(Value::Record(_))
        ));
        if let Some(Value::Record(f)) = xml_to_value("<l><i>1</i><i>2</i></l>") {
            assert_eq!(f[0].0, "i");
            assert!(matches!(f[0].1, Value::List(ref v) if v.len() == 2));
        } else {
            panic!("expected record");
        }
        // An element's own text beside an attribute or a child
        // element stands under the empty name, after them (the
        // user's ruling of 2026-12-23 on IM44; under `#text` until
        // 0.80).
        let text = |s: &str| Value::Str(s.into());
        assert_eq!(
            xml_to_value("<price currency=\"EUR\">12.50</price>"),
            Some(Value::record(vec![
                ("@currency".to_string(), text("EUR")),
                (String::new(), text("12.50")),
            ]))
        );
        // mixed content: the element's texts as one, after its
        // children
        assert_eq!(
            xml_to_value("<line>Sing, <b>goddess</b>, the wrath</line>"),
            Some(Value::record(vec![
                ("b".to_string(), text("goddess")),
                (String::new(), text("Sing, , the wrath")),
            ]))
        );
        // no text, no field: an empty element is its attributes
        assert_eq!(
            xml_to_value("<book id=\"1\"/>"),
            Some(Value::record(vec![("@id".to_string(), text("1"))]))
        );
        assert_eq!(xml_to_value("<not well formed"), None);
        assert!(is_structured_format("xml"));
    }
}

use encoding_rs::Encoding;

/// The encoding a label names, or `None` for a label the Encoding
/// Standard does not know. The CJK encodings ride the `cjk` feature
/// (on for `qua`, off for the playground and the extension, which
/// spare their tables).
pub fn encoding_for_label(label: &str) -> Option<&'static Encoding> {
    // The labels the Encoding Standard maps to `replacement`
    // (iso-2022-kr, hz-gb-2312 …) name nothing to read or write.
    lookup_label(label).filter(|e| *e != encoding_rs::REPLACEMENT)
}

fn lookup_label(label: &str) -> Option<&'static Encoding> {
    let label = label.trim();
    #[cfg(feature = "cjk")]
    {
        Encoding::for_label(label.as_bytes())
    }
    #[cfg(not(feature = "cjk"))]
    {
        let enc = Encoding::for_label(label.as_bytes())?;
        // Naming the statics (not `for_label` alone) is what lets the
        // linker leave the CJK tables out of a build without them.
        const WITHOUT_CJK: &[&Encoding] = &[
            &encoding_rs::UTF_8_INIT,
            &encoding_rs::UTF_16LE_INIT,
            &encoding_rs::UTF_16BE_INIT,
            &encoding_rs::IBM866_INIT,
            &encoding_rs::ISO_8859_2_INIT,
            &encoding_rs::ISO_8859_3_INIT,
            &encoding_rs::ISO_8859_4_INIT,
            &encoding_rs::ISO_8859_5_INIT,
            &encoding_rs::ISO_8859_6_INIT,
            &encoding_rs::ISO_8859_7_INIT,
            &encoding_rs::ISO_8859_8_INIT,
            &encoding_rs::ISO_8859_8_I_INIT,
            &encoding_rs::ISO_8859_10_INIT,
            &encoding_rs::ISO_8859_13_INIT,
            &encoding_rs::ISO_8859_14_INIT,
            &encoding_rs::ISO_8859_15_INIT,
            &encoding_rs::ISO_8859_16_INIT,
            &encoding_rs::KOI8_R_INIT,
            &encoding_rs::KOI8_U_INIT,
            &encoding_rs::MACINTOSH_INIT,
            &encoding_rs::WINDOWS_874_INIT,
            &encoding_rs::WINDOWS_1250_INIT,
            &encoding_rs::WINDOWS_1251_INIT,
            &encoding_rs::WINDOWS_1252_INIT,
            &encoding_rs::WINDOWS_1253_INIT,
            &encoding_rs::WINDOWS_1254_INIT,
            &encoding_rs::WINDOWS_1255_INIT,
            &encoding_rs::WINDOWS_1256_INIT,
            &encoding_rs::WINDOWS_1257_INIT,
            &encoding_rs::WINDOWS_1258_INIT,
            &encoding_rs::X_MAC_CYRILLIC_INIT,
            &encoding_rs::X_USER_DEFINED_INIT,
        ];
        WITHOUT_CJK.iter().copied().find(|e| std::ptr::eq(*e, enc))
    }
}
