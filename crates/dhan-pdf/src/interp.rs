//! Runs a page's content streams as pdfminer.six's `PDFPageInterpreter` and
//! `PDFLayoutAnalyzer` do, and keeps each character it draws, in drawing order.

// The matrix arithmetic keeps pdfminer's names (a to f, x, y), so the two read side by side.
#![allow(clippy::many_single_char_names)]
// Points are compared exactly, as Python compares them.
#![allow(clippy::float_cmp)]

use std::collections::HashSet;
use std::rc::Rc;

use lopdf::{Dictionary, Document, Object, ObjectId};

use crate::font::{Font, FontKey, Shared};
use crate::pdfobj::{self, get, num, resolve, stream_data};
use crate::ps::{Lexer, Obj};

/// `(a, b, c, d, e, f)`.
pub(crate) type Matrix = [f64; 6];

pub(crate) const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `mult_matrix(m1, m0)`.
pub(crate) fn mult(m1: &Matrix, m0: &Matrix) -> Matrix {
    let [a1, b1, c1, d1, e1, f1] = *m1;
    let [a0, b0, c0, d0, e0, f0] = *m0;
    [
        a0 * a1 + c0 * b1,
        b0 * a1 + d0 * b1,
        a0 * c1 + c0 * d1,
        b0 * c1 + d0 * d1,
        a0 * e1 + c0 * f1 + e0,
        b0 * e1 + d0 * f1 + f0,
    ]
}

fn translate(m: &Matrix, x: f64, y: f64) -> Matrix {
    let [a, b, c, d, e, f] = *m;
    [a, b, c, d, x * a + y * c + e, x * b + y * d + f]
}

fn apply_pt(m: &Matrix, x: f64, y: f64) -> (f64, f64) {
    let [a, b, c, d, e, f] = *m;
    (a * x + c * y + e, b * x + d * y + f)
}

/// `apply_matrix_rect`: the box that holds a rectangle after the matrix.
pub(crate) fn apply_rect(m: &Matrix, r: [f64; 4]) -> [f64; 4] {
    let [x0, y0, x1, y1] = r;
    let (left1, bottom1) = apply_pt(m, x0, y0);
    let (right1, bottom2) = apply_pt(m, x1, y0);
    let (right2, top1) = apply_pt(m, x1, y1);
    let (left2, top2) = apply_pt(m, x0, y1);
    [
        py_min(&[left1, left2, right1, right2]),
        py_min(&[bottom1, bottom2, top1, top2]),
        py_max(&[left1, left2, right1, right2]),
        py_max(&[bottom1, bottom2, top1, top2]),
    ]
}

/// Python's `min()`: the first value that nothing later is less than.
fn py_min(v: &[f64]) -> f64 {
    v[1..].iter().fold(v[0], |m, x| if *x < m { *x } else { m })
}

fn py_max(v: &[f64]) -> f64 {
    v[1..].iter().fold(v[0], |m, x| if *x > m { *x } else { m })
}

/// One drawn character, in pdfminer's page space (origin at the bottom left).
#[derive(Clone, Debug)]
pub(crate) struct Char {
    pub text: Rc<str>,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub upright: bool,
}

/// What pdfminer makes of a painted path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShapeKind {
    Line,
    Rect,
    Curve,
}

/// A painted line, rectangle or curve: its points and box in page space.
#[derive(Clone, Debug)]
pub(crate) struct Shape {
    pub kind: ShapeKind,
    pub pts: Vec<(f64, f64)>,
    /// `(x0, y0, x1, y1)`.
    pub bbox: [f64; 4],
}

impl Shape {
    /// `LTCurve`: the points, and the box that holds them (`get_bound`).
    fn new(kind: ShapeKind, pts: Vec<(f64, f64)>) -> Shape {
        let mut b = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        for &(x, y) in &pts {
            b[0] = py_min(&[b[0], x]);
            b[1] = py_min(&[b[1], y]);
            b[2] = py_max(&[b[2], x]);
            b[3] = py_max(&[b[3], y]);
        }
        Shape { kind, pts, bbox: b }
    }
}

/// What a page holds once its contents have run, each list in drawing order.
#[derive(Default)]
pub(crate) struct Layout {
    pub chars: Vec<Char>,
    pub shapes: Vec<Shape>,
    /// Some shape was left out (a limit was reached), so the page's tables cannot be trusted.
    pub shapes_lost: bool,
}

/// One path segment: its operator, and the point it ends at (`h` ends where its subpath began).
#[derive(Clone, Copy)]
struct Segment {
    op: u8,
    end: Option<(f64, f64)>,
}

/// The most segments one path keeps.
const MAX_SEGMENTS: usize = 100_000;

/// How deep form `XObject`s may nest.
const MAX_DEPTH: usize = 12;
/// Operands nothing has used yet; operators take at most six, so older ones never matter.
const MAX_ARGS: usize = 1024;
/// How deep `q` may nest; a `q` past this is ignored.
const MAX_SAVES: usize = 1024;

#[derive(Clone)]
struct TextState {
    font: Option<Rc<Font>>,
    fontsize: f64,
    charspace: f64,
    wordspace: f64,
    scaling: f64,
    leading: f64,
    rise: f64,
    matrix: Matrix,
    linematrix: (f64, f64),
}

impl TextState {
    fn new() -> TextState {
        TextState {
            font: None,
            fontsize: 0.0,
            charspace: 0.0,
            wordspace: 0.0,
            scaling: 100.0,
            leading: 0.0,
            rise: 0.0,
            matrix: IDENTITY,
            linematrix: (0.0, 0.0),
        }
    }
}

/// The part of pdfminer's graphic state that decides how many operands `SC`, `SCN`, `sc`
/// and `scn` take: how many components the stroking and filling colour spaces have.
#[derive(Clone, Copy)]
struct Colours {
    stroke: usize,
    fill: usize,
}

impl Colours {
    /// `DeviceGray`, pdfminer's starting colour space.
    const GRAY: Colours = Colours { stroke: 1, fill: 1 };
}

/// The colour spaces pdfminer knows by name, and their component counts.
fn predefined(name: &[u8]) -> Option<usize> {
    Some(match name {
        b"DeviceGray" | b"CalGray" | b"Separation" | b"Indexed" | b"Pattern" => 1,
        b"CalRGB" | b"Lab" | b"DeviceRGB" => 3,
        b"DeviceCMYK" => 4,
        _ => return None,
    })
}

/// Runs one page.
pub(crate) struct Run<'a> {
    doc: &'a Document,
    shared: &'a mut Shared,
    out: Layout,
    /// The device's matrix, which text is drawn with. pdfminer sets it when a content
    /// stream starts and on `cm` and `Q`, and never puts it back when a form `XObject` ends,
    /// so page text after a form is drawn with the form's matrix until the next `cm` or `Q`.
    device_ctm: Matrix,
    /// Set once the document's budget is spent: nothing more is run.
    stopped: bool,
    keep_shapes: bool,
}

impl<'a> Run<'a> {
    pub(crate) fn new(doc: &'a Document, shared: &'a mut Shared) -> Run<'a> {
        Run {
            doc,
            shared,
            out: Layout::default(),
            device_ctm: IDENTITY,
            stopped: false,
            keep_shapes: true,
        }
    }

    /// Leaves out lines, rectangles and curves, when only text is wanted.
    pub(crate) fn without_shapes(mut self) -> Run<'a> {
        self.keep_shapes = false;
        self
    }

    pub(crate) fn finish(self) -> Layout {
        self.out
    }

    /// `render_contents`: runs streams with their resources and a starting matrix.
    pub(crate) fn contents(
        &mut self,
        resources: &Dictionary,
        streams: &[ObjectId],
        ctm: Matrix,
        parents: &HashSet<ObjectId>,
        depth: usize,
    ) {
        self.device_ctm = ctm;
        let Some(data) = self.decode_streams(streams, parents) else {
            return;
        };
        let mut scope: HashSet<ObjectId> = parents.clone();
        scope.extend(streams.iter().copied());
        let mut state = State {
            ctm,
            text: TextState::new(),
            colours: Colours::GRAY,
            path: Vec::new(),
            path_cut: false,
            gstack: Vec::new(),
            args: Vec::new(),
        };
        let mut lexer = Lexer::new(&data).with_inline_images();
        while let Some((_, obj)) = lexer.next_object() {
            if self.stopped {
                return;
            }
            let Obj::Keyword(word) = obj else {
                if state.args.len() >= MAX_ARGS {
                    state.args.drain(..MAX_ARGS / 2);
                }
                state.args.push(obj);
                continue;
            };
            if !self.shared.budget.operator() {
                self.stopped = true;
                return;
            }
            let Some(n) = arity(&word, state.colours) else {
                continue;
            };
            let args = if n == 0 {
                Vec::new()
            } else {
                let at = state.args.len().saturating_sub(n);
                state.args.split_off(at)
            };
            if args.len() != n {
                continue;
            }
            self.operator(&mut state, &word, &args, resources, &scope, depth);
        }
    }

    /// The streams' bytes, each followed by a line end (a token never runs from one stream
    /// into the next), leaving out any stream already running further up.
    fn decode_streams(
        &mut self,
        streams: &[ObjectId],
        parents: &HashSet<ObjectId>,
    ) -> Option<Vec<u8>> {
        let mut data = Vec::new();
        for id in streams {
            if parents.contains(id) {
                continue;
            }
            if let Ok(Object::Stream(s)) = self.doc.get_object(*id) {
                match stream_data(s, &mut self.shared.budget) {
                    Some(bytes) => data.extend_from_slice(&bytes),
                    None if !self.shared.budget.decoding_left() => {
                        self.stopped = true;
                        return None;
                    }
                    None => {}
                }
                data.push(b'\n');
            }
        }
        Some(data)
    }

    fn operator(
        &mut self,
        state: &mut State,
        word: &[u8],
        args: &[Obj],
        resources: &Dictionary,
        scope: &HashSet<ObjectId>,
        depth: usize,
    ) {
        match word {
            b"Do" => {
                if depth < MAX_DEPTH
                    && let Obj::Name(name) = &args[0]
                    && let Some(x) = get(self.doc, resources, b"XObject")
                        .and_then(pdfobj::dict)
                        .and_then(|d| d.get(name).ok())
                {
                    self.form(x, resources, &state.ctm, scope, depth);
                }
            }
            b"Tf" => {
                state.text.font = Some(self.font_named(resources, &args[0]));
                if let Some(size) = args[1].num() {
                    state.text.fontsize = size;
                }
            }
            b"CS" | b"cs" => {
                if let Obj::Name(name) = &args[0]
                    && let Some(n) = self.colour_space(resources, name)
                {
                    if word == b"CS" {
                        state.colours.stroke = n;
                    } else {
                        state.colours.fill = n;
                    }
                }
            }
            b"TJ" | b"Tj" | b"'" | b"\"" => self.text_operator(state, word, args),
            b"S" | b"s" | b"f" | b"f*" | b"B" | b"B*" | b"b" | b"b*" => {
                if matches!(word, b"s" | b"b" | b"b*") {
                    state.add_segment(b'h', None);
                }
                let path = std::mem::take(&mut state.path);
                if std::mem::take(&mut state.path_cut) {
                    self.out.shapes_lost = true;
                } else if self.keep_shapes {
                    self.paint(&path);
                }
            }
            other => {
                if state.operator(other, args) {
                    self.device_ctm = state.ctm;
                }
            }
        }
    }

    /// `Tf`'s font: the named one, or pdfminer's `get_font(None, {})` when there is none.
    /// Fonts are built when first used and kept for the rest of the document.
    fn font_named(&mut self, resources: &Dictionary, name: &Obj) -> Rc<Font> {
        let doc = self.doc;
        let entry = match name {
            Obj::Name(n) => get(doc, resources, b"Font")
                .and_then(pdfobj::dict)
                .and_then(|d| d.get(n).ok()),
            _ => None,
        };
        let key = match entry {
            Some(Object::Reference(id)) => FontKey::Object(*id),
            // A font written inline: where it sits in the loaded document names it.
            Some(inline) => FontKey::Inline(std::ptr::from_ref(inline) as usize),
            None => FontKey::Default,
        };
        if let Some(font) = self.shared.fonts.get(&key) {
            return font.clone();
        }
        let empty = Dictionary::new();
        let mut spec = entry
            .map(|e| resolve(doc, e))
            .and_then(pdfobj::dict)
            .unwrap_or(&empty);
        if !self.shared.budget.font() {
            spec = &empty;
        }
        let font = Rc::new(Font::new(doc, spec, 0, self.shared));
        self.shared.fonts.insert(key, font.clone());
        font
    }

    /// How many components a colour space named in `CS` or `cs` has, as pdfminer's `csmap`
    /// gives it: the resources' own `ColorSpace` entries, else the predefined names.
    fn colour_space(&self, resources: &Dictionary, name: &[u8]) -> Option<usize> {
        let doc = self.doc;
        let own = get(doc, resources, b"ColorSpace")
            .and_then(pdfobj::dict)
            .and_then(|d| get(doc, d, name));
        let Some(spec) = own else {
            return predefined(name);
        };
        let items = pdfobj::array(doc, spec);
        let first = match spec {
            Object::Array(_) => items.first().copied(),
            other => Some(other),
        };
        match first.and_then(pdfobj::name).as_deref() {
            Some("ICCBased") if items.len() >= 2 => pdfobj::dict(items[1])
                .and_then(|d| get(doc, d, b"N"))
                .and_then(|n| match n {
                    Object::Integer(n) => usize::try_from(*n).ok(),
                    _ => None,
                })
                .or_else(|| predefined(name)),
            Some("DeviceN") if items.len() >= 2 => Some(pdfobj::array(doc, items[1]).len()),
            Some(n) => predefined(n.as_bytes()).or_else(|| predefined(name)),
            None => predefined(name),
        }
    }

    /// `paint_path`: keeps a painted path as a line, a rectangle or a curve, as pdfminer's
    /// `PDFLayoutAnalyzer` does. Points go through the device's matrix.
    fn paint(&mut self, path: &[Segment]) {
        if path.first().is_none_or(|s| s.op != b'm') {
            return;
        }
        if path.iter().filter(|s| s.op == b'm').count() > 1 {
            // Each `m` and what follows it, when something does (`m[^m]+`).
            let mut start = 0;
            for i in 1..=path.len() {
                if i == path.len() || path[i].op == b'm' {
                    if i - start > 1 {
                        self.paint(&path[start..i]);
                    }
                    start = i;
                }
            }
            return;
        }
        // Past the budget, shapes are no longer kept, but the text goes on.
        if self.out.shapes_lost || !self.shared.budget.shapes(path.len()) {
            self.out.shapes_lost = true;
            return;
        }
        let ctm = self.device_ctm;
        let mut shape: Vec<u8> = path.iter().map(|s| s.op).collect();
        let mut pts: Vec<(f64, f64)> = path
            .iter()
            .map(|s| {
                let (x, y) = s.end.or(path[0].end).unwrap_or((0.0, 0.0));
                apply_pt(&ctm, x, y)
            })
            .collect();
        // Drop a redundant `l` on a path closed with `h`.
        if shape.len() > 3 && shape.ends_with(b"lh") && pts[pts.len() - 2] == pts[0] {
            shape.truncate(shape.len() - 2);
            shape.push(b'h');
            pts.pop();
        }
        let kind = match shape.as_slice() {
            b"mlh" | b"ml" => ShapeKind::Line,
            b"mlllh" | b"mllll" => {
                let [(x0, y0), (x1, y1), (x2, y2), (x3, y3), last] = pts[..] else {
                    return;
                };
                let closed = pts[0] == last;
                let square = (x0 == x1 && y1 == y2 && x2 == x3 && y3 == y0)
                    || (y0 == y1 && x1 == x2 && y2 == y3 && x3 == x0);
                if closed && square {
                    // `LTRect((*pts[0], *pts[2]))` and its four corners.
                    let corners = vec![(x0, y0), (x2, y0), (x2, y2), (x0, y2)];
                    self.out.shapes.push(Shape::new(ShapeKind::Rect, corners));
                    return;
                }
                ShapeKind::Curve
            }
            _ => ShapeKind::Curve,
        };
        let pts = if kind == ShapeKind::Line {
            pts[..2].to_vec()
        } else {
            pts
        };
        self.out.shapes.push(Shape::new(kind, pts));
    }

    /// `TJ`, `Tj`, `'` and `"`.
    fn text_operator(&mut self, state: &mut State, word: &[u8], args: &[Obj]) {
        match word {
            b"'" => state.next_line(),
            b"\"" => {
                if let Some(v) = args[0].num() {
                    state.text.wordspace = v;
                }
                if let Some(v) = args[1].num() {
                    state.text.charspace = v;
                }
            }
            _ => {}
        }
        let shown = args.last().cloned().unwrap_or(Obj::Inline);
        let seq = if word == b"TJ" {
            shown
        } else {
            Obj::Array(vec![shown])
        };
        let device = self.device_ctm;
        if let Some(lm) = self.show(&device, &state.text, &seq) {
            state.text.linematrix = lm;
        }
    }

    fn form(
        &mut self,
        x: &Object,
        resources: &Dictionary,
        ctm: &Matrix,
        scope: &HashSet<ObjectId>,
        depth: usize,
    ) {
        let Object::Reference(id) = x else { return };
        let doc = self.doc;
        let Ok(Object::Stream(stream)) = doc.get_object(*id) else {
            return;
        };
        let dict = &stream.dict;
        let form = get(doc, dict, b"Subtype").and_then(pdfobj::name).as_deref() == Some("Form");
        if !form || dict.get(b"BBox").is_err() {
            return;
        }
        if !self.shared.budget.form() {
            self.stopped = true;
            return;
        }
        let m: Vec<f64> = get(doc, dict, b"Matrix").map_or_else(
            || IDENTITY.to_vec(),
            |a| pdfobj::array(doc, a).into_iter().filter_map(num).collect(),
        );
        let Ok(matrix) = <[f64; 6]>::try_from(m.as_slice()) else {
            return;
        };
        // A form with no resources of its own (or empty ones) uses its parent's.
        let res = match get(doc, dict, b"Resources").and_then(pdfobj::dict) {
            Some(r) if !r.is_empty() => r,
            _ => resources,
        };
        self.contents(res, &[*id], mult(&matrix, ctm), scope, depth + 1);
    }

    /// `render_string`: draws a `TJ` sequence and returns the new line position.
    fn show(&mut self, ctm: &Matrix, text: &TextState, seq: &Obj) -> Option<(f64, f64)> {
        let font = text.font.clone()?;
        let matrix = mult(&text.matrix, ctm);
        let fontsize = text.fontsize;
        let scaling = text.scaling * 0.01;
        let charspace = text.charspace * scaling;
        let mut wordspace = text.wordspace * scaling;
        let rise = text.rise;
        if font.is_multibyte() {
            wordspace = 0.0;
        }
        let dxscale = 0.001 * fontsize * scaling;
        let bytes_as_numbers: Vec<Obj>;
        let items: &[Obj] = match seq {
            Obj::Array(items) => items,
            // Iterating bytes gives numbers.
            Obj::Str(bytes) => {
                bytes_as_numbers = bytes.iter().map(|b| Obj::Int(i64::from(*b))).collect();
                &bytes_as_numbers
            }
            _ => return Some(text.linematrix),
        };
        let vertical = font.is_vertical();
        let (mut x, mut y) = text.linematrix;
        let mut needcharspace = false;
        for item in items {
            match item {
                Obj::Int(_) | Obj::Real(_) | Obj::Bool(_) => {
                    let n = item.num().unwrap_or(0.0);
                    if vertical {
                        y -= n * dxscale;
                    } else {
                        x -= n * dxscale;
                    }
                    needcharspace = true;
                }
                Obj::Str(bytes) => {
                    for cid in font.decode(bytes) {
                        if self.stopped {
                            return Some((x, y));
                        }
                        if vertical {
                            if needcharspace {
                                y += charspace;
                            }
                            y += self.char(
                                &translate(&matrix, x, y),
                                &font,
                                fontsize,
                                scaling,
                                rise,
                                cid,
                            );
                            if cid == 32 && wordspace != 0.0 {
                                y += wordspace;
                            }
                        } else {
                            if needcharspace {
                                x += charspace;
                            }
                            x += self.char(
                                &translate(&matrix, x, y),
                                &font,
                                fontsize,
                                scaling,
                                rise,
                                cid,
                            );
                            if cid == 32 && wordspace != 0.0 {
                                x += wordspace;
                            }
                        }
                        needcharspace = true;
                    }
                }
                _ => {}
            }
        }
        Some((x, y))
    }

    /// `render_char` and `LTChar`: keeps one character and returns its advance.
    fn char(
        &mut self,
        matrix: &Matrix,
        font: &Font,
        fontsize: f64,
        scaling: f64,
        rise: f64,
        cid: u32,
    ) -> f64 {
        let text: Rc<str> = font
            .to_unichr(cid)
            .unwrap_or_else(|| Rc::from(format!("(cid:{cid})")));
        let textwidth = font.char_width(cid);
        let adv = textwidth * fontsize * scaling;
        if !self.shared.budget.char(text.len()) {
            self.stopped = true;
            return adv;
        }
        let bbox = if font.is_vertical() {
            let (vx, vy) = font.char_disp(cid);
            let vx = vx.map_or(fontsize * 0.5, |vx| vx * fontsize * 0.001);
            let vy = (1000.0 - vy) * fontsize * 0.001;
            [-vx, vy + rise + adv, -vx + fontsize, vy + rise]
        } else {
            let descent = font.descent() * fontsize;
            [0.0, descent + rise, adv, descent + rise + fontsize]
        };
        let [a, b, c, d, _, _] = *matrix;
        let upright = a * d * scaling > 0.0 && b * c <= 0.0;
        let [mut x0, mut y0, mut x1, mut y1] = apply_rect(matrix, bbox);
        if x1 < x0 {
            std::mem::swap(&mut x0, &mut x1);
        }
        if y1 < y0 {
            std::mem::swap(&mut y0, &mut y1);
        }
        self.out.chars.push(Char {
            text,
            x0,
            y0,
            x1,
            y1,
            upright,
        });
        adv
    }
}

struct State {
    ctm: Matrix,
    text: TextState,
    colours: Colours,
    path: Vec<Segment>,
    /// The path grew past its limit and lost segments.
    path_cut: bool,
    gstack: Vec<(Matrix, TextState, Colours)>,
    args: Vec<Obj>,
}

impl State {
    fn add_segment(&mut self, op: u8, end: Option<(f64, f64)>) {
        if self.path.len() < MAX_SEGMENTS {
            self.path.push(Segment { op, end });
        } else {
            self.path_cut = true;
        }
    }

    fn next_line(&mut self) {
        let [a, b, c, d, e, f] = self.text.matrix;
        self.text.matrix = [
            a,
            b,
            c,
            d,
            self.text.leading * c + e,
            self.text.leading * d + f,
        ];
        self.text.linematrix = (0.0, 0.0);
    }

    /// Path construction: `m`, `l`, `c`, `v`, `y`, `h`, `re` and `n`. A segment whose
    /// numbers do not read as numbers is left out, as pdfminer leaves it out.
    fn path_operator(&mut self, op: &[u8], args: &[Obj]) {
        let n = |i: usize| args.get(i).and_then(Obj::num);
        match op {
            b"m" | b"l" => {
                if let (Some(x), Some(y)) = (n(0), n(1)) {
                    self.add_segment(op[0], Some((x, y)));
                }
            }
            b"c" | b"v" | b"y" => {
                if args.iter().all(|a| a.num().is_some()) {
                    let last = args.len();
                    self.add_segment(op[0], n(last - 2).zip(n(last - 1)));
                }
            }
            b"h" => self.add_segment(b'h', None),
            b"re" => {
                if let (Some(x), Some(y), Some(w), Some(h)) = (n(0), n(1), n(2), n(3)) {
                    self.add_segment(b'm', Some((x, y)));
                    self.add_segment(b'l', Some((x + w, y)));
                    self.add_segment(b'l', Some((x + w, y + h)));
                    self.add_segment(b'l', Some((x, y + h)));
                    self.add_segment(b'h', None);
                }
            }
            _ => {
                self.path.clear();
                self.path_cut = false;
            }
        }
    }

    /// Runs a state operator; true when it set the device's matrix.
    fn operator(&mut self, op: &[u8], args: &[Obj]) -> bool {
        let n = |i: usize| args.get(i).and_then(Obj::num);
        match op {
            b"q" => {
                if self.gstack.len() < MAX_SAVES {
                    self.gstack
                        .push((self.ctm, self.text.clone(), self.colours));
                }
            }
            b"Q" => {
                if let Some((ctm, text, colours)) = self.gstack.pop() {
                    self.ctm = ctm;
                    self.text = text;
                    self.colours = colours;
                    return true;
                }
            }
            b"cm" => {
                if let Some(m) = six(args) {
                    self.ctm = mult(&m, &self.ctm);
                    return true;
                }
            }
            b"BT" => {
                self.text.matrix = IDENTITY;
                self.text.linematrix = (0.0, 0.0);
            }
            b"Tc" => {
                if let Some(v) = n(0) {
                    self.text.charspace = v;
                }
            }
            b"Tw" => {
                if let Some(v) = n(0) {
                    self.text.wordspace = v;
                }
            }
            b"Tz" => {
                if let Some(v) = n(0) {
                    self.text.scaling = v;
                }
            }
            b"TL" => {
                if let Some(v) = n(0) {
                    self.text.leading = -v;
                }
            }
            b"Ts" => {
                if let Some(v) = n(0) {
                    self.text.rise = v;
                }
            }
            b"Td" | b"TD" => {
                if let (Some(tx), Some(ty)) = (n(0), n(1)) {
                    let [a, b, c, d, e, f] = self.text.matrix;
                    self.text.matrix = [a, b, c, d, tx * a + ty * c + e, tx * b + ty * d + f];
                }
                if op == b"TD"
                    && let Some(ty) = n(1)
                {
                    self.text.leading = ty;
                }
                self.text.linematrix = (0.0, 0.0);
            }
            b"Tm" => {
                if let Some(m) = six(args) {
                    self.text.matrix = m;
                    self.text.linematrix = (0.0, 0.0);
                }
            }
            b"T*" => self.next_line(),
            b"m" | b"l" | b"c" | b"v" | b"y" | b"h" | b"re" | b"n" => self.path_operator(op, args),
            // A colour sets its device colour space, when its numbers read as numbers.
            b"G" | b"g" | b"RG" | b"rg" | b"K" | b"k" if args.iter().all(|a| a.num().is_some()) => {
                if op[0].is_ascii_uppercase() {
                    self.colours.stroke = args.len();
                } else {
                    self.colours.fill = args.len();
                }
            }
            _ => {}
        }
        false
    }
}

fn six(args: &[Obj]) -> Option<Matrix> {
    let v: Vec<f64> = args.iter().map(Obj::num).collect::<Option<_>>()?;
    <[f64; 6]>::try_from(v.as_slice()).ok()
}

/// How many operands pdfminer's handler for an operator takes, or `None` when it has none.
fn arity(op: &[u8], colours: Colours) -> Option<usize> {
    Some(match op {
        b"q" | b"Q" | b"h" | b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*"
        | b"n" | b"W" | b"W*" | b"BT" | b"ET" | b"BX" | b"EX" | b"EMC" | b"T*" | b"BI" | b"ID" => 0,
        b"w" | b"J" | b"j" | b"M" | b"ri" | b"i" | b"gs" | b"CS" | b"cs" | b"G" | b"g" | b"sh"
        | b"MP" | b"BMC" | b"Tc" | b"Tw" | b"Tz" | b"TL" | b"Tr" | b"Ts" | b"TJ" | b"Tj" | b"'"
        | b"EI" | b"Do" => 1,
        b"d" | b"m" | b"l" | b"DP" | b"BDC" | b"Tf" | b"Td" | b"TD" => 2,
        b"RG" | b"rg" | b"\"" => 3,
        b"v" | b"y" | b"re" | b"K" | b"k" => 4,
        b"cm" | b"Tm" | b"c" => 6,
        // As many as the current colour space has components.
        b"SC" | b"SCN" => colours.stroke,
        b"sc" | b"scn" => colours.fill,
        _ => return None,
    })
}
