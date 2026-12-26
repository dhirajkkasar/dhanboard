//! pdfplumber's `Page.extract_tables()` with its default settings: the "lines" strategy
//! both ways, edges snapped and joined within 3 points, cells from where edges cross, and
//! each cell's text.

// Positions are compared exactly, as Python compares them.
#![allow(clippy::float_cmp)]
// Boxes are (x0, top, x1, bottom), named as pdfplumber names them.
#![allow(clippy::many_single_char_names)]

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::budget::Budget;
use crate::plumber::{PlumberChar, cell_text, cluster, py_cmp};

/// `snap_tolerance`, `join_tolerance` and `intersection_tolerance`.
const TOLERANCE: f64 = 3.0;
/// `edge_min_length_prefilter`.
const PREFILTER: f64 = 1.0;
/// `edge_min_length`.
const MIN_LENGTH: f64 = 3.0;
/// Past this many crossings, or pairs of edges to test, a page is not searched for tables:
/// a real statement's tables have a few hundred.
const MAX_POINTS: usize = 5_000;
const MAX_PAIRS: usize = 20_000_000;

/// A line, rectangle or curve as pdfplumber's `page.objects` holds it.
#[derive(Clone, Debug)]
pub(crate) enum PlumberShape {
    Line(Boxed),
    Rect(Boxed),
    /// A curve's points, in pdfplumber's coordinates.
    Curve(Vec<(f64, f64)>),
}

/// An object's box in pdfplumber's coordinates, with pdfminer's width and height.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Boxed {
    pub x0: f64,
    pub x1: f64,
    pub top: f64,
    pub bottom: f64,
    pub width: f64,
    pub height: f64,
}

/// One edge: a horizontal or vertical line a table can be made of.
#[derive(Clone, Copy, Debug)]
struct Edge {
    x0: f64,
    x1: f64,
    top: f64,
    bottom: f64,
    width: f64,
    height: f64,
    /// `orientation`: `Some(true)` vertical, `Some(false)` horizontal, `None` neither.
    vertical: Option<bool>,
}

impl Edge {
    fn from_box(b: &Boxed, vertical: Option<bool>) -> Edge {
        Edge {
            x0: b.x0,
            x1: b.x1,
            top: b.top,
            bottom: b.bottom,
            width: b.width,
            height: b.height,
            vertical,
        }
    }

    /// `filter_edges`: the length along the edge's own direction.
    fn length(&self) -> f64 {
        if self.vertical == Some(true) {
            self.height
        } else {
            self.width
        }
    }

    /// `obj_to_bbox`, as a key: `-0.0` and `0.0` are the same, as in Python.
    fn bbox_key(&self) -> [u64; 4] {
        [key(self.x0), key(self.top), key(self.x1), key(self.bottom)]
    }
}

fn key(x: f64) -> u64 {
    (x + 0.0).to_bits()
}

/// `page.edges`: lines, then rectangles' four sides, then curves' segments.
fn page_edges(shapes: &[PlumberShape]) -> Vec<Edge> {
    let mut lines = Vec::new();
    let mut rects = Vec::new();
    let mut curves = Vec::new();
    for shape in shapes {
        match shape {
            PlumberShape::Line(b) => lines.push(Edge::from_box(b, Some(b.top != b.bottom))),
            PlumberShape::Rect(r) => {
                let top = Edge {
                    bottom: r.top,
                    height: 0.0,
                    ..Edge::from_box(r, Some(false))
                };
                let bottom = Edge {
                    top: r.top + r.height,
                    height: 0.0,
                    ..Edge::from_box(r, Some(false))
                };
                let left = Edge {
                    x1: r.x0,
                    width: 0.0,
                    ..Edge::from_box(r, Some(true))
                };
                let right = Edge {
                    x0: r.x1,
                    width: 0.0,
                    ..Edge::from_box(r, Some(true))
                };
                rects.extend([top, bottom, left, right]);
            }
            PlumberShape::Curve(pts) => {
                for pair in pts.windows(2) {
                    let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
                    let vertical = if ax == bx {
                        Some(true)
                    } else if ay == by {
                        Some(false)
                    } else {
                        None
                    };
                    curves.push(Edge {
                        x0: py_min(ax, bx),
                        x1: py_max(ax, bx),
                        top: py_min(ay, by),
                        bottom: py_max(ay, by),
                        width: (ax - bx).abs(),
                        height: (ay - by).abs(),
                        vertical,
                    });
                }
            }
        }
    }
    lines.extend(rects);
    lines.extend(curves);
    lines
}

/// Python's `min(a, b)` and `max(a, b)`: the first unless the second is strictly beyond it.
fn py_min(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

fn py_max(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

/// `snap_objects`: moves each edge in a cluster to the cluster's average position.
fn snap(edges: &[Edge], vertical: bool) -> Vec<Edge> {
    let pos = |e: &Edge| if vertical { e.x0 } else { e.top };
    let mut out = Vec::with_capacity(edges.len());
    for group in cluster(edges, pos, TOLERANCE, false) {
        #[allow(clippy::cast_precision_loss)] // a count of edges
        let avg = py_sum(group.iter().map(pos)) / group.len() as f64;
        for mut e in group {
            let d = avg - pos(&e);
            if vertical {
                e.x0 += d;
                e.x1 += d;
            } else {
                e.top += d;
                e.bottom += d;
            }
            out.push(e);
        }
    }
    out
}

/// Python's `sum()` of floats, which since 3.12 adds with Neumaier's compensation.
fn py_sum(values: impl Iterator<Item = f64>) -> f64 {
    let (mut hi, mut lo) = (0.0f64, 0.0f64);
    for x in values {
        let t = hi + x;
        lo += if hi.abs() >= x.abs() {
            (hi - t) + x
        } else {
            (x - t) + hi
        };
        hi = t;
    }
    if lo != 0.0 && lo.is_finite() {
        hi + lo
    } else {
        hi
    }
}

/// `join_edge_group`: joins edges on one line that touch or nearly touch.
fn join(mut group: Vec<Edge>, vertical: bool) -> Vec<Edge> {
    let start = |e: &Edge| if vertical { e.top } else { e.x0 };
    let end = |e: &Edge| if vertical { e.bottom } else { e.x1 };
    group.sort_by(|a, b| py_cmp(start(a), start(b)));
    let mut joined: Vec<Edge> = Vec::new();
    for e in group {
        let Some(last) = joined.last_mut() else {
            joined.push(e);
            continue;
        };
        if start(&e) <= end(last) + TOLERANCE {
            if end(&e) > end(last) {
                // `resize_object`
                if vertical {
                    let diff = e.bottom - last.bottom;
                    last.bottom = e.bottom;
                    last.height += diff;
                } else {
                    last.x1 = e.x1;
                    last.width = e.x1 - last.x0;
                }
            }
        } else {
            joined.push(e);
        }
    }
    joined
}

/// `TableFinder.get_edges` with the "lines" strategy both ways.
fn table_edges(shapes: &[PlumberShape]) -> Vec<Edge> {
    let edges = page_edges(shapes);
    let v: Vec<Edge> = edges
        .iter()
        .filter(|e| e.vertical == Some(true) && e.length() >= PREFILTER)
        .copied()
        .collect();
    let h: Vec<Edge> = edges
        .iter()
        .filter(|e| e.vertical == Some(false) && e.length() >= PREFILTER)
        .copied()
        .collect();
    // `merge_edges`: snap, then sort by (orientation, position) and join each line.
    let mut snapped = snap(&v, true);
    snapped.extend(snap(&h, false));
    let group = |e: &Edge| -> (bool, f64) {
        if e.vertical == Some(true) {
            (true, e.x0)
        } else {
            (false, e.top)
        }
    };
    snapped.sort_by(|a, b| {
        let (ga, gb) = (group(a), group(b));
        ga.0.cmp(&gb.0).then(py_cmp(ga.1, gb.1))
    });
    let mut merged = Vec::new();
    let mut i = 0;
    while i < snapped.len() {
        let g = group(&snapped[i]);
        let mut j = i + 1;
        while j < snapped.len() && group(&snapped[j]) == g {
            j += 1;
        }
        merged.extend(join(snapped[i..j].to_vec(), g.0));
        i = j;
    }
    merged.retain(|e| e.length() >= MIN_LENGTH);
    merged
}

/// A crossing point, as a key.
type Point = (f64, f64);

fn point_key(p: Point) -> (u64, u64) {
    (key(p.0), key(p.1))
}

/// Which edges meet at each crossing: `edges_to_intersections`, with each edge's box as a
/// small number so that sets of them compare quickly.
struct Crossings {
    points: Vec<Point>,
    at: HashMap<(u64, u64), (Vec<usize>, Vec<usize>)>,
}

fn crossings(edges: &[Edge]) -> Option<Crossings> {
    let mut ids: HashMap<[u64; 4], usize> = HashMap::new();
    let mut id_of = |e: &Edge| {
        let n = ids.len();
        *ids.entry(e.bbox_key()).or_insert(n)
    };
    let mut v: Vec<&Edge> = edges.iter().filter(|e| e.vertical == Some(true)).collect();
    let mut h: Vec<&Edge> = edges.iter().filter(|e| e.vertical == Some(false)).collect();
    if v.len().saturating_mul(h.len()) > MAX_PAIRS {
        return None;
    }
    v.sort_by(|a, b| py_cmp(a.x0, b.x0).then(py_cmp(a.top, b.top)));
    h.sort_by(|a, b| py_cmp(a.top, b.top).then(py_cmp(a.x0, b.x0)));
    let mut points = Vec::new();
    let mut at: HashMap<(u64, u64), (Vec<usize>, Vec<usize>)> = HashMap::new();
    for ve in &v {
        let vid = id_of(ve);
        for he in &h {
            if ve.top <= he.top + TOLERANCE
                && ve.bottom >= he.top - TOLERANCE
                && ve.x0 >= he.x0 - TOLERANCE
                && ve.x0 <= he.x1 + TOLERANCE
            {
                let hid = id_of(he);
                let p = (ve.x0, he.top);
                let entry = at.entry(point_key(p)).or_insert_with(|| {
                    points.push(p);
                    (Vec::new(), Vec::new())
                });
                entry.0.push(vid);
                entry.1.push(hid);
                if points.len() > MAX_POINTS {
                    return None;
                }
            }
        }
    }
    Some(Crossings { points, at })
}

fn shares(a: &[usize], b: &[usize]) -> bool {
    a.iter().any(|x| b.contains(x))
}

/// `intersections_to_cells`: for each crossing, the smallest cell it is the top left of.
fn cells(c: &Crossings) -> Vec<[f64; 4]> {
    let mut points = c.points.clone();
    points.sort_by(|a, b| py_cmp(a.0, b.0).then(py_cmp(a.1, b.1)));
    let lists = |p: Point| &c.at[&point_key(p)];
    let connects = |p1: Point, p2: Point| {
        (p1.0 == p2.0 && shares(&lists(p1).0, &lists(p2).0))
            || (p1.1 == p2.1 && shares(&lists(p1).1, &lists(p2).1))
    };
    // The points on each horizontal line, in sorted order, so each point's `right` list
    // need not scan every point after it.
    let mut rows: HashMap<u64, Vec<usize>> = HashMap::new();
    for (i, p) in points.iter().enumerate() {
        rows.entry(key(p.1)).or_default().push(i);
    }
    let mut out = Vec::new();
    for (i, &pt) in points.iter().enumerate() {
        let below: Vec<Point> = points[i + 1..]
            .iter()
            .copied()
            .take_while(|x| x.0 == pt.0)
            .collect();
        let right: Vec<Point> = rows[&key(pt.1)]
            .iter()
            .filter(|j| **j > i)
            .map(|j| points[*j])
            .collect();
        'search: for &b in &below {
            if !connects(pt, b) {
                continue;
            }
            for &r in &right {
                if !connects(pt, r) {
                    continue;
                }
                let corner = (r.0, b.1);
                if c.at.contains_key(&point_key(corner))
                    && connects(corner, r)
                    && connects(corner, b)
                {
                    out.push([pt.0, pt.1, corner.0, corner.1]);
                    break 'search;
                }
            }
        }
    }
    out
}

/// `cells_to_tables`: groups cells that share corners, top tables first.
fn group_cells(cells: Vec<[f64; 4]>) -> Vec<Vec<[f64; 4]>> {
    let corners =
        |c: &[f64; 4]| [(c[0], c[1]), (c[0], c[3]), (c[2], c[1]), (c[2], c[3])].map(point_key);
    let mut remaining = cells;
    let mut tables: Vec<Vec<[f64; 4]>> = Vec::new();
    let mut current: Vec<[f64; 4]> = Vec::new();
    let mut seen: std::collections::HashSet<(u64, u64)> = std::collections::HashSet::new();
    while !remaining.is_empty() {
        let before = current.len();
        let snapshot = remaining.clone();
        for cell in snapshot {
            let cs = corners(&cell);
            if current.is_empty() || cs.iter().any(|k| seen.contains(k)) {
                seen.extend(cs);
                current.push(cell);
                if let Some(pos) = remaining.iter().position(|r| r == &cell) {
                    remaining.remove(pos);
                }
            }
        }
        if current.len() == before {
            tables.push(std::mem::take(&mut current));
            seen.clear();
        }
    }
    if !current.is_empty() {
        tables.push(current);
    }
    let top_left = |t: &Vec<[f64; 4]>| {
        t.iter()
            .map(|c| (c[1], c[0]))
            .reduce(|a, b| {
                if tuple_cmp(b, a) == Ordering::Less {
                    b
                } else {
                    a
                }
            })
            .unwrap_or((0.0, 0.0))
    };
    tables.sort_by(|a, b| tuple_cmp(top_left(a), top_left(b)));
    tables.retain(|t| t.len() > 1);
    tables
}

fn tuple_cmp(a: (f64, f64), b: (f64, f64)) -> Ordering {
    py_cmp(a.0, b.0).then(py_cmp(a.1, b.1))
}

/// The characters, ordered by their vertical middles, so a row's can be found by search.
struct ByMiddle<'a> {
    chars: &'a [PlumberChar],
    order: Vec<(f64, usize)>,
}

impl<'a> ByMiddle<'a> {
    // `(a + b) / 2`, as Python writes it.
    #[allow(clippy::manual_midpoint)]
    fn new(chars: &'a [PlumberChar]) -> ByMiddle<'a> {
        let mut order: Vec<(f64, usize)> = chars
            .iter()
            .enumerate()
            .map(|(i, c)| ((c.top + c.bottom) / 2.0, i))
            .collect();
        order.retain(|(m, _)| !m.is_nan());
        order.sort_by(|a, b| py_cmp(a.0, b.0));
        ByMiddle { chars, order }
    }

    /// `char_in_bbox` for every character, in page order.
    #[allow(clippy::manual_midpoint)]
    fn inside(&self, b: &[f64; 4]) -> Vec<usize> {
        let from = self.order.partition_point(|(m, _)| *m < b[1]);
        let to = self.order.partition_point(|(m, _)| *m < b[3]);
        let mut hits: Vec<usize> = self.order[from..to.max(from)]
            .iter()
            .map(|(_, i)| *i)
            .filter(|i| {
                let c = &self.chars[*i];
                let h_mid = (c.x0 + c.x1) / 2.0;
                h_mid >= b[0] && h_mid < b[2]
            })
            .collect();
        hits.sort_unstable();
        hits
    }
}

/// `Table.extract`: rows of cells, each the text of the characters whose middles are in it.
/// `None` once the document's budget for tables is spent.
fn extract(
    cells: &[[f64; 4]],
    chars: &ByMiddle,
    budget: &mut Budget,
) -> Option<Vec<Vec<Option<String>>>> {
    let mut sorted = cells.to_vec();
    sorted.sort_by(|a, b| py_cmp(a[1], b[1]).then(py_cmp(a[0], b[0])));
    let mut xs: Vec<f64> = cells.iter().map(|c| c[0]).collect();
    xs.sort_by(|a, b| py_cmp(*a, *b));
    xs.dedup_by(|a, b| a == b);
    let mut table = Vec::new();
    let mut i = 0;
    while i < sorted.len() {
        let top = sorted[i][1];
        let mut j = i + 1;
        while j < sorted.len() && sorted[j][1] == top {
            j += 1;
        }
        let row_cells = &sorted[i..j];
        i = j;
        if !budget.table_cells(xs.len()) {
            return None;
        }
        let row: Vec<Option<[f64; 4]>> = xs
            .iter()
            .map(|x| row_cells.iter().rev().find(|c| c[0] == *x).copied())
            .collect();
        let present: Vec<[f64; 4]> = row.iter().flatten().copied().collect();
        let bbox = [
            present.iter().map(|c| c[0]).fold(f64::INFINITY, py_min),
            present.iter().map(|c| c[1]).fold(f64::INFINITY, py_min),
            present.iter().map(|c| c[2]).fold(f64::NEG_INFINITY, py_max),
            present.iter().map(|c| c[3]).fold(f64::NEG_INFINITY, py_max),
        ];
        let row_chars: Vec<usize> = chars.inside(&bbox);
        let mut out_row = Vec::with_capacity(row.len());
        for cell in &row {
            let Some(cell) = cell else {
                out_row.push(None);
                continue;
            };
            let in_cell: Vec<PlumberChar> = chars
                .inside(cell)
                .into_iter()
                .filter(|k| row_chars.binary_search(k).is_ok())
                .map(|k| chars.chars[k].clone())
                .collect();
            let bytes = in_cell.iter().map(|c| c.text.len()).sum();
            if !budget.cell_chars(in_cell.len(), bytes) {
                return None;
            }
            out_row.push(Some(if in_cell.is_empty() {
                String::new()
            } else {
                cell_text(&in_cell)
            }));
        }
        table.push(out_row);
    }
    Some(table)
}

/// `page.extract_tables()`. Once the document's budget for tables is spent, the tables found
/// so far are kept and no more are read.
pub(crate) fn extract_tables(
    shapes: &[PlumberShape],
    chars: &[PlumberChar],
    budget: &mut Budget,
) -> Vec<Vec<Vec<Option<String>>>> {
    let edges = table_edges(shapes);
    let Some(crossings) = crossings(&edges) else {
        return Vec::new();
    };
    let by_middle = ByMiddle::new(chars);
    let mut out = Vec::new();
    for t in group_cells(cells(&crossings)) {
        match extract(&t, &by_middle, budget) {
            Some(table) => out.push(table),
            None => break,
        }
    }
    out
}
