//! The arithmetic the operators run: numbers, quantities and
//! instants, and the element-wise and matrix forms over lists and
//! tables.

use crate::syntax::ast::ArithOp;
use crate::value::Value;

/// Temporal arithmetic (spec: The Temporal Fragment). A TYPED
/// temporal operand (Instant or Duration) activates it — two plain
/// numbers or strings never reach here, so the numeric fragment's
/// rules stand — and then the partner coerces through its temporal
/// reading, exactly as comparisons do: "2024-02-15" + (30 | days)
/// is an instant. Instant − Instant = Duration; Instant ± Duration
/// = Instant; Duration ± Duration = Duration; Duration × n and
/// Duration ÷ n scale. A calendar offset moves an instant, and a
/// period, which keeps its grain. Anything else involving a temporal
/// value is null (propagating).
pub(crate) fn temporal_arith(
    op: ArithOp,
    left: &Value,
    right: &Value,
    scale: UnitScale,
) -> Option<Value> {
    // Coerce a TEXT partner facing a typed temporal operand,
    // through whichever temporal-family reading the text has —
    // the two grammars are disjoint: instant text is date-shaped
    // (the written offset kept for the result's display), span
    // text is P-prefixed or unit-suffixed (builtin units first,
    // then the mounted unit table's time units, e.g. `1jaj`).
    // Numbers never lift in arithmetic (epoch point or span of
    // seconds? — ambiguous).
    let lift = |v: &Value| -> Option<Value> {
        match v {
            Value::Instant { .. } => Some(v.clone()),
            q if q.is_duration() => Some(q.clone()),
            Value::Str(s) => crate::temporal::parse_iso(s)
                .map(|(secs, nanos, offset_min)| Value::Instant {
                    secs,
                    nanos,
                    offset_min,
                    calendar: Default::default(),
                })
                .or_else(|| {
                    // unit text in a time unit first (`2h` keeps its
                    // written unit), then ISO-8601 and the
                    // multi-component span text, in seconds
                    crate::value::quantity::parse_unit_text_with(s, scale)
                        .filter(|(_, base, ..)| base == "s")
                        .map(|(value, base, wv, wu)| Value::Quantity {
                            value,
                            base,
                            written: Some((wv, wu.into())),
                            glued: false,
                        })
                        .or_else(|| {
                            crate::temporal::parse_span(s)
                                .or_else(|| crate::temporal::span_from_units(s, scale))
                                .map(|(secs, nanos)| Value::seconds(secs, nanos))
                        })
                }),
            _ => None,
        }
    };
    // (a calendar offset beside a text reads the text as the instant
    // it moves, as a span does)
    let typed =
        |v: &Value| matches!(v, Value::Instant { .. }) || v.is_duration() || calendar_offset(v);
    // A time quantity × n / ÷ n keeps the number a NUMBER: handled
    // by the quantity arithmetic, never lifted as an epoch.
    if !(matches!(op, ArithOp::Mul) && (typed(left) || typed(right))
        || matches!(op, ArithOp::Div) && typed(left))
    {
        match (typed(left), typed(right)) {
            (true, false) => {
                if let Some(l) = lift(right) {
                    return temporal_arith(op, left, &l, scale);
                }
            }
            (false, true) => {
                if let Some(l) = lift(left) {
                    return temporal_arith(op, &l, right, scale);
                }
            }
            // Two texts, neither typed: an instant's text less an
            // instant's text is the span between them, and an
            // instant's text takes a span's text, as either does
            // beside a typed partner (the review of 2026-11-26, A5:
            // `$.a - $.b` over two timestamps read from data was
            // null, where `$.a - "2016-07-25T00:00:00Z"` answered).
            // Nothing else is lifted here: a sum of two instants'
            // texts keeps the null it had.
            (false, false) => {
                if let (Value::Str(_), Value::Str(_)) = (left, right)
                    && let (Some(l), Some(r)) = (lift(left), lift(right))
                {
                    let instant = |v: &Value| matches!(v, Value::Instant { .. });
                    let defined = match op {
                        ArithOp::Sub => instant(&l),
                        ArithOp::Add => instant(&l) != instant(&r),
                        _ => false,
                    };
                    if defined {
                        return temporal_arith(op, &l, &r, scale);
                    }
                }
            }
            _ => {}
        }
    }
    use Value::Instant;
    let add = |s: i64, n: u32, ds: i64, dn: u32, sign: i64| -> Option<(i64, u32)> {
        let mut secs = s.checked_add(sign.checked_mul(ds)?)?;
        let total = n as i64 + sign * dn as i64;
        let mut nanos = total;
        if nanos < 0 {
            nanos += 1_000_000_000;
            secs = secs.checked_sub(1)?;
        } else if nanos >= 1_000_000_000 {
            nanos -= 1_000_000_000;
            secs = secs.checked_add(1)?;
        }
        Some((secs, nanos as u32))
    };
    // instant ± a calendar offset (spec: The calendar offset): moved
    // by whole months, the day and the time kept, a day the target
    // month lacks its last day
    let moved = |secs: i64, nanos: u32, offset_min: Option<i16>, c: &Value, sign: i64| -> Value {
        let Value::Quantity { value: months, .. } = c else {
            return Value::Null;
        };
        if months.fract() != 0.0 || !months.is_finite() {
            crate::record_refusal(format!(
                "a calendar offset is a whole number of months, and {} is {months} months; \
                 an instant moves by whole months",
                c.to_quarb()
            ));
            return Value::Null;
        }
        match crate::temporal::shift_months(secs, offset_min, sign * *months as i64) {
            Some(secs) => Instant {
                secs,
                nanos,
                offset_min,
                calendar: Default::default(),
            },
            None => Value::Null,
        }
    };
    match (left, right, op) {
        // A period is moved by a calendar offset and keeps its grain
        // (spec: The calendar coercion; the user's ruling of
        // 2026-12-22, L96: "(a) is clearly what the design intent was
        // - if the result is null, then 1_y is useless"). `2025-10 +
        // 1y` answered null, in either spelling of the offset.
        (
            Value::Period {
                start,
                grain,
                calendar,
            },
            c,
            ArithOp::Add,
        )
        | (
            c,
            Value::Period {
                start,
                grain,
                calendar,
            },
            ArithOp::Add,
        ) if calendar_offset(c) => Some(period_moved(*start, *grain, *calendar, c, 1)),
        // An offset subtracted from a period moves it back, as it
        // moves an instant back: `2025-10 - 1y` is `2024-10`. It
        // answered null. The ruling's item said "plus"; this is the
        // documents' reading beyond its words, recorded as the
        // user's to strike, and the arm stands alone so that it
        // comes out alone.
        (
            Value::Period {
                start,
                grain,
                calendar,
            },
            c,
            ArithOp::Sub,
        ) if calendar_offset(c) => Some(period_moved(*start, *grain, *calendar, c, -1)),
        (
            Instant {
                secs,
                nanos,
                offset_min,
                ..
            },
            c,
            ArithOp::Add | ArithOp::Sub,
        ) if calendar_offset(c) => {
            let sign = if matches!(op, ArithOp::Add) { 1 } else { -1 };
            Some(moved(*secs, *nanos, *offset_min, c, sign))
        }
        (
            c,
            Instant {
                secs,
                nanos,
                offset_min,
                ..
            },
            ArithOp::Add,
        ) if calendar_offset(c) => Some(moved(*secs, *nanos, *offset_min, c, 1)),
        // The year as a span, `1_yr`, 365.25 days, is not added to an
        // instant (the user's ruling of 2026-11-29: "1yr works as a
        // unit on durations but not adding to instants, and with 1y
        // it is the other way around"). `2025-01-01 + 1yr` answered
        // 2026-01-01T06:00:00.
        (Instant { .. }, d, ArithOp::Add | ArithOp::Sub) | (d, Instant { .. }, ArithOp::Add)
            if span_year(d).is_some() =>
        {
            let unit = span_year(d).unwrap_or_default();
            crate::record_refusal(format!(
                "a span in '{unit}' is so many times 365.25 days and is not added to an \
                 instant: the calendar's year is 'y', as in '2025-01-01 + 1y'"
            ));
            Some(Value::Null)
        }
        // instant − instant: a span, in seconds
        (
            Instant {
                secs: a, nanos: an, ..
            },
            Instant {
                secs: b, nanos: bn, ..
            },
            ArithOp::Sub,
        ) => {
            let Some((secs, nanos)) = add(*a, *an, *b, *bn, -1) else {
                return Some(Value::Null);
            };
            Some(Value::seconds(secs, nanos))
        }
        // instant ± span
        (
            Instant {
                secs,
                nanos,
                offset_min,
                ..
            },
            d,
            ArithOp::Add | ArithOp::Sub,
        ) if d.is_duration() => {
            let sign = if matches!(op, ArithOp::Add) { 1 } else { -1 };
            let Some((ds, dn)) = d.span_parts() else {
                return Some(Value::Null);
            };
            let Some((secs, nanos)) = add(*secs, *nanos, ds, dn, sign) else {
                return Some(Value::Null);
            };
            Some(Instant {
                secs,
                nanos,
                offset_min: *offset_min,
                calendar: Default::default(),
            })
        }
        (
            d,
            Instant {
                secs,
                nanos,
                offset_min,
                ..
            },
            ArithOp::Add,
        ) if d.is_duration() => {
            let Some((ds, dn)) = d.span_parts() else {
                return Some(Value::Null);
            };
            let Some((secs, nanos)) = add(*secs, *nanos, ds, dn, 1) else {
                return Some(Value::Null);
            };
            Some(Instant {
                secs,
                nanos,
                offset_min: *offset_min,
                calendar: Default::default(),
            })
        }
        // span ± span, the lifted text included: the quantity
        // arithmetic of dimension T
        (l, r, ArithOp::Add | ArithOp::Sub) if l.is_duration() && r.is_duration() => {
            quantital_arith(op, l, r, scale)
        }
        // the refusal principle (ruling 2026-11-06): an instant added to
        // an instant, or an instant under `*`, `/`, `div`, `mod`, is an
        // operation the arithmetic is not defined for — a refusal when
        // both operands have a reading; an operand without one keeps
        // the null that propagates
        (Instant { .. }, other, _) | (other, Instant { .. }, _) => {
            // (a quantity that is no span has a reading too: `now() -
            // 5_m` and `now() - 2_wk` were null, and in a predicate an
            // empty answer in silence; the review of 2026-11-26, A6)
            let other_quantity = matches!(other, Value::Quantity { .. }) && !other.is_duration();
            let reads = matches!(other, Instant { .. })
                || other.is_duration()
                || other_quantity
                || other.numeric_reading().is_some();
            if reads {
                crate::record_refusal(format!(
                    "{} is not defined for an instant and {}: an instant takes a span by '+'/'-' \
                     and gives a span by '-' from an instant",
                    match op {
                        ArithOp::Add => "the sum",
                        ArithOp::Sub | ArithOp::Monus => "the difference",
                        ArithOp::Mul => "the product",
                        ArithOp::Div | ArithOp::IDiv => "the quotient",
                        ArithOp::Mod => "the remainder",
                        ArithOp::MatMul => "the matrix product",
                    },
                    if matches!(other, Instant { .. }) {
                        "an instant".to_string()
                    } else if other.is_duration() {
                        "a span".to_string()
                    } else if other_quantity {
                        format!("a quantity that is no span ({})", other.to_quarb())
                    } else {
                        "a number".to_string()
                    }
                ));
            }
            Some(Value::Null)
        }
        _ => None,
    }
}

pub(crate) fn quantital_arith(
    op: ArithOp,
    left: &Value,
    right: &Value,
    scale: UnitScale,
) -> Option<Value> {
    use Value::Quantity;
    let typed = |v: &Value| matches!(v, Quantity { .. });
    if !typed(left) && !typed(right) {
        return None;
    }
    let rescale = |q: &Value, k: f64| -> Value {
        let Quantity {
            value,
            base,
            written,
            ..
        } = q
        else {
            unreachable!("rescale is called on quantities only");
        };
        Quantity {
            value: value * k,
            base: base.clone(),
            // the written magnitude of a computed quantity rounds to 15
            // significant digits (ruling 2026-11-09)
            written: written
                .as_ref()
                .map(|(v, u)| (crate::value::quantity::settled(v * k), u.clone())),
            glued: false,
        }
    };
    // Scaling factors stay numbers, as with durations.
    // Two quantities multiply or divide into one (ruling 2026-11-06,
    // computed by quanto): the dimension is the product or quotient
    // of theirs, the written unit the compound of the written ones
    // (`10_km div 2_h` is `5_km/h`, `2_m * 3_m` is `6_m^2`), and a
    // quotient of one dimension is a bare number (`10_km div 2_km`
    // is 5).
    let compound = |left: &Value, right: &Value, mul: bool| -> Option<Value> {
        let (
            Quantity {
                value: a,
                base: ba,
                written: wa,
                ..
            },
            Quantity {
                value: b,
                base: bb,
                written: wb,
                ..
            },
        ) = (left, right)
        else {
            return None;
        };
        // (a zero divisor as the numbers divide: `10_km / 0_h` is
        // `inf_km/h`)
        let value = if mul { a * b } else { a / b };
        let base = crate::value::quantity::compose_base(ba, bb, mul)?;
        if base == "1" || base.is_empty() {
            return Some(Value::Float(value));
        }
        let written = match (wa, wb) {
            // the written magnitude is the written magnitudes' product
            // or quotient, exact: the compound unit is theirs
            (Some((ma, ua)), Some((mb, ub))) => {
                crate::value::quantity::compose_written(ua, ub, mul).and_then(|u| {
                    if u.is_empty() {
                        None
                    } else {
                        Some((
                            crate::value::quantity::settled(if mul { ma * mb } else { ma / mb }),
                            u,
                        ))
                    }
                })
            }
            _ => None,
        };
        Some(Quantity {
            value,
            base,
            written: written.map(|(m, u)| (m, u.into())),
            glued: false,
        })
    };
    // A quantity of dimension one (a percent, an angle: base `1`)
    // computes with a bare number and with a dimensioned quantity as
    // the number it is (ruling 2026-11-09): `12_% * 50` is 6, `1 -
    // 12_%` is 0.88, `2_rad * 3` is 6, `12_% * 50_EUR` is `6_EUR`
    // (the partner's unit, its magnitude scaled); two of one
    // dimension-one unit still add to that unit below, and
    // `convert(%)` dresses a number again.
    let dimless = |v: &Value| matches!(v, Quantity { base, .. } if base == "1");
    let magnitude = |v: &Value| -> Option<f64> {
        match v {
            Quantity { value, .. } => Some(*value),
            other => other.numeric(),
        }
    };
    let plain = |a: f64, b: f64| -> Value {
        match op {
            ArithOp::Add => Value::Float(a + b),
            ArithOp::Sub | ArithOp::Monus => Value::Float(a - b),
            ArithOp::Mul => Value::Float(a * b),
            // A zero divisor as the numbers' own division answers it
            // (spec: Operators, "A zero divisor follows IEEE 754:
            // `div` gives `inf`, `-inf` or `nan` by the dividend"),
            // since the quantity computes "as the number it is".
            // (It was null with no word: `12_% / 0` and `6 / 0_%`
            // beside `0.12 / 0`, which is `inf`. The review of
            // 2026-12-17, commands-stdlib W7.)
            ArithOp::Div => Value::Float(a / b),
            // the whole quotient and the remainder of the numbers
            // they are (`12_% mod 5` is 0.12; it was a silent null),
            // a zero divisor theirs too
            ArithOp::IDiv | ArithOp::Mod => arith(op, &Value::Float(a), &Value::Float(b), scale),
            ArithOp::MatMul => Value::Null,
        }
    };
    let dimless_rule = || -> Option<Value> {
        match (dimless(left), dimless(right)) {
            // both of dimension one: a product or quotient is a bare
            // number; a sum keeps the unit (below)
            (true, true) => match op {
                ArithOp::Mul | ArithOp::Div => Some(plain(magnitude(left)?, magnitude(right)?)),
                _ => None,
            },
            // a bare number beside it: plain arithmetic in the base
            (true, false) if !typed(right) => Some(plain(magnitude(left)?, right.numeric()?)),
            (false, true) if !typed(left) => Some(plain(left.numeric()?, magnitude(right)?)),
            // a dimensioned partner: the number scales it in a
            // product, divides it in a quotient; a sum is the refusal
            // below, a quotient by it the compound
            (true, false) => match op {
                ArithOp::Mul => Some(rescale(right, magnitude(left)?)),
                _ => None,
            },
            (false, true) => match op {
                ArithOp::Mul => Some(rescale(left, magnitude(right)?)),
                // (by a ratio that is zero as by the number zero:
                // below)
                ArithOp::Div => Some(rescale(left, 1.0 / magnitude(right)?)),
                _ => None,
            },
            _ => None,
        }
    };
    if let Some(v) = dimless_rule() {
        return Some(v);
    }
    match op {
        ArithOp::Mul => {
            return match (typed(left), typed(right)) {
                (true, false) => right
                    .numeric()
                    .map(|k| rescale(left, k))
                    .or(Some(Value::Null)),
                (false, true) => left
                    .numeric()
                    .map(|k| rescale(right, k))
                    .or(Some(Value::Null)),
                _ => compound(left, right, true).or(Some(Value::Null)),
            };
        }
        // A quantity by a number scales it, and by zero as IEEE 754
        // divides (spec: Operators, "A zero divisor follows IEEE
        // 754"): `10_km / 0` is `inf_km`, what `10_km * (1 / 0)`
        // answers, and `0_km / 0` is `nan_km`. (It was null with no
        // word, as two quantities by a zero one and the whole
        // quotient and the remainder by zero were, below. The review
        // of 2026-12-17, commands-stdlib W7, read by lang on
        // 2026-12-18.)
        ArithOp::Div if typed(left) && !typed(right) => {
            return match right.numeric() {
                Some(k) => Some(rescale(left, 1.0 / k)),
                None => Some(Value::Null),
            };
        }
        ArithOp::Div if typed(left) && typed(right) => {
            return compound(left, right, false).or(Some(Value::Null));
        }
        // A number by a quantity is a quantity of the inverse
        // dimension (the user's ruling of 2026-12-21, L17: "Any
        // physicist would disagree with your recommendation; (b),
        // definitely."): `6 / 2_h` is `3_1/h`, three per hour. The
        // number is the quantity of dimension one it is, written in
        // the unit `1`, so the quotient is the one two quantities
        // give, `1` standing above the line where the unit only
        // divides (spec: Arithmetic), and by a zero quantity as the
        // numbers divide. A side with no reading keeps the null that
        // propagates. (It was null with no word, and
        // `10_km / 2_km / 5_h` with it, whose first division answers
        // a bare number. A quantity of dimension one took the rule
        // above: `6 / 2_%` is the number 300.)
        ArithOp::Div if !typed(left) && typed(right) => {
            let Some(k) = left.numeric() else {
                return Some(Value::Null);
            };
            let one = Quantity {
                value: k,
                base: "1".into(),
                written: Some((k, "1".into())),
                glued: false,
            };
            return compound(&one, right, false).or(Some(Value::Null));
        }
        _ => {}
    }
    let lift = |v: &Value| -> Option<(f64, String, Option<String>)> {
        match v {
            Quantity {
                value,
                base,
                written,
                ..
            } => Some((
                *value,
                base.clone(),
                written.as_ref().map(|(_, u)| u.to_string()),
            )),
            Value::Str(s) => crate::value::quantity::parse_unit_text_with(s, scale)
                .map(|(bv, b, _, wu)| (bv, b, Some(wu))),
            _ => None,
        }
    };
    match op {
        ArithOp::Add | ArithOp::Sub => {
            let (Some((a, ba, ua)), Some((b, bb, ub))) = (lift(left), lift(right)) else {
                // A number without a unit beside a dimensioned
                // quantity is refused, as two unlike dimensions are
                // (ruling 2026-11-10: `5_km + 5` answered null). A
                // side with no reading at all, a null or a text that
                // is no number, keeps the null that propagates. (A
                // quantity of dimension one took the rule above.)
                let (lifted, bare) = match (lift(left), lift(right)) {
                    (Some(q), None) => (Some(q), right),
                    (None, Some(q)) => (Some(q), left),
                    _ => (None, right),
                };
                if let Some((_, base, _)) = lifted
                    && bare.numeric_reading().is_some()
                {
                    crate::record_refusal(format!(
                        "{} of a quantity and a number without a unit ({base} and a bare \
                         number): arithmetic is not defined for them; give the number its \
                         unit, or take the quantity's magnitude (| magnitude)",
                        if matches!(op, ArithOp::Add) {
                            "the sum"
                        } else {
                            "the difference"
                        }
                    ));
                }
                return Some(Value::Null);
            };
            // the refusal principle (ruling 2026-11-06): two quantities of
            // unlike dimensions is an operation the arithmetic is not
            // defined for — a refusal, not a silence
            if ba != bb {
                // a calendar offset beside a span: the pointer at the
                // year that is a span
                let calendar = crate::value::quantity::CALENDAR_BASE;
                let pointer = match (ba.as_str(), bb.as_str()) {
                    (c, "s") | ("s", c) if c == calendar => {
                        "; a calendar offset has no length in days: the year as a span, \
                         365.25 days, is 'yr'"
                    }
                    _ => "; convert first",
                };
                crate::record_refusal(format!(
                    "{} of quantities of unlike dimensions ({ba} and {bb}): arithmetic is not defined \
                     for them{pointer}",
                    if matches!(op, ArithOp::Add) {
                        "the sum"
                    } else {
                        "the difference"
                    }
                ));
                return Some(Value::Null);
            }
            let v = if matches!(op, ArithOp::Add) {
                a + b
            } else {
                a - b
            };
            // displayed in the first operand's written unit (spec:
            // the display of a computed quantity), the base when it
            // has none
            let _ = ub;
            let written = ua.and_then(|u| {
                scale(&u).map(|(f, _)| (crate::value::quantity::unscale_by(v, f), u))
            });
            Some(Value::Quantity {
                value: v,
                base: ba,
                written: written.map(|(m, u)| (m, u.into())),
                glued: false,
            })
        }
        // The whole quotient and the remainder of a quantity by a
        // bare number, in the unit the quantity is written in (ruling
        // 2026-11-10): `10_km mod 3` is `1_km`, `10_km idiv 3` is
        // `3_km`, as `10_km div 3` keeps the kilometre. They were a
        // silent null.
        ArithOp::IDiv | ArithOp::Mod => {
            if let Quantity {
                value,
                base,
                written,
                ..
            } = left
                && !typed(right)
                && let Some(k) = right.numeric_reading()
            {
                // (by zero as the numbers' own `idiv` and `mod`
                // answer, nan: `10_km mod 0` is `nan_km`)
                let m = written.as_ref().map_or(*value, |(m, _)| *m);
                let Some(r) = arith(op, &Value::Float(m), &k, scale).numeric() else {
                    return Some(Value::Null);
                };
                return Some(match written {
                    Some((_, u)) => {
                        // back into the base by the unit's own factor
                        let in_base = match scale(u) {
                            Some((f, _)) if m != 0.0 => r * f,
                            _ if m != 0.0 => r * (value / m),
                            _ => r,
                        };
                        Quantity {
                            value: in_base,
                            base: base.clone(),
                            written: Some((r, u.clone())),
                            glued: false,
                        }
                    }
                    None => Quantity {
                        value: r,
                        base: base.clone(),
                        written: None,
                        glued: false,
                    },
                });
            }
            let word = if matches!(op, ArithOp::Mod) {
                "mod"
            } else {
                "idiv"
            };
            // A side with no reading at all, a null or a text that
            // is no number, keeps the null that propagates, as under
            // `+`, `*` and `div`: it fell through to the refusal
            // written for a number by a quantity, and one null cell
            // ended a run (`10_km mod null`).
            let unread = |v: &Value| !typed(v) && v.numeric_reading().is_none();
            if unread(left) || unread(right) {
                return Some(Value::Null);
            }
            // A quantity by a quantity of its own dimension (ruling
            // 2026-11-10): how many times the one goes into the
            // other, a number, as `div` answers; and what is left, in
            // the unit the first is written in. `10_km mod 3_km` is
            // `1_km`, `10_km idiv 3_km` is 3. Unlike dimensions are
            // refused, as their sum is.
            if typed(left)
                && typed(right)
                && let (Some((a, ba, ua)), Some((b, bb, _))) = (lift(left), lift(right))
            {
                if ba != bb {
                    crate::record_refusal(format!(
                        "'{word}' of quantities of unlike dimensions ({ba} and {bb}): \
                         arithmetic is not defined for them; convert first"
                    ));
                    return Some(Value::Null);
                }
                // the whole quotient and the remainder of the base
                // magnitudes, as the numbers' own `idiv` and `mod`
                // answer them (toward zero: `-7_km idiv 3_km` is -2)
                let of_bases = arith(op, &Value::Float(a), &Value::Float(b), scale);
                if matches!(op, ArithOp::IDiv) {
                    return Some(match of_bases {
                        Value::Float(q) if q.fract() == 0.0 && q.abs() < 9.0e15 => {
                            Value::Int(q as i64)
                        }
                        other => other,
                    });
                }
                let Some(rest) = of_bases.numeric() else {
                    return Some(Value::Null);
                };
                let written = ua.and_then(|u| {
                    scale(&u).map(|(f, _)| (crate::value::quantity::unscale_by(rest, f), u))
                });
                return Some(Quantity {
                    value: rest,
                    base: ba,
                    written: written.map(|(m, u)| (m, u.into())),
                    glued: false,
                });
            }
            // a number by a quantity has no ruling to compute by:
            // refused, never null (the refusal principle, ruling
            // 2026-11-06)
            crate::record_refusal(format!(
                "'{word}' takes a quantity by a bare number, answered in the quantity's unit \
                 (10_km {word} 3), or by a quantity of its dimension (10_km {word} 3_km); a \
                 number by a quantity is not defined"
            ));
            Some(Value::Null)
        }
        _ => Some(Value::Null),
    }
}

/// Whether arithmetic reads `v`, a text: as a number, or as the
/// instant, the quantity or the span it writes.
pub(crate) fn reads_as_an_operand(v: &Value, scale: UnitScale) -> bool {
    v.numeric_reading().is_some() || shaped_text(v, scale).is_some()
}

/// The letters of a text that is a number glued to letters which
/// name no unit the run knows: `U` of `3U`, `abc` of `12abc`. Such a
/// literal is a text, arithmetic reads nothing from it, and the run
/// says so (UNKNOWN_UNIT, a warning; the user's rulings of
/// 2026-12-01). `None` for a text arithmetic reads (a number, a
/// quantity of a unit the run knows, an instant, a span) and for a
/// text of any other shape.
pub(crate) fn unknown_unit_of<'a>(text: &'a str, scale: UnitScale) -> Option<&'a str> {
    if reads_as_an_operand(&Value::Str(text.to_string()), scale) {
        return None;
    }
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let end = unsigned.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let (number, letters) = unsigned.split_at(end);
    // (the underscore of a quantity literal stands between the two:
    // `1_m2`, a number and a word that holds a digit, is a text as
    // `12ab` is, and was told nothing, `= 1_m2 * 2` null with no
    // word. Lang's finding of 2026-12-18, fix F51.)
    let letters = letters.strip_prefix('_').unwrap_or(letters);
    let lettered = letters.chars().next().is_some_and(char::is_alphabetic)
        && !letters.contains(char::is_whitespace);
    (number.contains(|c: char| c.is_ascii_digit()) && lettered).then_some(letters)
}

/// The literal with a caret before its last digits, `5_km^2` of
/// `5_km2`, where that is a quantity the run reads: a power written
/// without its caret, which [`unknown_unit_of`]'s warning names.
pub(crate) fn power_meant(text: &str, scale: UnitScale) -> Option<String> {
    let stem = text.trim_end_matches(|c: char| c.is_ascii_digit());
    if stem.len() == text.len() || !stem.ends_with(char::is_alphabetic) {
        return None;
    }
    let written = format!("{stem}^{}", &text[stem.len()..]);
    reads_as_an_operand(&Value::Str(written.clone()), scale).then_some(written)
}

/// What a text writes beside an arithmetic operator, where it is no
/// number: the instant of ISO text, the quantity of unit text (so a
/// one-component span, `2h`, keeps its written unit), the span of
/// ISO-8601 and multi-component span text. `None` for any other
/// value, and for a text that writes a number or nothing.
fn shaped_text(v: &Value, scale: UnitScale) -> Option<Value> {
    let Value::Str(s) = v else {
        return None;
    };
    if v.numeric_reading().is_some() {
        return None;
    }
    if let Some((secs, nanos, offset_min)) = crate::temporal::parse_iso(s) {
        return Some(Value::Instant {
            secs,
            nanos,
            offset_min,
            calendar: Default::default(),
        });
    }
    if let Some((value, base, wv, wu)) = crate::value::quantity::parse_unit_text_with(s, scale) {
        return Some(Value::Quantity {
            value,
            base,
            written: Some((wv, wu.into())),
            glued: false,
        });
    }
    // (a unit's name alone writes no span: `span_from_units` asks
    // the magnitude, the review of 2026-12-17, commands-stdlib B4)
    crate::temporal::parse_span(s)
        .or_else(|| crate::temporal::span_from_units(s, scale))
        .map(|(secs, nanos)| Value::seconds(secs, nanos))
}

/// Combine two values arithmetically (spec: Value Expressions and
/// Arithmetic). Operands combine via their numeric readings; a
/// missing reading yields null, and null propagates. Integer
/// results that overflow promote to floats; `div` is always a
/// float; division by zero gives inf, -inf or nan as IEEE 754 does,
/// idiv and mod by zero nan.
pub(crate) fn arith(op: ArithOp, left: &Value, right: &Value, scale: UnitScale) -> Value {
    // the monus: the difference, and zero where it would be negative
    // (a quantity's zero in its unit)
    if op == ArithOp::Monus {
        return match arith(ArithOp::Sub, left, right, scale) {
            Value::Int(n) if n < 0 => Value::Int(0),
            Value::Float(f) if f < 0.0 => Value::Float(0.0),
            Value::Quantity {
                value,
                base,
                written,
                ..
            } if value < 0.0 => Value::Quantity {
                value: 0.0,
                base,
                written: written.map(|(_, unit)| (0.0, unit)),
                glued: false,
            },
            other => other,
        };
    }
    // A text is read as what it writes, as the reducers read it
    // (the user's ruling of 2026-11-29, relayed by lang: "yes,
    // that's 2.5_h - the + implicitly wants a sum"; and of `sum`,
    // "just like sum implicitly casts to int, it should accept
    // quantities as well"): a number where it writes one, the
    // numeric arithmetic below; else the instant, the quantity or
    // the span. A literal the query writes and a text read from the
    // document alike: two text reads of "2h" and "30min" added to
    // null, where `sum` over them answers 2.5_h.
    let (mut read_left, mut read_right) = (shaped_text(left, scale), shaped_text(right, scale));
    if let (Value::Str(_), Value::Str(_)) = (left, right) {
        match (&read_left, &read_right) {
            // Two texts are read together or not at all: where one of
            // them writes no such value the pair is what it was, two
            // texts with no sum.
            (Some(l), Some(r)) => {
                // An instant's text less an instant's text is the
                // span between them, and an instant's text takes a
                // span's text. Nothing else is defined between two
                // texts where one writes an instant, and the answer
                // keeps the null it had (the review of 2026-11-26,
                // A5: "a sum of two instants' texts keeps the null"):
                // a column of dates added to another is no refusal
                // of the query.
                let instant = |v: &Value| matches!(v, Value::Instant { .. });
                let defined = match op {
                    ArithOp::Sub => instant(l) || !instant(r),
                    ArithOp::Add => !(instant(l) && instant(r)),
                    _ => !instant(l) && !instant(r),
                };
                if !defined {
                    return Value::Null;
                }
            }
            // A scaling factor (spec: "Scaling factors are exempt (a
            // number beside × / ÷ stays a number), and a text operand
            // is read as what it writes"): under `*` and `div` a
            // number's text beside a quantity's or a span's is the
            // number, and each text is read for itself. (The pair
            // was taken for two texts with nothing between them:
            // `"1.8 GiB" div "716"` and `::size div ::pages` over
            // such cells answered null with no word, pins 51 and 52;
            // lang's finding of 2026-11-29.)
            (Some(q), None)
                if matches!(op, ArithOp::Mul | ArithOp::Div)
                    && matches!(q, Value::Quantity { .. })
                    && right.numeric_reading().is_some() => {}
            (None, Some(q))
                if matches!(op, ArithOp::Mul | ArithOp::Div)
                    && matches!(q, Value::Quantity { .. })
                    && left.numeric_reading().is_some() => {}
            _ => (read_left, read_right) = (None, None),
        }
    }
    let (left, right) = (
        read_left.as_ref().unwrap_or(left),
        read_right.as_ref().unwrap_or(right),
    );
    // (From here on the operator is never the monus: the arms that
    // name it beside the minus, below and in the temporal and the
    // quantity arithmetic, which this function alone calls, are
    // there for their matches to be whole.)
    if let Some(v) = temporal_arith(op, left, right, scale) {
        return v;
    }
    if let Some(v) = quantital_arith(op, left, right, scale) {
        return v;
    }
    let (Some(l), Some(r)) = (left.numeric_reading(), right.numeric_reading()) else {
        return Value::Null;
    };
    if let (Value::Int(a), Value::Int(b)) = (&l, &r) {
        let (a, b) = (*a, *b);
        let promoted = |f: fn(f64, f64) -> f64| Value::Float(f(a as f64, b as f64));
        return match op {
            ArithOp::Add => a
                .checked_add(b)
                .map(Value::Int)
                .unwrap_or_else(|| promoted(|x, y| x + y)),
            ArithOp::Sub | ArithOp::Monus => a
                .checked_sub(b)
                .map(Value::Int)
                .unwrap_or_else(|| promoted(|x, y| x - y)),
            ArithOp::Mul => a
                .checked_mul(b)
                .map(Value::Int)
                .unwrap_or_else(|| promoted(|x, y| x * y)),
            // A zero divisor gives what IEEE 754 gives: inf, -inf,
            // nan (spec: the float values nan, inf, -inf).
            ArithOp::Div => Value::Float(a as f64 / b as f64),
            ArithOp::IDiv => {
                if b == 0 {
                    Value::Float(f64::NAN)
                } else {
                    // The one overflow (i64::MIN idiv -1) promotes.
                    a.checked_div(b)
                        .map(Value::Int)
                        .unwrap_or_else(|| promoted(|x, y| (x / y).trunc()))
                }
            }
            ArithOp::Mod => {
                if b == 0 {
                    Value::Float(f64::NAN)
                } else {
                    // i64::MIN mod -1 is mathematically 0.
                    Value::Int(a.checked_rem(b).unwrap_or(0))
                }
            }
            // The matrix product is defined over a matrix and a
            // vector (`broadcast`), never between scalars.
            ArithOp::MatMul => Value::Null,
        };
    }
    let (Some(a), Some(b)) = (l.numeric(), r.numeric()) else {
        return Value::Null;
    };
    // Overflow to infinity and the indeterminate forms are the
    // floats IEEE 754 gives, inf, -inf and nan: they print as Python
    // prints them and read back (spec: the float values).
    match op {
        ArithOp::Add => Value::Float(a + b),
        ArithOp::Sub | ArithOp::Monus => Value::Float(a - b),
        ArithOp::Mul => Value::Float(a * b),
        ArithOp::IDiv | ArithOp::Mod if b == 0.0 => Value::Float(f64::NAN),
        ArithOp::Div => Value::Float(a / b),
        ArithOp::MatMul => Value::Null,
        ArithOp::IDiv => {
            let t = (a / b).trunc();
            if t >= i64::MIN as f64 && t <= i64::MAX as f64 {
                Value::Int(t as i64)
            } else {
                Value::Float(t)
            }
        }
        ArithOp::Mod => Value::Float(a % b),
    }
}

// ---------------------------------------------------------------------------
// Broadcasting and the matrix product (spec: Arithmetic over
// structures; The matrix).
// ---------------------------------------------------------------------------

/// Whether a value is a calendar offset: a quantity of the
/// calendar's dimension, so many months (`1y`, `18mo`).
fn calendar_offset(v: &Value) -> bool {
    matches!(v, Value::Quantity { base, .. } if base == crate::value::quantity::CALENDAR_BASE)
}

/// A period moved by a calendar offset, `sign` saying which way: the
/// period of the same grain so many months on (spec: The calendar
/// coercion, "answers the period of the same grain so far on").
/// `2025-10` a year on is `2026-10`, and `2025-` is `2026-`.
///
/// The months are counted as an instant's are ([`shift_months`]), so
/// a period of the day or finer keeps its day and its time, and a day
/// the target month lacks is that month's last: the day `2024-02-29`
/// a year on is the day `2025-02-28`.
///
/// Null, with no word, where there is no period of that grain to
/// answer: an offset that is no whole number of the grain, a month
/// added to a year or half a month to any period (beside an instant
/// the half is refused; the ruling's item keeps the two apart), and a
/// year past the ones a period names. Null too for a period of
/// another calendar than the Gregorian, whose months and years are
/// not the ones an offset counts: no ruling is of it, and it answers
/// what it answered.
///
/// [`shift_months`]: crate::temporal::shift_months
fn period_moved(
    start: i64,
    grain: crate::period::Grain,
    calendar: crate::calendar::Calendar,
    c: &Value,
    sign: i64,
) -> Value {
    let Value::Quantity { value: months, .. } = c else {
        return Value::Null;
    };
    if calendar != Default::default() || !months.is_finite() || months.fract() != 0.0 {
        return Value::Null;
    }
    let months = *months as i64;
    if grain == crate::period::Grain::Year && months % 12 != 0 {
        return Value::Null;
    }
    sign.checked_mul(months)
        .and_then(|by| crate::temporal::shift_months(start, None, by))
        .map_or(Value::Null, |start| Value::Period {
            start,
            grain,
            calendar,
        })
}

/// The unit of a span written in years, `yr`, `a` and their
/// thousands: the year of 365.25 days.
fn span_year(v: &Value) -> Option<String> {
    match v {
        Value::Quantity {
            base,
            written: Some((_, unit)),
            ..
        } if base == "s" && crate::value::quantity::is_span_year(unit) => Some(unit.to_string()),
        _ => None,
    }
}

/// Whether a value is a list: a list column's cell, which a scalar
/// over the table meets item by item.
fn is_list(v: &Value) -> bool {
    matches!(v, Value::List(_))
}

/// Whether a value is one of the three structures an operator
/// broadcasts over.
fn is_structure(v: &Value) -> bool {
    matches!(v, Value::List(_) | Value::Record(_) | Value::Table(_))
}

/// Whether a cell's type admits an arithmetic operation under the
/// scalar it meets: a number, a quantity (a duration among them), and
/// an instant where the operation is one an instant has, a period
/// under a calendar offset. Text, booleans and null do not; such a
/// cell stays as it is when a scalar broadcasts over its structure.
///
/// An instant takes a span by `+` and `-` and gives a span by `-`
/// from an instant; that is all its arithmetic. Under any other
/// operator, or beside a scalar that is neither, it is a cell of
/// another type and is carried through (spec: Arithmetic over
/// structures, "leaves every other cell as it is"). It was admitted
/// by its type alone, and a table with a column of dates was refused
/// whole under `* 2` (lang's finding of 2026-11-28).
fn admits(op: ArithOp, cell: &Value, scalar: &Value, scalar_left: bool) -> bool {
    match cell {
        Value::Int(_) | Value::Float(_) | Value::Quantity { .. } => true,
        Value::Instant { .. } => {
            let span = matches!(scalar, Value::Quantity { base, .. } if base == "s");
            let instant = matches!(scalar, Value::Instant { .. });
            // A calendar offset moves an instant, forward and back
            // (`cell + 1y`, `1y + cell`, `cell - 1y`), as between two
            // lone values. A span alone was counted, so a list of
            // instants under `+ 1y` was left as it was, with no word,
            // where `+ 1d` moved every one (found with L96,
            // 2026-12-22).
            let offset = calendar_offset(scalar);
            match op {
                // `cell + span`, `span + cell`
                ArithOp::Add => span || offset,
                ArithOp::Sub if offset => !scalar_left,
                // `cell - span`, and the span between two instants
                // either way; `span - cell` is not defined
                ArithOp::Sub | ArithOp::Monus => instant || (span && !scalar_left),
                _ => false,
            }
        }
        // A period is moved by a calendar offset and keeps its grain,
        // and takes nothing else.
        Value::Period { .. } => {
            calendar_offset(scalar)
                && match op {
                    ArithOp::Add => true,
                    ArithOp::Sub => !scalar_left,
                    _ => false,
                }
        }
        _ => false,
    }
}

/// The two dimensions of a cell and of the scalar it meets, where
/// `+`, `-` and the monus do not bring them together: a quantity
/// beside a quantity of another dimension, or beside a bare number,
/// which is a quantity of dimension one (the user's ruling of
/// 2026-11-29: "Bare number is also a quantity with dimension=1, so
/// the behavior must not be different"). `None` where the operation
/// is defined, and under `*` and `div`, which meet any dimension. A
/// quantity of dimension one (a ratio, a percent) meets a number by
/// the arithmetic's own rule.
///
/// Between two lone values this pair is a refusal; over a structure
/// the cell is left as it is, as a cell whose type does not admit
/// the operation is, and the run is told ([`carried`]).
fn unlike_under(op: ArithOp, cell: &Value, scalar: &Value) -> Option<(String, String)> {
    if !matches!(op, ArithOp::Add | ArithOp::Sub | ArithOp::Monus) {
        return None;
    }
    // `Some(None)` a bare number, `Some(Some(base))` a quantity
    let of = |v: &Value| -> Option<Option<String>> {
        match v {
            Value::Int(_) | Value::Float(_) => Some(None),
            Value::Quantity { base, .. } => Some(Some(base.clone())),
            _ => None,
        }
    };
    let name = |d: Option<String>| d.unwrap_or_else(|| crate::stdlib::compare::BARE.to_string());
    match (of(cell)?, of(scalar)?) {
        (None, None) => None,
        (Some(a), Some(b)) if a == b => None,
        (Some(one), None) | (None, Some(one)) if one == "1" => None,
        (a, b) => Some((name(a), name(b))),
    }
}

/// The cells one scalar's operation left as they were for their
/// dimension: their count, and the first with the scalar it met and
/// what each is of.
#[derive(Default)]
pub(crate) struct Carried {
    count: usize,
    first: Option<[String; 4]>,
}

impl Carried {
    /// The count and the first cell, where any was left.
    pub(crate) fn met(self) -> Option<(usize, [String; 4])> {
        self.first.map(|first| (self.count, first))
    }
}

thread_local! {
    /// The cells left for their dimension, while an operation over a
    /// structure listens.
    static CARRIED: std::cell::RefCell<Option<Carried>> = const { std::cell::RefCell::new(None) };
}

/// Run `f`, one operation over a structure, and say which cells it
/// left as they were for their dimension.
pub(crate) fn listening_to_carried<T>(f: impl FnOnce() -> T) -> (T, Carried) {
    let outer = CARRIED.replace(Some(Carried::default()));
    let out = f();
    let met = CARRIED.replace(outer).unwrap_or_default();
    (out, met)
}

/// Note a cell left as it is for its dimension.
fn carried(cell: &Value, scalar: &Value, of_cell: String, of_scalar: String) {
    CARRIED.with(|slot| {
        if let Some(met) = slot.borrow_mut().as_mut() {
            met.count += 1;
            if met.first.is_none() {
                met.first = Some([cell.to_quarb(), scalar.to_quarb(), of_cell, of_scalar]);
            }
        }
    });
}

/// The kind words for the refusals.
fn kind(v: &Value) -> String {
    crate::stdlib::kind_of(v)
}

/// Two indexed tables under an operator: the same index shape and
/// data header; the rows aligned on the index — the union of the
/// labels in order first met, a label on one side alone giving
/// null cells, a label on several rows pairing its n-th rows — the
/// data cells combined, the labels kept.
fn labeled_broadcast(
    op: ArithOp,
    t: &crate::Table,
    u: &crate::Table,
    scale: UnitScale,
) -> Result<Value, String> {
    let sym = op.symbol();
    let names =
        |x: &crate::Table| -> Vec<String> { (0..x.width()).map(|j| x.column_name(j)).collect() };
    let (tn, un) = (names(t), names(u));
    if t.index != u.index || tn[t.index..] != un[u.index..] {
        return Err(format!(
            "{sym}: the tables differ in shape, {} and {} (and in their headers: {} against {})",
            t.dims(),
            u.dims(),
            tn.join(", "),
            un.join(", ")
        ));
    }
    let k = t.index;
    // the two indexes agree on a type, level by level, first
    let pairs: Vec<(usize, usize)> = (0..k).map(|j| (j, j)).collect();
    if let Some((ta, ua)) = crate::stdlib::agreed_keys(sym, t, u, &pairs)? {
        return labeled_broadcast(op, &ta, &ua, scale);
    }
    let w = t.width();
    // the rows of each side by (label, its n-th occurrence), the
    // labels equal as values (spec: Indexed tables): the union in
    // the order first met
    let mut classes = crate::value::LabelIndex::new();
    let mut slots: Vec<(usize, usize)> = Vec::new();
    let mut labels: std::collections::HashMap<(usize, usize), Vec<Value>> =
        std::collections::HashMap::new();
    let mut side = |x: &crate::Table,
                    slots: &mut Vec<(usize, usize)>|
     -> std::collections::HashMap<(usize, usize), Vec<Value>> {
        let mut seen = crate::value::Occurrences::new();
        let mut rows = std::collections::HashMap::new();
        for r in x.rows() {
            let r = r.cells();
            let slot = seen.next(&mut classes, &r[..k]);
            if !labels.contains_key(&slot) {
                labels.insert(slot, r[..k].to_vec());
                slots.push(slot);
            }
            rows.insert(slot, r);
        }
        rows
    };
    let left = side(t, &mut slots);
    let right = side(u, &mut slots);
    let rows = slots
        .iter()
        .map(|slot| {
            let (a, b) = (left.get(slot), right.get(slot));
            let l = &labels[slot];
            let mut row = l.clone();
            for j in k..w {
                row.push(match (a, b) {
                    (Some(a), Some(b)) => broadcast(op, &a[j], &b[j], scale)?,
                    _ => Value::Null,
                });
            }
            Ok(row)
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Value::table(t.rebuild(rows)?))
}

/// An arithmetic operator applied with broadcasting (spec:
/// Arithmetic over structures): cell by cell where an operand is a
/// list, a record or a table, the lower-dimensional operand
/// stretched along the higher one's last axis, the result in the
/// higher shape whichever side it stands on. A scalar applies to
/// every cell whose type admits the operation and leaves the other
/// cells as they are; two structures of one shape combine cell by
/// cell; a list against a table goes coordinate by column, against
/// a record coordinate by field; a mismatch is refused naming the
/// dimensions. A table's columns re-type after. `x` is the matrix
/// product.
pub(crate) fn broadcast(
    op: ArithOp,
    left: &Value,
    right: &Value,
    scale: UnitScale,
) -> Result<Value, String> {
    if op == ArithOp::MatMul {
        return matmul(left, right, scale);
    }
    let sym = op.symbol();
    match (left, right) {
        (l, r) if !is_structure(l) && !is_structure(r) => Ok(arith(op, l, r, scale)),
        // Two indexed tables: aligned by label, the index kept
        // (ruling 2026-11-05: a record read off an indexed table
        // meets another by label).
        (Value::Table(t), Value::Table(u)) if t.index > 0 && u.index > 0 => {
            labeled_broadcast(op, t, u, scale)
        }
        // Two tables: the same header and dimensions, cell by cell.
        (Value::Table(t), Value::Table(u)) => {
            if t.header != u.header || t.n_rows() != u.n_rows() || t.width() != u.width() {
                return Err(format!(
                    "{sym}: the tables differ in shape, {} and {}{}",
                    t.dims(),
                    u.dims(),
                    if t.header != u.header {
                        " (and in their headers)"
                    } else {
                        ""
                    }
                ));
            }
            let rows = t
                .rows()
                .zip(u.rows())
                .map(|(a, b)| {
                    a.iter()
                        .zip(b.iter())
                        .map(|(x, y)| broadcast(op, &x, &y, scale))
                        .collect::<Result<Vec<_>, _>>()
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::table(t.rebuild(rows)?))
        }
        // A list against a table: coordinate by column.
        (Value::Table(t), Value::List(v)) | (Value::List(v), Value::Table(t)) => {
            let list_left = matches!(left, Value::List(_));
            if v.len() != t.width() {
                return Err(format!(
                    "{sym}: a list of {} against a table of {} columns: a list goes coordinate by column",
                    v.len(),
                    t.width()
                ));
            }
            let types = t.types();
            let names: Vec<String> = match &t.header {
                Some(h) => h.clone(),
                None => (1..=t.width()).map(|j| j.to_string()).collect(),
            };
            for (j, coord) in v.iter().enumerate() {
                let admitted = matches!(
                    types[j],
                    crate::ColumnType::Integer
                        | crate::ColumnType::Float
                        | crate::ColumnType::Duration
                        | crate::ColumnType::Instant
                        | crate::ColumnType::Quantity
                );
                if !matches!(coord, Value::Null) && !admitted {
                    return Err(format!(
                        "{sym}: column '{}' is {} and takes no {sym}; a null coordinate leaves it as it is",
                        names[j],
                        types[j].word()
                    ));
                }
            }
            let rows = t
                .rows()
                .map(|r| {
                    r.iter()
                        .zip(v.iter())
                        .map(|(cell, coord)| {
                            if matches!(coord, Value::Null) || matches!(cell, Value::Null) {
                                Ok(cell)
                            } else if list_left {
                                broadcast(op, coord, &cell, scale)
                            } else {
                                broadcast(op, &cell, coord, scale)
                            }
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::table(t.rebuild(rows)?))
        }
        (Value::Table(_), Value::Record(_)) | (Value::Record(_), Value::Table(_)) => Err(format!(
            "{sym}: a record against a table has no rule; a list goes coordinate by column, a record of one shape against a record"
        )),
        // A scalar over a table: every admitting cell, the others as
        // they are, and a list column's cell item by item (spec: The
        // Table, List columns, "Arithmetic over the column is item by
        // item"). (A list cell was left as it was: `#(@(n; @m); %(5;
        // @(1; 2))) | $_ * 2` answered `%(10; @(1; 2))`, where the
        // column alone, `$_:@m * 2`, answers `@(@(2; 4))`. Lang's
        // finding of 2026-12-18.)
        (Value::Table(t), s) | (s, Value::Table(t)) => {
            let scalar_left = !matches!(left, Value::Table(_));
            let rows = t
                .rows()
                .map(|r| {
                    r.iter()
                        .map(|cell| {
                            Ok(if is_list(&cell) {
                                if scalar_left {
                                    broadcast(op, s, &cell, scale)?
                                } else {
                                    broadcast(op, &cell, s, scale)?
                                }
                            } else if !admits(op, &cell, s, scalar_left) {
                                cell.clone()
                            } else if let Some((of_cell, of_scalar)) = unlike_under(op, &cell, s) {
                                carried(&cell, s, of_cell, of_scalar);
                                cell.clone()
                            } else if scalar_left {
                                arith(op, s, &cell, scale)
                            } else {
                                arith(op, &cell, s, scale)
                            })
                        })
                        .collect::<Result<Vec<Value>, String>>()
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(Value::table(t.rebuild(rows)?))
        }
        // Two lists: of one length, item by item; a list of lists
        // against the shorter list along the last axis.
        (Value::List(a), Value::List(b)) => {
            // The lower-dimensional list stretches along the last
            // axis of the higher: a list of lists against a flat
            // list takes it row by row.
            let flat = |l: &[Value]| l.iter().all(|x| !matches!(x, Value::List(_)));
            let nested =
                |l: &[Value]| !l.is_empty() && l.iter().all(|x| matches!(x, Value::List(_)));
            if nested(a) && flat(b) {
                return Ok(Value::list(
                    a.iter()
                        .map(|x| broadcast(op, x, right, scale))
                        .collect::<Result<Vec<_>, _>>()?,
                ));
            }
            if flat(a) && nested(b) {
                return Ok(Value::list(
                    b.iter()
                        .map(|y| broadcast(op, left, y, scale))
                        .collect::<Result<Vec<_>, _>>()?,
                ));
            }
            if a.len() == b.len() {
                return Ok(Value::list(
                    a.iter()
                        .zip(b.iter())
                        .map(|(x, y)| broadcast(op, x, y, scale))
                        .collect::<Result<Vec<_>, _>>()?,
                ));
            }
            Err(format!(
                "{sym}: lists of {} and {} elements differ in shape",
                a.len(),
                b.len()
            ))
        }
        // A list against a record: coordinate by field in order.
        (Value::Record(f), Value::List(v)) | (Value::List(v), Value::Record(f)) => {
            let list_left = matches!(left, Value::List(_));
            if v.len() != f.len() {
                return Err(format!(
                    "{sym}: a list of {} against a record of {} fields: a list goes coordinate by field",
                    v.len(),
                    f.len()
                ));
            }
            let fields = f
                .iter()
                .zip(v.iter())
                .map(|((k, cell), coord)| {
                    if matches!(coord, Value::Null) || matches!(cell, Value::Null) {
                        return Ok((k.clone(), cell.clone()));
                    }
                    if !is_structure(cell) && !admits(op, cell, coord, list_left) {
                        return Err(format!(
                            "{sym}: field '{k}' is {} and takes no {sym}",
                            kind(cell)
                        ));
                    }
                    let v = if list_left {
                        broadcast(op, coord, cell, scale)?
                    } else {
                        broadcast(op, cell, coord, scale)?
                    };
                    Ok((k.clone(), v))
                })
                .collect::<Result<Vec<_>, _>>()?;
            // the keys as the values they are, and the declarations,
            // each casting what was computed for its field (values W2)
            Ok(Value::Record(
                f.with_values_cast(fields.into_iter().map(|(_, v)| v).collect())
                    .map_err(|e| format!("{sym}: {e}"))?,
            ))
        }
        // Two records: the same field names, field by field.
        // Two records ALIGN BY KEY (spec: Structured Values, draft
        // 166): the union of the keys in first-met order, as values
        // (1 and "1" two keys), null where a side lacks one; the
        // keys kept typed as they are.
        (Value::Record(a), Value::Record(b)) => {
            let mut met = crate::value::LabelIndex::new();
            let mut keys: Vec<Value> = Vec::new();
            for k in a.key_values().into_iter().chain(b.key_values()) {
                if met.intern(std::slice::from_ref(&k)).1 {
                    keys.push(k);
                }
            }
            let cell = |r: &crate::value::Record, k: &Value| -> Value {
                r.find_key(k).map(|i| r[i].1.clone()).unwrap_or(Value::Null)
            };
            let pairs = keys
                .iter()
                .map(|k| {
                    Ok::<_, String>((k.clone(), broadcast(op, &cell(a, k), &cell(b, k), scale)?))
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Value::Record(crate::value::Record::keyed(pairs)))
        }
        // A scalar over a list or a record: every admitting cell,
        // a nested structure recursively, the others as they are.
        (Value::List(a), s) | (s, Value::List(a)) => {
            let scalar_left = !matches!(left, Value::List(_));
            Ok(Value::list(
                a.iter()
                    .map(|cell| {
                        if is_structure(cell) {
                            if scalar_left {
                                broadcast(op, s, cell, scale)
                            } else {
                                broadcast(op, cell, s, scale)
                            }
                        } else if !admits(op, cell, s, scalar_left) {
                            Ok(cell.clone())
                        } else if let Some((of_cell, of_scalar)) = unlike_under(op, cell, s) {
                            carried(cell, s, of_cell, of_scalar);
                            Ok(cell.clone())
                        } else if scalar_left {
                            Ok(arith(op, s, cell, scale))
                        } else {
                            Ok(arith(op, cell, s, scale))
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            ))
        }
        (Value::Record(f), s) | (s, Value::Record(f)) => {
            let scalar_left = !matches!(left, Value::Record(_));
            // the keys as the values they are, and the declarations,
            // each casting what was computed for its field: a
            // declared field "casts its value on build and keeps the
            // type" (spec: Record). (`%(a<int> = 2) | $_ * 1.5`
            // answered `%(a = 3.0)` under a header that still said
            // `:a<int>`, where the declared column casts. The review
            // of 2026-12-17, values W2.)
            Ok(Value::Record(
                f.with_values_cast(
                    f.iter()
                        .map(|(_, cell)| {
                            let v = if is_structure(cell) {
                                if scalar_left {
                                    broadcast(op, s, cell, scale)?
                                } else {
                                    broadcast(op, cell, s, scale)?
                                }
                            } else if !admits(op, cell, s, scalar_left) {
                                cell.clone()
                            } else if let Some((of_cell, of_scalar)) = unlike_under(op, cell, s) {
                                carried(cell, s, of_cell, of_scalar);
                                cell.clone()
                            } else if scalar_left {
                                arith(op, s, cell, scale)
                            } else {
                                arith(op, cell, s, scale)
                            };
                            Ok::<_, String>(v)
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                )
                .map_err(|e| format!("{sym}: {e}"))?,
            ))
        }
        (l, r) => Ok(arith(op, l, r, scale)),
    }
}

/// A vector: a list of numbers, non-empty.
fn vector(v: &Value) -> Option<&[Value]> {
    match v {
        Value::List(l)
            if !l.is_empty()
                && l.iter()
                    .all(|x| matches!(x, Value::Int(_) | Value::Float(_))) =>
        {
            Some(l)
        }
        _ => None,
    }
}

/// A matrix: an array (a table without a header) whose columns are
/// all numeric, non-empty.
fn matrix(v: &Value) -> Option<&crate::Table> {
    match v {
        Value::Table(t)
            if t.header.is_none()
                && t.n_rows() != 0
                && t.width() > 0
                && t.types().iter().all(|c| {
                    matches!(c, crate::ColumnType::Integer | crate::ColumnType::Float)
                })
                && t.rows()
                    .flat_map(|r| r.iter())
                    .all(|c| !matches!(c, Value::Null)) =>
        {
            Some(t)
        }
        _ => None,
    }
}

/// The dot product of two equal-length numeric rows.
fn dot(a: impl Iterator<Item = Value>, b: impl Iterator<Item = Value>, scale: UnitScale) -> Value {
    a.zip(b).fold(Value::Int(0), |acc, (x, y)| {
        arith(
            ArithOp::Add,
            &acc,
            &arith(ArithOp::Mul, &x, &y, scale),
            scale,
        )
    })
}

/// `x` — the matrix product (spec: The matrix): a matrix times a
/// vector is the vector of the row sums, a vector times a matrix
/// the vector of the column sums (the vector read as a row), a
/// matrix times a matrix a matrix, a vector times a vector of one
/// length their dot product; the inner dimensions must agree, and
/// anything else is refused by kind.
fn matmul(left: &Value, right: &Value, scale: UnitScale) -> Result<Value, String> {
    let column = |t: &crate::Table, j: usize| -> Vec<Value> { t.column_cells(j) };
    match (matrix(left), vector(left), matrix(right), vector(right)) {
        (Some(m), _, _, Some(v)) => {
            if m.width() != v.len() {
                return Err(format!(
                    "x: a matrix of {}×{} against a vector of {}: the inner dimensions differ ({} and {})",
                    m.n_rows(),
                    m.width(),
                    v.len(),
                    m.width(),
                    v.len()
                ));
            }
            Ok(Value::list(
                m.rows()
                    .map(|r| dot(r.iter(), v.iter().cloned(), scale))
                    .collect(),
            ))
        }
        (_, Some(v), Some(m), _) => {
            if v.len() != m.n_rows() {
                return Err(format!(
                    "x: a vector of {} against a matrix of {}×{}: the inner dimensions differ ({} and {})",
                    v.len(),
                    m.n_rows(),
                    m.width(),
                    v.len(),
                    m.n_rows()
                ));
            }
            Ok(Value::list(
                (0..m.width())
                    .map(|j| dot(v.iter().cloned(), column(m, j).into_iter(), scale))
                    .collect(),
            ))
        }
        (Some(m), _, Some(n), _) => {
            if m.width() != n.n_rows() {
                return Err(format!(
                    "x: matrices of {}×{} and {}×{}: the inner dimensions differ ({} and {})",
                    m.n_rows(),
                    m.width(),
                    n.n_rows(),
                    n.width(),
                    m.width(),
                    n.n_rows()
                ));
            }
            let rows = m
                .rows()
                .map(|r| {
                    (0..n.width())
                        .map(|j| dot(r.iter(), column(n, j).into_iter(), scale))
                        .collect()
                })
                .collect();
            Ok(Value::table(crate::Table::new(None, rows)))
        }
        (_, Some(v), _, Some(w)) => {
            if v.len() != w.len() {
                return Err(format!(
                    "x: vectors of {} and {}: the lengths differ",
                    v.len(),
                    w.len()
                ));
            }
            Ok(dot(v.iter().cloned(), w.iter().cloned(), scale))
        }
        _ => Err(format!(
            "x is the matrix product: it takes a numeric matrix (a headerless table whose columns are all numbers) or a vector (a list of numbers) on each side, and these are {} and {}",
            kind(left),
            kind(right)
        )),
    }
}

/// A unit-expression resolver for the unital reading's criterion
/// text — the adapter's [`crate::graph::adapter::ArborAdapter::unit_scale`],
/// threaded so custom units resolve where comparisons happen.
pub(crate) type UnitScale<'a> = &'a dyn Fn(&str) -> Option<(f64, String)>;
