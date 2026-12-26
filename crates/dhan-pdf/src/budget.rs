//! Limits on the work one document may cause, so a hostile file ends quickly and small.
//!
//! The limits are far above what a real statement needs: a long mutual fund statement has a
//! few hundred thousand characters and a few megabytes of content.

/// Content operators run, across every page and form.
const MAX_OPERATORS: usize = 30_000_000;
/// Bytes decoded from streams: content, forms, `ToUnicode` maps and font programs. A stream
/// that fails to decode counts as if it had decoded to the per-stream limit.
const MAX_DECODED: usize = 512 << 20;
/// Characters drawn.
const MAX_CHARS: usize = 2_000_000;
/// Bytes of text those characters stand for.
const MAX_TEXT: usize = 64 << 20;
/// Form `XObject`s run, counting each time one is drawn.
const MAX_FORMS: usize = 20_000;
/// Fonts built (each built once per object and reused).
const MAX_FONTS: usize = 2_000;
/// Lines, rectangles and curves drawn, and the segments of their paths.
const MAX_SHAPES: usize = 1_000_000;
/// Cells in the tables found (each row counts every column, filled or not).
const MAX_TABLE_CELLS: usize = 2_000_000;
/// Characters read into table cells (one character can sit in cells of several tables),
/// and bytes of their text.
const MAX_CELL_CHARS: usize = 4_000_000;
const MAX_CELL_TEXT: usize = 64 << 20;

#[derive(Debug, Default)]
pub(crate) struct Budget {
    operators: usize,
    decoded: usize,
    chars: usize,
    text: usize,
    forms: usize,
    fonts: usize,
    shapes: usize,
    table_cells: usize,
    cell_chars: usize,
    cell_text: usize,
}

impl Budget {
    /// Counts one operator; false once the document has run too many.
    pub(crate) fn operator(&mut self) -> bool {
        self.operators += 1;
        self.operators <= MAX_OPERATORS
    }

    /// Counts decoded bytes; false once the document has decoded too much.
    pub(crate) fn decode(&mut self, bytes: usize) -> bool {
        self.decoded = self.decoded.saturating_add(bytes);
        self.decoded <= MAX_DECODED
    }

    pub(crate) fn decoding_left(&self) -> bool {
        self.decoded <= MAX_DECODED
    }

    /// Counts a drawn character and its text; false once there are too many.
    pub(crate) fn char(&mut self, text_bytes: usize) -> bool {
        self.chars += 1;
        self.text = self.text.saturating_add(text_bytes);
        self.chars <= MAX_CHARS && self.text <= MAX_TEXT
    }

    pub(crate) fn form(&mut self) -> bool {
        self.forms += 1;
        self.forms <= MAX_FORMS
    }

    /// Counts path segments drawn; false once there are too many.
    pub(crate) fn shapes(&mut self, segments: usize) -> bool {
        self.shapes = self.shapes.saturating_add(segments);
        self.shapes <= MAX_SHAPES
    }

    /// Counts a table's cells; false once the document has found too many.
    pub(crate) fn table_cells(&mut self, n: usize) -> bool {
        self.table_cells = self.table_cells.saturating_add(n);
        self.table_cells <= MAX_TABLE_CELLS
    }

    /// Counts characters read into one cell and their bytes; false once there are too many.
    pub(crate) fn cell_chars(&mut self, n: usize, bytes: usize) -> bool {
        self.cell_chars = self.cell_chars.saturating_add(n);
        self.cell_text = self.cell_text.saturating_add(bytes);
        self.cell_chars <= MAX_CELL_CHARS && self.cell_text <= MAX_CELL_TEXT
    }

    pub(crate) fn font(&mut self) -> bool {
        self.fonts += 1;
        self.fonts <= MAX_FONTS
    }
}
