//! The windowed push's spans and its kernels (the user's rulings of
//! 2026-11-25).
//!
//! A windowed push runs its body once a thread over that thread's
//! neighbours within the span: n threads and a span of w neighbours
//! are n times w values read, and a running total over a context
//! (`.t@[..0](sum)`) n squared over two. Where the body is one of
//! five reducers alone, over the neighbours' topics, a kernel
//! answers for every thread of a list in one pass.
//!
//! A kernel answers only where its answer is the body's, to the
//! bit, and declines where it cannot promise that; the body is then
//! run as written. What decides it:
//!
//! - `count` is the number of neighbours, whatever they hold.
//! - `sum` and `mean` over a span open at its start (`[..0]`,
//!   `[..-1]`) are the careful sum's own state, read after each
//!   addition: the same additions in the same order as the body
//!   makes for that thread.
//! - `sum` and `mean` over any other span are differences of
//!   running totals, which a float does not give back exactly (the
//!   careful sum adds in the neighbours' order and a difference
//!   does not): whole numbers alone, and only where no partial sum
//!   could have overflowed in the body.
//! - `min` and `max` compare, and add nothing: one pass with a
//!   queue of the candidates, by the reducers' own comparison and
//!   their own choice among equals (the last).
//!
//! The values a kernel takes are plain numbers, an integer or a
//! finite float in the value itself. Text that reads as a number, a
//! quantity, a null among the values, a NaN: the reducers have
//! rules for each, and the body applies them.

use std::cmp::Ordering;
use std::collections::VecDeque;

use crate::stdlib::functions::CarefulSum;
use crate::syntax::ast::Span;
use crate::value::Value;

type Scale<'a> = &'a dyn Fn(&str) -> Option<(f64, String)>;

/// The window of the thread at `p` in a list of `n`: its first and
/// last place, an open end running to the list's edge; `None` where
/// the span holds no thread.
pub(crate) fn bounds(
    from: Option<i64>,
    to: Option<i64>,
    p: usize,
    n: usize,
) -> Option<(usize, usize)> {
    if n == 0 {
        return None;
    }
    let last = n as i64 - 1;
    // saturating: the offsets come from the query's text
    let p = p as i64;
    let lo = from.map_or(0, |a| p.saturating_add(a).max(0));
    let hi = to.map_or(last, |b| p.saturating_add(b).min(last));
    (lo <= hi).then_some((lo as usize, hi as usize))
}

/// The one place a single offset names, where the list has it.
pub(crate) fn place(offset: i64, p: usize, n: usize) -> Option<usize> {
    let at = (p as i64).saturating_add(offset);
    (at >= 0 && (at as u64) < n as u64).then_some(at as usize)
}

/// A reducer a kernel answers for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reducer {
    Count,
    Sum,
    Mean,
    Min,
    Max,
}

impl Reducer {
    /// The reducer a command's name is, an alias among them.
    pub(crate) fn named(name: &str) -> Option<Reducer> {
        match crate::syntax::registry::canonical(name) {
            "count" => Some(Reducer::Count),
            "sum" => Some(Reducer::Sum),
            "mean" => Some(Reducer::Mean),
            "min" => Some(Reducer::Min),
            "max" => Some(Reducer::Max),
            _ => None,
        }
    }
}

/// What each thread of a list files under `reducer` over its window
/// of `values`, the neighbours' topics in the list's order; `None`
/// where no kernel promises the body's answer.
pub(crate) fn reduce(
    reducer: Reducer,
    span: Span,
    values: &[Value],
    scale: Scale,
) -> Option<Vec<Value>> {
    let Span::Range(from, to) = span else {
        return None;
    };
    let n = values.len();
    match reducer {
        Reducer::Count => Some(
            (0..n)
                .map(|p| {
                    Value::Int(bounds(from, to, p, n).map_or(0, |(lo, hi)| (hi - lo + 1) as i64))
                })
                .collect(),
        ),
        Reducer::Sum | Reducer::Mean => {
            let mean = reducer == Reducer::Mean;
            if !values.iter().all(plain) {
                return None;
            }
            match from {
                None => Some(running(to, values, mean)),
                Some(_) => differences(from, to, values, mean),
            }
        }
        Reducer::Min | Reducer::Max => {
            if !values.iter().all(plain) {
                return None;
            }
            let want = if reducer == Reducer::Min {
                Ordering::Less
            } else {
                Ordering::Greater
            };
            Some(extremes(from, to, values, want, scale))
        }
    }
}

/// An integer, or a finite float.
fn plain(v: &Value) -> bool {
    match v {
        Value::Int(_) => true,
        Value::Float(f) => f.is_finite(),
        _ => false,
    }
}

/// `sum` and `mean` over a span open at its start: the careful sum's
/// state after each addition, the additions the body makes for that
/// thread, in its order.
fn running(to: Option<i64>, values: &[Value], mean: bool) -> Vec<Value> {
    let n = values.len();
    let mut acc = CarefulSum::default();
    let mut added = 0usize;
    (0..n)
        .map(|p| {
            let Some((_, hi)) = bounds(None, to, p, n) else {
                return Value::Null;
            };
            while added <= hi {
                match &values[added] {
                    Value::Int(k) => acc.add_whole(*k),
                    Value::Float(x) => acc.add(*x),
                    _ => unreachable!("plain values"),
                }
                added += 1;
            }
            if mean {
                Value::Float(acc.total() / added as f64)
            } else {
                match acc.exact() {
                    Some(k) => Value::Int(k),
                    None => Value::Float(acc.total()),
                }
            }
        })
        .collect()
}

/// `sum` and `mean` over a span closed at its start, by differences
/// of running totals: whole numbers alone, whose absolute values
/// together fit, so that no partial sum of any window overflowed in
/// the body either (it would have gone on as a float there).
fn differences(
    from: Option<i64>,
    to: Option<i64>,
    values: &[Value],
    mean: bool,
) -> Option<Vec<Value>> {
    let n = values.len();
    let mut totals = Vec::with_capacity(n + 1);
    totals.push(0i64);
    let (mut total, mut reach) = (0i64, 0i64);
    for v in values {
        let Value::Int(k) = v else {
            return None;
        };
        reach = reach.checked_add(k.checked_abs()?)?;
        total += k;
        totals.push(total);
    }
    Some(
        (0..n)
            .map(|p| {
                let Some((lo, hi)) = bounds(from, to, p, n) else {
                    return Value::Null;
                };
                let sum = totals[hi + 1] - totals[lo];
                if mean {
                    Value::Float(sum as f64 / (hi - lo + 1) as f64)
                } else {
                    Value::Int(sum)
                }
            })
            .collect(),
    )
}

/// `min` and `max`: the queue holds, of the window, the places that
/// beat every later one; its head is the reducers' answer, the last
/// of the equals (they keep the earlier value only where it beats
/// the later one).
fn extremes(
    from: Option<i64>,
    to: Option<i64>,
    values: &[Value],
    want: Ordering,
    scale: Scale,
) -> Vec<Value> {
    let n = values.len();
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut next = 0usize;
    (0..n)
        .map(|p| {
            let Some((lo, hi)) = bounds(from, to, p, n) else {
                return Value::Null;
            };
            while next <= hi {
                while let Some(&back) = queue.back() {
                    // (as the reducers read their values: what a
                    // text writes, [`crate::value::KeyReading::Auto`])
                    if crate::value::with_key_reading(Some(crate::value::KeyReading::Auto), || {
                        values[back].compare_with(&values[next], scale)
                    }) == want
                    {
                        break;
                    }
                    queue.pop_back();
                }
                queue.push_back(next);
                next += 1;
            }
            while queue.front().is_some_and(|&f| f < lo) {
                queue.pop_front();
            }
            queue.front().map_or(Value::Null, |&f| values[f].clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_units(_: &str) -> Option<(f64, String)> {
        None
    }

    #[test]
    fn the_bounds_of_a_window() {
        // closed, clipped at both edges
        assert_eq!(bounds(Some(-1), Some(1), 0, 4), Some((0, 1)));
        assert_eq!(bounds(Some(-1), Some(1), 3, 4), Some((2, 3)));
        // open at either end, and at both
        assert_eq!(bounds(None, Some(0), 2, 4), Some((0, 2)));
        assert_eq!(bounds(Some(0), None, 2, 4), Some((2, 3)));
        assert_eq!(bounds(None, None, 2, 4), Some((0, 3)));
        // no thread in the span
        assert_eq!(bounds(None, Some(-1), 0, 4), None);
        assert_eq!(bounds(Some(1), None, 3, 4), None);
        assert_eq!(bounds(Some(2), Some(1), 1, 4), None);
        assert_eq!(bounds(Some(0), Some(0), 0, 0), None);
        // offsets as large as the text can write
        assert_eq!(bounds(Some(i64::MIN), Some(i64::MAX), 1, 4), Some((0, 3)));
        assert_eq!(place(-1, 0, 4), None);
        assert_eq!(place(1, 3, 4), None);
        assert_eq!(place(-1, 3, 4), Some(2));
        assert_eq!(place(i64::MAX, 3, 4), None);
        assert_eq!(place(i64::MIN, 3, 4), None);
    }

    #[test]
    fn a_kernel_declines_what_it_cannot_promise() {
        let floats = [Value::Float(0.1), Value::Float(0.2), Value::Float(0.3)];
        // a float sum over a span closed at its start is the body's
        for r in [Reducer::Sum, Reducer::Mean] {
            assert!(reduce(r, Span::Range(Some(-1), Some(0)), &floats, &no_units).is_none());
            assert!(reduce(r, Span::Range(Some(0), None), &floats, &no_units).is_none());
            assert!(reduce(r, Span::Range(None, Some(0)), &floats, &no_units).is_some());
        }
        // whole numbers whose partial sums could overflow
        let large = [Value::Int(i64::MAX), Value::Int(1), Value::Int(-5)];
        assert!(
            reduce(
                Reducer::Sum,
                Span::Range(Some(-1), Some(0)),
                &large,
                &no_units
            )
            .is_none()
        );
        let least = [Value::Int(i64::MIN), Value::Int(1)];
        assert!(
            reduce(
                Reducer::Sum,
                Span::Range(Some(-1), Some(0)),
                &least,
                &no_units
            )
            .is_none()
        );
        // what is no plain number
        for odd in [
            Value::Null,
            Value::Str("7".to_string()),
            Value::Float(f64::NAN),
            Value::Float(f64::INFINITY),
        ] {
            let values = [Value::Int(1), odd];
            for r in [Reducer::Sum, Reducer::Mean, Reducer::Min, Reducer::Max] {
                assert!(
                    reduce(r, Span::Range(None, Some(0)), &values, &no_units).is_none(),
                    "{r:?} over {values:?}"
                );
            }
            // the count is the number of neighbours
            assert_eq!(
                reduce(
                    Reducer::Count,
                    Span::Range(None, Some(0)),
                    &values,
                    &no_units
                ),
                Some(vec![Value::Int(1), Value::Int(2)])
            );
        }
        // a single offset is one neighbour, not a list to reduce
        assert!(reduce(Reducer::Count, Span::One(-1), &floats, &no_units).is_none());
    }

    #[test]
    fn the_last_of_the_equals_is_the_extreme() {
        // 1 and 1.0 compare equal: the reducers answer the later
        let values = [Value::Int(1), Value::Float(1.0), Value::Int(2)];
        let min = reduce(Reducer::Min, Span::Range(None, None), &values, &no_units).unwrap();
        assert!(matches!(min[0], Value::Float(f) if f == 1.0), "{min:?}");
        let values = [Value::Float(2.0), Value::Int(2), Value::Int(1)];
        let max = reduce(Reducer::Max, Span::Range(None, None), &values, &no_units).unwrap();
        assert!(matches!(max[0], Value::Int(2)), "{max:?}");
    }
}
