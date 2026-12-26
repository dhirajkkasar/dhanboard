//! Reading lopdf's objects the way pdfminer.six's `resolve1`, `num_value` and friends do.

use lopdf::{Dictionary, Document, Object, Stream};

use crate::budget::Budget;

/// How many references are followed before giving up on a chain.
const MAX_REFS: usize = 32;

/// The most bytes one stream may decode to.
pub(crate) const MAX_STREAM: usize = 16 << 20;

/// An object with references followed.
pub(crate) fn resolve<'a>(doc: &'a Document, mut obj: &'a Object) -> &'a Object {
    for _ in 0..MAX_REFS {
        match obj {
            Object::Reference(id) => match doc.get_object(*id) {
                Ok(next) => obj = next,
                Err(_) => return &Object::Null,
            },
            _ => return obj,
        }
    }
    &Object::Null
}

/// A dictionary entry with references followed, or `None` when it is missing or null.
pub(crate) fn get<'a>(doc: &'a Document, dict: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    match resolve(doc, dict.get(key).ok()?) {
        Object::Null => None,
        obj => Some(obj),
    }
}

/// A number, as `float()` reads one.
pub(crate) fn num(obj: &Object) -> Option<f64> {
    match obj {
        #[allow(clippy::cast_precision_loss)] // PDF numbers are far within 2^53
        Object::Integer(i) => Some(*i as f64),
        Object::Real(r) => Some(*r),
        Object::Boolean(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

/// `num_value`: a number, or 0 when the entry is not one.
pub(crate) fn num_or_zero(doc: &Document, dict: &Dictionary, key: &[u8]) -> f64 {
    get(doc, dict, key).and_then(num).unwrap_or(0.0)
}

/// `int_value`: an integer, or 0.
pub(crate) fn int_or_zero(doc: &Document, dict: &Dictionary, key: &[u8]) -> i64 {
    match get(doc, dict, key) {
        Some(Object::Integer(i)) => *i,
        _ => 0,
    }
}

/// A name's text.
pub(crate) fn name(obj: &Object) -> Option<String> {
    match obj {
        Object::Name(n) => Some(String::from_utf8_lossy(n).into_owned()),
        _ => None,
    }
}

/// A dictionary, or a stream's dictionary.
pub(crate) fn dict(obj: &Object) -> Option<&Dictionary> {
    match obj {
        Object::Dictionary(d) => Some(d),
        Object::Stream(s) => Some(&s.dict),
        _ => None,
    }
}

/// An array's items with references followed.
pub(crate) fn array<'a>(doc: &'a Document, obj: &'a Object) -> Vec<&'a Object> {
    match obj {
        Object::Array(items) => items.iter().map(|o| resolve(doc, o)).collect(),
        _ => Vec::new(),
    }
}

/// A stream's decoded bytes, or nothing when it cannot be decoded within the limits. Each
/// attempt is counted against the document's budget; a failed one as the per-stream limit.
pub(crate) fn stream_data(stream: &Stream, budget: &mut Budget) -> Option<Vec<u8>> {
    if !budget.decoding_left() {
        return None;
    }
    let data = if stream.dict.get(b"Filter").is_err() {
        (stream.content.len() <= MAX_STREAM).then(|| stream.content.clone())
    } else {
        stream.decompressed_content_with_limit(MAX_STREAM).ok()
    };
    let cost = data
        .as_ref()
        .map_or(MAX_STREAM, |d| d.len().max(stream.content.len()));
    if budget.decode(cost) { data } else { None }
}

/// Four numbers, as `safe_rect_list` reads a rectangle.
pub(crate) fn rect(doc: &Document, obj: &Object) -> Option<[f64; 4]> {
    let items = array(doc, obj);
    if items.len() < 4 {
        return None;
    }
    // Like `itertools.islice(value, 4)`: the first four count, the rest are ignored.
    Some([
        num(items[0])?,
        num(items[1])?,
        num(items[2])?,
        num(items[3])?,
    ])
}
