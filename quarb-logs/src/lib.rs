//! `quarb-logs` — what the log adapters share (Cloud Logging,
//! CloudWatch, Datadog, Azure Monitor, Cloudflare): the decoded
//! field tree, the JSON decoding into it, the timestamp reading,
//! the percent-decoding of a target's query string, and the
//! duration spellings of a `since=` window.

use quarb::Value;
use quarb::temporal::parse_iso;
use serde_json::Value as Json;

/// One decoded field of a log record: a scalar, a map of fields,
/// or a list of them.
#[derive(Clone, Debug)]
pub enum Field {
    Scalar(Value),
    Map(Vec<(String, Field)>),
    List(Vec<Field>),
}

impl Field {
    pub fn scalar(&self) -> Option<Value> {
        match self {
            Field::Scalar(v) => Some(v.clone()),
            _ => None,
        }
    }
}

/// A JSON value as a field tree: numbers and booleans as scalars,
/// strings through [`str_value`], arrays and objects recursively.
pub fn decode_json(v: &Json) -> Field {
    match v {
        Json::Null => Field::Scalar(Value::Null),
        Json::Bool(b) => Field::Scalar(Value::Bool(*b)),
        Json::Number(n) => Field::Scalar(match n.as_i64() {
            Some(i) => Value::Int(i),
            None => Value::Float(n.as_f64().unwrap_or(f64::NAN)),
        }),
        Json::String(s) => Field::Scalar(str_value(s)),
        Json::Array(a) => Field::List(a.iter().map(decode_json).collect()),
        Json::Object(o) => Field::Map(o.iter().map(|(k, v)| (k.clone(), decode_json(v))).collect()),
    }
}

/// Full RFC 3339 timestamps become instants; other strings stay
/// strings.
pub fn str_value(s: &str) -> Value {
    if s.contains('T')
        && let Some((secs, nanos, offset_min)) = parse_iso(s)
    {
        return Value::Instant {
            secs,
            nanos,
            offset_min,
            calendar: Default::default(),
        };
    }
    Value::Str(s.to_string())
}

/// `%XX` sequences of a target's query string decoded (bytes that
/// are not UTF-8 replaced).
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let (Some(h), Some(l)) = (
                bytes.get(i + 1).and_then(|b| (*b as char).to_digit(16)),
                bytes.get(i + 2).and_then(|b| (*b as char).to_digit(16)),
            )
        {
            out.push((h * 16 + l) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A span written in a source's option, in seconds, and whether it
/// was written in the older form of the options.
///
/// A span in an option is span text, as a query writes it (the
/// user's ruling of 2026-11-29, decision 10, relayed by lang:
/// "agreed on all three"): `90min`, `1h30min`, `2w`, `PT12H`. The
/// options took digits and one of `s`, `m`, `h`, `d`, and of those
/// only `m` reads otherwise in span text, where a bare `m` is the
/// metre and the minute is `min`: `since=90m` was ninety minutes
/// and `since=90min` was refused, the reverse of a query. Digits
/// and `m` read as minutes still, in the older form.
fn span(s: &str) -> Option<(i64, bool)> {
    if let Some((secs, _)) = quarb::Value::Str(s.to_string()).durational_reading() {
        return (secs >= 0).then_some((secs, false));
    }
    let minutes = s.strip_suffix('m')?;
    if minutes.is_empty() || !minutes.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    minutes
        .parse::<i64>()
        .ok()?
        .checked_mul(60)
        .map(|secs| (secs, true))
}

/// Whether `s` writes a span: span text, or the older `90m`.
pub fn is_duration(s: &str) -> bool {
    span(s).is_some()
}

/// A `since=` span in seconds (see [`is_duration`]). The older form,
/// minutes as `m`, reads as before and is told once for a spelling
/// (OPTION_SPAN_DEPRECATED), through the mount's channel: it prints
/// in front of the run's own lines. It is refused after 0.76.
pub fn duration_secs(s: &str) -> Option<i64> {
    let (secs, older) = span(s)?;
    if older {
        static TOLD: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
        if !told.iter().any(|t| t == s) {
            told.push(s.to_string());
            let minutes = s.trim_end_matches('m');
            quarb::raise_at_mount(quarb::Diagnostic::warning(
                quarb::diagnostic::OPTION_SPAN_DEPRECATED,
                format!("since={s}"),
                format!(
                    "'{s}' for {minutes} minutes is the older form of a span in an option; a \
                     span is written as a query writes it, 'since={minutes}min' (a bare 'm' \
                     is the metre). It reads as minutes through 0.76"
                ),
            ));
        }
    }
    Some(secs)
}

/// A `since=` span as a service takes a relative time: digits and
/// one of `s`, `m`, `h`, `d`. A span written so is handed over as it
/// was written (the request a mount made for `since=1h` is the
/// request it makes); any other span text goes in seconds (`90min`
/// is `5400s`, `1h30min` too).
pub fn service_span(s: &str) -> Option<String> {
    let secs = duration_secs(s)?;
    let written = s.len() >= 2
        && s.ends_with(['s', 'm', 'h', 'd'])
        && s[..s.len() - 1].bytes().all(|c| c.is_ascii_digit());
    Some(if written {
        s.to_string()
    } else {
        format!("{secs}s")
    })
}

/// The same duration in milliseconds.
pub fn duration_ms(s: &str) -> Option<i64> {
    duration_secs(s).map(|n| n * 1_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_decoding() {
        assert_eq!(duration_secs("30m"), Some(1800));
        assert_eq!(duration_ms("2s"), Some(2000));
        assert_eq!(duration_secs("x"), None);
        assert!(is_duration("7d") && !is_duration("7"));
        // span text, as a query writes it
        assert_eq!(duration_secs("90min"), Some(5400));
        assert_eq!(duration_secs("1h30min"), Some(5400));
        assert_eq!(duration_secs("2w"), Some(1_209_600));
        assert_eq!(duration_secs("PT12H"), Some(43_200));
        // what a service is handed: its own form as written, any
        // other span text in seconds
        assert_eq!(service_span("1h").as_deref(), Some("1h"));
        assert_eq!(service_span("90min").as_deref(), Some("5400s"));
        assert_eq!(service_span("1h30min").as_deref(), Some("5400s"));
        assert_eq!(service_span("soon"), None);
        // a length is no span, and neither is a word
        assert!(!is_duration("90km") && !is_duration("soon"));
        // the older form is told once, the span text never
        let _ = quarb::take_at_mount();
        assert_eq!(duration_secs("45m"), Some(2700));
        assert_eq!(duration_secs("45m"), Some(2700));
        assert_eq!(duration_secs("45min"), Some(2700));
        let told: Vec<String> = quarb::take_at_mount().iter().map(|d| d.line()).collect();
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(
            told[0].starts_with(
                "warning OPTION_SPAN_DEPRECATED (since=45m): '45m' for 45 minutes is the older \
                 form of a span in an option; a span is written as a query writes it, \
                 'since=45min' (a bare 'm' is the metre). It reads as minutes through 0.76"
            ),
            "{told:?}"
        );
        assert_eq!(percent_decode("a%20b"), "a b");
        assert!(matches!(
            str_value("2024-01-02T03:04:05Z"),
            Value::Instant { .. }
        ));
    }
}
