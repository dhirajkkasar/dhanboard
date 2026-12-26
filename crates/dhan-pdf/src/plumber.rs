//! pdfplumber's characters, words and text with its default settings: `Page.extract_text()`
//! and the plain `utils.extract_text()` it uses for table cells.

// Positions are compared exactly, as Python compares them.
#![allow(clippy::float_cmp)]

use std::cmp::Ordering;
use std::rc::Rc;

/// A character as pdfplumber's `page.chars` holds it.
#[derive(Clone, Debug)]
pub(crate) struct PlumberChar {
    pub text: Rc<str>,
    pub x0: f64,
    pub x1: f64,
    pub top: f64,
    pub bottom: f64,
    pub upright: bool,
}

/// pdfplumber's default `x_tolerance` and `y_tolerance`.
const TOLERANCE: f64 = 3.0;

/// Python's comparison of two floats in a sort: equal when neither is less (so `-0.0`
/// and `0.0` are equal and keep their order).
pub(crate) fn py_cmp(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

/// Python's `str.isspace()`.
fn is_space(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

fn ligature(text: &str) -> &str {
    match text {
        "\u{fb00}" => "ff",
        "\u{fb03}" => "ffi",
        "\u{fb04}" => "ffl",
        "\u{fb01}" => "fi",
        "\u{fb02}" => "fl",
        "\u{fb06}" | "\u{fb05}" => "st",
        other => other,
    }
}

/// `cluster_list` then `make_cluster_dict`: each distinct value's cluster number.
fn cluster_ids(values: &[f64], tolerance: f64) -> Vec<usize> {
    let mut unique: Vec<f64> = values.to_vec();
    unique.sort_by(f64::total_cmp);
    unique.dedup_by(|a, b| a.to_bits() == b.to_bits() || a == b);
    let mut ids = Vec::with_capacity(unique.len());
    let mut id = 0;
    let mut last: Option<f64> = None;
    for x in &unique {
        if let Some(l) = last
            // Python's `x <= last + tolerance` keeps the group; anything else starts one.
            && !matches!(x.partial_cmp(&(l + tolerance)), Some(Ordering::Less | Ordering::Equal))
        {
            id += 1;
        }
        ids.push(id);
        last = Some(*x);
    }
    values
        .iter()
        .map(|v| {
            let i = unique.partition_point(|u| *u < *v);
            ids.get(i).copied().unwrap_or(0)
        })
        .collect()
}

/// `cluster_objects`: groups by cluster, keeping the order within each group.
pub(crate) fn cluster<T: Clone>(
    items: &[T],
    key: impl Fn(&T) -> f64,
    tolerance: f64,
    preserve_order: bool,
) -> Vec<Vec<T>> {
    let keys: Vec<f64> = items.iter().map(&key).collect();
    let ids = cluster_ids(&keys, tolerance);
    let mut tagged: Vec<(usize, &T)> = ids.into_iter().zip(items).collect();
    if !preserve_order {
        tagged.sort_by_key(|t| t.0);
    }
    let mut out: Vec<Vec<T>> = Vec::new();
    let mut last = None;
    for (id, item) in tagged {
        if last == Some(id) {
            if let Some(group) = out.last_mut() {
                group.push(item.clone());
            }
        } else {
            out.push(vec![item.clone()]);
            last = Some(id);
        }
    }
    out
}

/// A word: its characters and its top.
#[derive(Clone)]
pub(crate) struct Word {
    pub chars: Vec<PlumberChar>,
    top: f64,
}

fn begins_new_word(prev: &PlumberChar, curr: &PlumberChar, upright: bool) -> bool {
    let (ax, bx, cx, ay, cy) = if upright {
        (prev.x0, prev.x1, curr.x0, prev.top, curr.top)
    } else {
        (prev.top, prev.bottom, curr.top, prev.x0, curr.x0)
    };
    cx < ax || cx > bx + TOLERANCE || (cy - ay).abs() > TOLERANCE
}

/// `WordExtractor.iter_extract_tuples` with pdfplumber's defaults.
pub(crate) fn words(chars: &[PlumberChar]) -> Vec<Word> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let upright = chars[start].upright;
        let end = start
            + chars[start..]
                .iter()
                .take_while(|c| c.upright == upright)
                .count();
        let group = &chars[start..end];
        let lines = if upright {
            cluster(group, |c| c.top, TOLERANCE, false)
        } else {
            cluster(group, |c| c.x0, TOLERANCE, false)
        };
        for mut line in lines {
            if upright {
                line.sort_by(|a, b| py_cmp(a.x0, b.x0));
            } else {
                line.sort_by(|a, b| py_cmp(a.top, b.top).then(py_cmp(a.bottom, b.bottom)));
            }
            let mut current: Vec<PlumberChar> = Vec::new();
            let flush = |current: &mut Vec<PlumberChar>, out: &mut Vec<Word>| {
                if !current.is_empty() {
                    let top = current
                        .iter()
                        .map(|c| c.top)
                        .fold(f64::INFINITY, |m, t| if t < m { t } else { m });
                    out.push(Word {
                        chars: std::mem::take(current),
                        top,
                    });
                }
            };
            for c in line {
                if is_space(&c.text) {
                    flush(&mut current, &mut out);
                } else if c.text.is_empty() {
                    // `"" in ""` is true: an empty character is a word of its own.
                    flush(&mut current, &mut out);
                    current.push(c);
                    flush(&mut current, &mut out);
                } else if current
                    .last()
                    .is_some_and(|p| begins_new_word(p, &c, upright))
                {
                    flush(&mut current, &mut out);
                    current.push(c);
                } else {
                    current.push(c);
                }
            }
            flush(&mut current, &mut out);
        }
        start = end;
    }
    out
}

/// pdfplumber's `Page.extract_text()` with its defaults.
pub(crate) fn extract_text(chars: &[PlumberChar]) -> String {
    let words = words(chars);
    let mut out = String::new();
    for (i, line) in cluster(&words, |w| w.top, TOLERANCE, true)
        .into_iter()
        .enumerate()
    {
        if i > 0 {
            out.push('\n');
        }
        let mut line_len = 0usize;
        for word in line {
            if line_len > 0 {
                out.push(' ');
                line_len += 1;
            }
            for c in &word.chars {
                let letters = ligature(&c.text);
                out.push_str(letters);
                line_len += letters.chars().count();
            }
        }
    }
    out
}

/// `utils.extract_text(chars)` with its defaults, as `Table.extract` reads a cell: words,
/// then lines clustered by top (in order of the clusters), words joined by a space.
pub(crate) fn cell_text(chars: &[PlumberChar]) -> String {
    let words = words(chars);
    let lines = cluster(&words, |w| w.top, TOLERANCE, false);
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        for (j, word) in line.iter().enumerate() {
            if j > 0 {
                out.push(' ');
            }
            for c in &word.chars {
                out.push_str(ligature(&c.text));
            }
        }
    }
    out
}
