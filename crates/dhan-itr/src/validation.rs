//! Checks a built ITR file before it is written out. Ported from
//! `app/engine/itr/schema_validation.py`.
//!
//! Two layers, both must pass:
//!
//! 1. **The schema**: the official draft-04 JSON schema bundled for the year, checked as
//!    Python's `jsonschema.Draft4Validator` does, with its messages word for word. As there,
//!    a fractional number is read as the decimal it prints as, so 39653.026 is exactly a
//!    multiple of 0.001.
//! 2. **The tie-outs** the schema cannot state (the CBDT's validation rules): totals that
//!    must carry through the schedules.
//!
//! A file that fails here is never written.

// The tie-outs compare figures exactly, as Python does.
#![allow(clippy::float_cmp)]

use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::LazyLock;

use dhan_domain::{Ay, py_float_str, py_max, py_sum};
use dhan_engine::pytext;
use dhan_rules::itr_schema;
use regex::Regex;
use serde_json::{Map, Number, Value};

use crate::al::truthy;
use crate::error::ItrError;
use crate::text::{py_float, py_g, py_repr, thousands};

/// One problem found in a file. The message can quote the file's values, which are personal:
/// it is for the owner of the file, never a log.
#[derive(Clone, PartialEq, Eq, serde::Serialize)]
pub struct ValidationIssue {
    pub path: String,
    pub message: String,
    /// `schema` or `semantic`.
    pub rule: &'static str,
}

/// Everything found in a file; it may be written only when there is nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct ValidationReport {
    pub issues: Vec<ValidationIssue>,
}

shown_in_debug! {
    ValidationIssue { path, rule }
}

impl ValidationReport {
    pub fn ok(&self) -> bool {
        self.issues.is_empty()
    }

    fn add(&mut self, path: impl Into<String>, message: String) {
        self.issues.push(ValidationIssue {
            path: path.into(),
            message,
            rule: "semantic",
        });
    }

    /// One line per issue: `[rule] path: message`.
    pub fn render(&self) -> String {
        self.issues
            .iter()
            .map(|i| format!("[{}] {}: {}", i.rule, i.path, i.message))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// The most schema problems listed; Python lists all, which for a large uploaded file can
/// run to millions. The rest are counted in one last line.
const MAX_ISSUES: usize = 200;

/// Checks `doc` against the bundled schema for the year and form, then the tie-outs.
pub fn validate_itr_json(doc: &Value, ay: Ay, form: &str) -> Result<ValidationReport, ItrError> {
    let schema = itr_schema(ay, form)?.json();
    let mut report = ValidationReport::default();
    let mut found = Vec::new();
    Checker { schema }.check(doc, schema, &mut Vec::new(), &mut found);
    let more = found.len().saturating_sub(MAX_ISSUES);
    found.truncate(MAX_ISSUES);
    // Sorted by where they are, as Python sorts them; one place keeps the schema's order.
    found.sort_by(|a, b| compare_paths(&a.0, &b.0));
    for (path, message) in found {
        report.issues.push(ValidationIssue {
            path: path
                .iter()
                .map(Step::to_string)
                .collect::<Vec<_>>()
                .join("/"),
            message,
            rule: "schema",
        });
    }
    if more > 0 {
        report.issues.push(ValidationIssue {
            path: String::new(),
            message: format!("and {more} more"),
            rule: "schema",
        });
    }
    tie_outs(doc, &mut report);
    Ok(report)
}

// ── the schema ──────────────────────────────────────────────────────────────

/// A step into a document: a key or an index.
#[derive(Clone, Debug)]
enum Step {
    Key(String),
    Index(usize),
}

impl std::fmt::Display for Step {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Step::Key(k) => f.write_str(k),
            Step::Index(i) => write!(f, "{i}"),
        }
    }
}

fn compare_paths(a: &[Step], b: &[Step]) -> Ordering {
    for (x, y) in a.iter().zip(b) {
        let order = match (x, y) {
            (Step::Key(x), Step::Key(y)) => x.cmp(y),
            (Step::Index(x), Step::Index(y)) => x.cmp(y),
            // One place is an object or a list, never both.
            (Step::Index(_), Step::Key(_)) => Ordering::Less,
            (Step::Key(_), Step::Index(_)) => Ordering::Greater,
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    a.len().cmp(&b.len())
}

type Found = Vec<(Vec<Step>, String)>;

struct Checker<'s> {
    schema: &'s Value,
}

impl Checker<'_> {
    fn check(&self, instance: &Value, node: &Value, path: &mut Vec<Step>, found: &mut Found) {
        let Some(node) = node.as_object() else {
            return;
        };
        // Draft 4 ignores the siblings of `$ref`.
        if let Some(target) = node.get("$ref") {
            let name = target
                .as_str()
                .unwrap_or("")
                .rsplit('/')
                .next()
                .unwrap_or("");
            if let Some(def) = self.schema["definitions"].get(name) {
                self.check(instance, def, path, found);
            }
            return;
        }
        for (keyword, value) in node {
            self.keyword(keyword, value, instance, node, path, found);
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per keyword
    fn keyword(
        &self,
        keyword: &str,
        value: &Value,
        instance: &Value,
        node: &Map<String, Value>,
        path: &mut Vec<Step>,
        found: &mut Found,
    ) {
        let mut fail = |message: String| {
            // Past the limit only the count matters: no path or message is kept.
            if found.len() >= MAX_ISSUES {
                found.push((Vec::new(), String::new()));
            } else {
                found.push((path.clone(), message));
            }
        };
        match keyword {
            "type" => {
                let kinds: Vec<&str> = match value {
                    Value::String(s) => vec![s.as_str()],
                    Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                    _ => Vec::new(),
                };
                if !kinds.iter().any(|k| is_type(instance, k)) {
                    let names: Vec<String> = kinds.iter().map(|k| py_repr(k)).collect();
                    fail(format!(
                        "{} is not of type {}",
                        repr(instance),
                        names.join(", ")
                    ));
                }
            }
            "properties" => {
                if let (Some(props), Some(object)) = (value.as_object(), instance.as_object()) {
                    for (name, sub) in props {
                        if let Some(child) = object.get(name) {
                            path.push(Step::Key(name.clone()));
                            self.check(child, sub, path, found);
                            path.pop();
                        }
                    }
                }
            }
            "additionalProperties" => {
                let Some(object) = instance.as_object() else {
                    return;
                };
                let known = node.get("properties").and_then(Value::as_object);
                let mut extras: Vec<&String> = object
                    .keys()
                    .filter(|k| !known.is_some_and(|p| p.contains_key(*k)))
                    .collect();
                if value.is_object() {
                    for extra in extras {
                        path.push(Step::Key(extra.clone()));
                        self.check(&object[extra.as_str()], value, path, found);
                        path.pop();
                    }
                } else if value == &Value::Bool(false) && !extras.is_empty() {
                    extras.sort();
                    let verb = if extras.len() == 1 { "was" } else { "were" };
                    let names: Vec<String> = extras.iter().map(|e| py_repr(e)).collect();
                    fail(format!(
                        "Additional properties are not allowed ({} {verb} unexpected)",
                        cut(names.join(", "))
                    ));
                }
            }
            "required" => {
                if let (Some(names), Some(object)) = (value.as_array(), instance.as_object()) {
                    for name in names.iter().filter_map(Value::as_str) {
                        if !object.contains_key(name) {
                            fail(format!("{} is a required property", py_repr(name)));
                        }
                    }
                }
            }
            "items" => {
                if let (Some(items), true) = (instance.as_array(), value.is_object()) {
                    for (i, item) in items.iter().enumerate() {
                        path.push(Step::Index(i));
                        self.check(item, value, path, found);
                        path.pop();
                    }
                }
            }
            "allOf" => {
                for sub in value.as_array().into_iter().flatten() {
                    self.check(instance, sub, path, found);
                }
            }
            "enum" => {
                let options = value.as_array().map_or(&[][..], Vec::as_slice);
                if !options.iter().any(|o| equal(o, instance)) {
                    fail(format!("{} is not one of {}", repr(instance), repr(value)));
                }
            }
            "pattern" => {
                if let (Some(text), Some(pattern)) = (instance.as_str(), value.as_str())
                    && !matches(pattern, text)
                {
                    fail(format!(
                        "{} does not match {}",
                        repr(instance),
                        py_repr(pattern)
                    ));
                }
            }
            "minLength" | "maxLength" => {
                if let (Some(text), Some(limit)) = (instance.as_str(), value.as_u64()) {
                    let n = text.chars().count() as u64;
                    if keyword == "minLength" && n < limit {
                        let why = if limit == 1 {
                            "should be non-empty"
                        } else {
                            "is too short"
                        };
                        fail(format!("{} {why}", repr(instance)));
                    } else if keyword == "maxLength" && n > limit {
                        let why = if limit == 0 {
                            "is expected to be empty"
                        } else {
                            "is too long"
                        };
                        fail(format!("{} {why}", repr(instance)));
                    }
                }
            }
            "minItems" | "maxItems" => {
                if let (Some(items), Some(limit)) = (instance.as_array(), value.as_u64()) {
                    let n = items.len() as u64;
                    if keyword == "minItems" && n < limit {
                        let why = if limit == 1 {
                            "should be non-empty"
                        } else {
                            "is too short"
                        };
                        fail(format!("{} {why}", repr(instance)));
                    } else if keyword == "maxItems" && n > limit {
                        let why = if limit == 0 {
                            "is expected to be empty"
                        } else {
                            "is too long"
                        };
                        fail(format!("{} {why}", repr(instance)));
                    }
                }
            }
            "minimum" | "maximum" => {
                let (Value::Number(x), Value::Number(limit)) = (instance, value) else {
                    return;
                };
                let minimum = keyword == "minimum";
                let exclusive = node
                    .get(if minimum {
                        "exclusiveMinimum"
                    } else {
                        "exclusiveMaximum"
                    })
                    .is_some_and(truthy);
                let order = compare_numbers(x, limit);
                let (failed, words) = match (minimum, exclusive) {
                    (true, true) => (order != Ordering::Greater, "less than or equal to"),
                    (true, false) => (order == Ordering::Less, "less than"),
                    (false, true) => (order != Ordering::Less, "greater than or equal to"),
                    (false, false) => (order == Ordering::Greater, "greater than"),
                };
                if failed {
                    let side = if minimum { "minimum" } else { "maximum" };
                    fail(format!(
                        "{} is {words} the {side} of {}",
                        repr(instance),
                        repr(value)
                    ));
                }
            }
            "multipleOf" => {
                if let (Value::Number(x), Value::Number(step)) = (instance, value)
                    && !is_multiple(x, step)
                {
                    fail(format!(
                        "{} is not a multiple of {}",
                        repr(instance),
                        number_str(step)
                    ));
                }
            }
            // `$schema`, `definitions`, `default`, `description`, `exclusiveMinimum` and
            // `exclusiveMaximum` (read with their bounds) check nothing themselves; the
            // bundled schemas use no other keyword.
            _ => {}
        }
    }
}

fn is_type(v: &Value, kind: &str) -> bool {
    match kind {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "number" => v.is_number(),
        // A fraction is read as a decimal, never an integer, even 3.0.
        "integer" => v.as_number().is_some_and(|n| !n.is_f64()),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        _ => false,
    }
}

/// `jsonschema`'s `equal`: `True` is not 1, and 1 is 1.0.
fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => compare_numbers(x, y) == Ordering::Equal,
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| equal(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| equal(v, w)))
        }
        _ => a == b,
    }
}

/// A number as the decimal its shortest form spells: sign, digits, exponent.
#[derive(Clone, Debug)]
struct Decimal {
    negative: bool,
    /// No leading zeros; `0` for zero.
    digits: String,
    exponent: i64,
}

impl Decimal {
    fn of(n: &Number) -> Decimal {
        let text = match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => i.to_string(),
            (None, Some(u)) => u.to_string(),
            _ => py_float_str(n.as_f64().unwrap_or(0.0)),
        };
        Decimal::parse(&text)
    }

    fn parse(text: &str) -> Decimal {
        let (negative, rest) = text.strip_prefix('-').map_or((false, text), |r| (true, r));
        let (mantissa, exp) = rest
            .split_once(['e', 'E'])
            .map_or((rest, 0), |(m, e)| (m, e.parse::<i64>().unwrap_or(0)));
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let all = format!("{whole}{fraction}");
        let trimmed = all.trim_start_matches('0');
        Decimal {
            negative,
            digits: if trimmed.is_empty() {
                "0".into()
            } else {
                trimmed.into()
            },
            exponent: exp - i64::try_from(fraction.len()).unwrap_or(0),
        }
    }

    /// Python's `str(Decimal(...))`.
    fn to_python(&self) -> String {
        let sign = if self.negative { "-" } else { "" };
        let n = i64::try_from(self.digits.len()).unwrap_or(0);
        let adjusted = self.exponent + n - 1;
        if self.exponent <= 0 && adjusted >= -6 {
            if self.exponent == 0 {
                return format!("{sign}{}", self.digits);
            }
            let point = n + self.exponent;
            return if point > 0 {
                let at = usize::try_from(point).unwrap_or(0);
                format!("{sign}{}.{}", &self.digits[..at], &self.digits[at..])
            } else {
                let zeros = usize::try_from(-point).unwrap_or(0);
                format!("{sign}0.{}{}", "0".repeat(zeros), self.digits)
            };
        }
        let (head, tail) = self.digits.split_at(1);
        let tail = if tail.is_empty() {
            String::new()
        } else {
            format!(".{tail}")
        };
        let exp_sign = if adjusted < 0 { "-" } else { "+" };
        format!("{sign}{head}{tail}E{exp_sign}{}", adjusted.abs())
    }
}

/// Exact order of two numbers as decimals.
fn compare_numbers(a: &Number, b: &Number) -> Ordering {
    if let (Some(x), Some(y)) = (as_i128(a), as_i128(b)) {
        return x.cmp(&y);
    }
    // Shortest forms keep the order of the floats they spell; an integer beyond 2^53 is
    // compared as the float nearest to it, which only blurs figures no form can hold.
    let x = a.as_f64().unwrap_or(0.0);
    let y = b.as_f64().unwrap_or(0.0);
    x.partial_cmp(&y).unwrap_or(Ordering::Equal)
}

fn as_i128(n: &Number) -> Option<i128> {
    n.as_i64()
        .map(i128::from)
        .or_else(|| n.as_u64().map(i128::from))
}

/// Whether `x` is a whole multiple of `step`, exactly, as decimals.
fn is_multiple(x: &Number, step: &Number) -> bool {
    let (x, step) = (Decimal::of(x), Decimal::of(step));
    if x.digits == "0" {
        return true;
    }
    // Only steps of one unit at some power of ten occur (0.01, 0.0001); anything else is
    // checked as floats.
    if step.digits != "1" {
        let (a, b) = (
            x.to_python().parse::<f64>().unwrap_or(0.0),
            step.to_python().parse::<f64>().unwrap_or(1.0),
        );
        return b != 0.0 && (a / b).fract() == 0.0;
    }
    // x = d × 10^e is a multiple of 10^s when d × 10^(e - s) is whole.
    let shift = x.exponent - step.exponent;
    if shift >= 0 {
        return true;
    }
    let zeros = x.digits.len() - x.digits.trim_end_matches('0').len();
    i64::try_from(zeros).unwrap_or(0) >= -shift
}

/// A number as Python prints it after reading the file with decimals.
fn number_str(n: &Number) -> String {
    if as_i128(n).is_some() {
        return n.to_string();
    }
    Decimal::of(n).to_python()
}

/// The longest echo of a value in a message: a file's own text is never repeated at length.
const REPR_LIMIT: usize = 256;

/// Python's `repr` of a value read with decimals, cut at [`REPR_LIMIT`] characters.
fn repr(v: &Value) -> String {
    let mut out = String::new();
    write_repr(v, &mut out);
    cut(out)
}

fn cut(text: String) -> String {
    if text.chars().count() <= REPR_LIMIT {
        return text;
    }
    let mut out: String = text.chars().take(REPR_LIMIT).collect();
    out.push('…');
    out
}

/// Enough is written to cut at [`REPR_LIMIT`] characters; nothing past it.
fn full(out: &str) -> bool {
    out.len() > REPR_LIMIT * 4
}

fn write_repr(v: &Value, out: &mut String) {
    if full(out) {
        return;
    }
    match v {
        Value::Null => out.push_str("None"),
        Value::Bool(true) => out.push_str("True"),
        Value::Bool(false) => out.push_str("False"),
        Value::Number(n) if as_i128(n).is_some() => out.push_str(&n.to_string()),
        Value::Number(n) => {
            let _ = write!(out, "Decimal('{}')", Decimal::of(n).to_python());
        }
        Value::String(s) => out.push_str(&py_repr(s)),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if full(out) {
                    break;
                }
                if i > 0 {
                    out.push_str(", ");
                }
                write_repr(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (k, item)) in map.iter().enumerate() {
                if full(out) {
                    break;
                }
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&py_repr(k));
                out.push_str(": ");
                write_repr(item, out);
            }
            out.push('}');
        }
    }
}

/// Python's `re.search(pattern, text)`, for the patterns of the bundled schemas.
fn matches(pattern: &str, text: &str) -> bool {
    static CACHE: LazyLock<std::sync::Mutex<HashMap<String, Option<Regex>>>> =
        LazyLock::new(Default::default);
    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Cloned out, so other checks need not wait while this one matches.
    let regex = cache
        .entry(pattern.to_owned())
        .or_insert_with(|| Regex::new(&rust_pattern(pattern)).ok())
        .clone();
    drop(cache);
    // A pattern Rust cannot read fails the check, as a sample of `X` would: nothing passes
    // unchecked.
    regex.is_some_and(|r| r.is_match(text))
}

/// A Python `str` pattern in Rust's dialect: `\d`, `\s` and `\w` as Python 3.13 reads them
/// (Unicode 15.1, and `\s` takes 0x1C to 0x1F), and `$` also before a final newline.
fn rust_pattern(pattern: &str) -> String {
    static WORD: LazyLock<String> = LazyLock::new(|| {
        let mut out = String::from(r"[[\p{L}\p{N}_]--[");
        for (start, end) in pytext::unassigned_ranges() {
            let _ = write!(out, r"\x{{{start:X}}}-\x{{{end:X}}}");
        }
        out.push_str("]]");
        out
    });
    let mut out = String::with_capacity(pattern.len());
    let mut in_class = false;
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('d') => out.push_str(&pytext::digit_class()),
                Some('s') => out.push_str(r"[\s\x1C-\x1F]"),
                Some('w') => out.push_str(&WORD),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            },
            '[' if !in_class => {
                in_class = true;
                out.push('[');
                // A `]` right after `[` or `[^` is a literal one.
                if chars.peek() == Some(&'^') {
                    out.push('^');
                    chars.next();
                }
                if chars.peek() == Some(&']') {
                    out.push_str(r"\]");
                    chars.next();
                }
            }
            '[' => out.push_str(r"\["),
            ']' if in_class => {
                in_class = false;
                out.push(']');
            }
            '$' if !in_class => out.push_str(r"(?:\n?\z)"),
            '&' | '~' | '-' if in_class && chars.peek() == Some(&c) => {
                // Rust reads `&&`, `~~` and `--` in a class as set operations.
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

// ── the tie-outs ────────────────────────────────────────────────────────────

/// Python's `float(value or 0)` of what is at `keys`; 0 where there is nothing. (Python
/// raises on a value that is not a number; it counts as 0 here.)
fn num(node: &Value, keys: &[&str]) -> f64 {
    let mut value = node;
    for key in keys {
        let Some(map) = value.as_object() else {
            return 0.0;
        };
        match map.get(*key) {
            Some(v) => value = v,
            None => return 0.0,
        }
    }
    float_of(value)
}

fn float_of(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::Bool(true) => 1.0,
        Value::String(s) if !s.is_empty() => py_float(s).unwrap_or(0.0),
        _ => 0.0,
    }
}

fn path_num(node: &Value, dotted: &str) -> f64 {
    num(node, &dotted.split('.').collect::<Vec<_>>())
}

/// The object at `key`, or an empty one: Python's `(x.get(key) or {})`.
fn get<'a>(node: &'a Value, key: &str) -> &'a Value {
    static EMPTY: Value = Value::Null;
    node.as_object().and_then(|m| m.get(key)).unwrap_or(&EMPTY)
}

/// The values of an object, or none.
fn values(node: &Value) -> Vec<&Value> {
    node.as_object()
        .map_or_else(Vec::new, |m| m.values().collect())
}

fn tie_outs(doc: &Value, report: &mut ValidationReport) {
    let itr = get(doc, "ITR");
    let itr1 = get(itr, "ITR1");
    let itr2 = get(itr, "ITR2");
    let body = if truthy(itr1) { itr1 } else { itr2 };
    for node in [itr1, get(itr2, "PartB_TTI")] {
        if node.is_object() {
            check_taxes_paid(body, node, report);
        }
    }
    if itr2.is_object() {
        audit_itemisation(itr2, report);
        check_totals(itr2, report);
        check_cg_112a_tie(itr2, report); // rule 134
        check_cfl_bfla_tie(itr2, report); // rules 234 and 235
        check_schedule_fa(itr2, report); // rule 746
    }
}

/// Part B's cells of tax paid, and the schedule totals (either form's) they carry.
/// Cells of Part B, and the `(schedule, total)` places that itemise them.
type PaidCells = (
    &'static [&'static str],
    &'static [(&'static str, &'static str)],
);

const TAXES_PAID: [PaidCells; 3] = [
    (
        &["TDS"],
        &[
            ("TDSonSalaries", "TotalTDSonSalaries"),
            ("ScheduleTDS1", "TotalTDSonSalaries"),
            ("TDSonOthThanSals", "TotalTDSonOthThanSals"),
            ("ScheduleTDS2", "TotalTDSonOthThanSals"),
            ("ScheduleTDS3Dtls", "TotalTDS3Details"),
            ("ScheduleTDS3", "TotalTDS3OnOthThanSal"),
        ],
    ),
    (&["TCS"], &[("ScheduleTCS", "TotalSchTCS")]),
    (
        &["AdvanceTax", "SelfAssessmentTax"],
        &[
            ("TaxPayments", "TotalTaxPayments"),
            ("ScheduleIT", "TotalTaxPayments"),
        ],
    ),
];

/// Tax claimed as paid must be itemised in the schedules, and the other way round.
fn check_taxes_paid(body: &Value, node: &Value, report: &mut ValidationReport) {
    for (cells, schedules) in TAXES_PAID {
        let claimed = py_sum(
            cells
                .iter()
                .map(|c| num(node, &["TaxPaid", "TaxesPaid", c])),
        );
        let listed = py_sum(schedules.iter().map(|(a, b)| num(body, &[a, b])));
        if claimed != listed {
            report.add(
                format!("TaxPaid.TaxesPaid.{}", cells.join("+")),
                format!(
                    "{} claimed but the schedules list {}",
                    py_g(claimed),
                    py_g(listed)
                ),
            );
        }
    }
}

/// Two places that must hold the same figure.
const SAME_FIGURE: [(&str, &str); 5] = [
    ("PartB-TI.Salaries", "ScheduleS.TotIncUnderHeadSalaries"),
    (
        "ScheduleCYLA.Salary.IncCYLA.IncOfCurYrUnderThatHead",
        "ScheduleS.TotIncUnderHeadSalaries",
    ),
    (
        "PartB-TI.IncFromOS.TotIncFromOS",
        "ScheduleOS.IncChargeable",
    ),
    (
        "ScheduleBFLA.IncomeOfCurrYrAftCYLABFLA",
        "PartB-TI.GrossTotalIncome",
    ),
    (
        "PartB-TI.DeductionsUnderScheduleVIA",
        "ScheduleVIA.DeductUndChapVIA.TotalChapVIADeductions",
    ),
];

/// A figure that must come to what its parts give, within `slack`.
fn check(body: &Value, report: &mut ValidationReport, path: &str, expected: f64, slack: f64) {
    let got = path_num(body, path);
    if (got - expected).abs() > slack {
        report.add(
            path,
            format!(
                "{} where its parts give {}",
                thousands(got),
                thousands(expected)
            ),
        );
    }
}

/// The heads of income must carry through the schedules to total income.
fn check_totals(body: &Value, report: &mut ValidationReport) {
    let object = body.as_object();
    for (path, source) in SAME_FIGURE {
        let head = path.split('.').next().unwrap_or("");
        if object.is_some_and(|m| m.contains_key(head)) {
            check(body, report, path, path_num(body, source), 0.0);
        }
    }
    let s = get(body, "ScheduleS");
    if truthy(s) {
        let rows = get(s, "Salaries").as_array().map_or(&[][..], Vec::as_slice);
        check(
            body,
            report,
            "ScheduleS.TotalGrossSalary",
            py_sum(rows.iter().map(|r| num(r, &["Salarys", "GrossSalary"]))),
            0.0,
        );
        check(
            body,
            report,
            "ScheduleS.TotIncUnderHeadSalaries",
            py_max(
                0.0,
                num(s, &["TotalGrossSalary"])
                    - num(s, &["AllwncExtentExemptUs10"])
                    - num(s, &["DeductionUS16"]),
            ),
            0.0,
        );
    }
    check_periods(body, report);
    let ti = get(body, "PartB-TI");
    // Total income is rounded to the nearest ten rupees (s.288A).
    check(
        body,
        report,
        "PartB-TI.TotalIncome",
        py_max(
            0.0,
            num(ti, &["GrossTotalIncome"]) - num(ti, &["DeductionsUnderScheduleVIA"]),
        ),
        5.0,
    );
    let paid = num(
        body,
        &["PartB_TTI", "TaxPaid", "TaxesPaid", "TotalTaxesPaid"],
    );
    let parts = py_sum(
        ["AdvanceTax", "TDS", "TCS", "SelfAssessmentTax"]
            .iter()
            .map(|c| num(body, &["PartB_TTI", "TaxPaid", "TaxesPaid", c])),
    );
    if paid != parts {
        report.add(
            "PartB_TTI.TaxPaid.TaxesPaid.TotalTaxesPaid",
            format!(
                "{} where its parts give {}",
                thousands(paid),
                thousands(parts)
            ),
        );
    }
}

/// The periods of dividends, and of gains (table F of Schedule CG), add up to their totals.
fn check_periods(body: &Value, report: &mut ValidationReport) {
    let periods = values(get(
        get(get(body, "ScheduleOS"), "DividendIncUs115BBDA"),
        "DateRange",
    ));
    if periods.iter().any(|v| truthy(v)) {
        let dividends = num(
            body,
            &["ScheduleOS", "IncOthThanOwnRaceHorse", "DividendGross"],
        );
        let sum = py_sum(periods.iter().map(|v| float_of(v)));
        if sum != dividends {
            report.add(
                "ScheduleOS.DividendIncUs115BBDA",
                format!(
                    "periods add up to {}, not {}",
                    thousands(sum),
                    thousands(dividends)
                ),
            );
        }
    }
    // Rules 168 to 172, 577 and 578: table F of Schedule CG against Schedule BFLA.
    let table = get(get(body, "ScheduleCGFor23"), "AccruOrRecOfCG");
    for (cell, head) in [
        ("ShortTermUnder20Per", "STCG20Per"),
        ("ShortTermUnderAppRate", "STCGAppRate"),
        ("LongTermUnder12_5Per", "LTCG12_5Per"),
    ] {
        let split = values(get(get(table, cell), "DateRange"));
        if split.iter().any(|v| truthy(v)) {
            let left = num(
                body,
                &[
                    "ScheduleBFLA",
                    head,
                    "IncBFLA",
                    "IncOfCurYrAfterSetOffBFLosses",
                ],
            );
            let sum = py_sum(split.iter().map(|v| float_of(v)));
            if sum != left {
                report.add(
                    format!("ScheduleCGFor23.AccruOrRecOfCG.{cell}"),
                    format!(
                        "periods add up to {}, not {}",
                        thousands(sum),
                        thousands(left)
                    ),
                );
            }
        }
    }
}

/// `(schedule, total, row lists)`: a total that is not zero needs its rows.
const ITEMISED: [(&str, &str, &[&str]); 3] = [
    ("ScheduleS", "TotIncUnderHeadSalaries", &["Salaries"]),
    ("Schedule112A", "Balance112A", &["Schedule112ADtls"]),
    ("ScheduleSI", "TotSplRateInc", &["SplCodeRateTax"]),
];

const CG_ROWS: [(&str, &[&str]); 2] = [
    (
        "ShortTermCapGainFor23",
        &["EquityMFonSTT", "SaleOnOtherAssets", "SaleofLandBuild"],
    ),
    (
        "LongTermCapGain23",
        &[
            "SaleOfEquityShareUs112A",
            "SaleofAssetNADtls",
            "SaleofLandBuild",
        ],
    ),
];

/// A schedule must not carry a total without its rows.
fn audit_itemisation(body: &Value, report: &mut ValidationReport) {
    for (name, total_key, row_keys) in ITEMISED {
        let schedule = get(body, name);
        if !schedule.is_object() {
            continue;
        }
        let total = num(schedule, &[total_key]);
        if total != 0.0 && !row_keys.iter().any(|k| truthy(get(schedule, k))) {
            report.add(
                format!("{name}.{total_key}"),
                format!(
                    "total {} but no itemised rows ({})",
                    py_g(total),
                    row_keys.join(", ")
                ),
            );
        }
    }
    let cg = get(body, "ScheduleCGFor23");
    if cg.is_object() && num(cg, &["SumOfCGIncm"]) != 0.0 {
        for (sub, row_keys) in CG_ROWS {
            if row_keys.iter().any(|k| truthy(get(get(cg, sub), k))) {
                return;
            }
        }
        report.add(
            "ScheduleCGFor23.SumOfCGIncm",
            format!(
                "total {} but no itemised capital-gain rows",
                py_g(num(cg, &["SumOfCGIncm"]))
            ),
        );
    }
}

/// Rule 134: CG B3a must equal the total of Schedule 112A's column 14.
fn check_cg_112a_tie(body: &Value, report: &mut ValidationReport) {
    let s112a = get(body, "Schedule112A");
    if !s112a.is_object() {
        return;
    }
    let b3a = num(
        body,
        &[
            "ScheduleCGFor23",
            "LongTermCapGain23",
            "SaleOfEquityShareUs112A",
            "BalanceCG",
        ],
    );
    let total = match num(s112a, &["TotalBalance112A"]) {
        0.0 => num(s112a, &["Balance112A"]),
        t => t,
    };
    if b3a != total {
        report.add(
            "ScheduleCGFor23.LongTermCapGain23.SaleOfEquityShareUs112A.BalanceCG",
            format!(
                "CG B3a {} does not tie to Schedule 112A total {} (rule 134)",
                py_g(b3a),
                py_g(total)
            ),
        );
    }
}

/// Rules 234 and 235: the brought-forward loss Schedule CFL sets off must tie to Schedule
/// BFLA's. The opening pool is compared only when the adjusted figures are absent.
fn check_cfl_bfla_tie(body: &Value, report: &mut ValidationReport) {
    let cfl = get(body, "ScheduleCFL");
    if !cfl.is_object() {
        return;
    }
    let adjusted = get(cfl, "AdjTotBFLossInBFLA");
    let cfl_bf = if adjusted.is_object() {
        sum_losses(adjusted)
    } else {
        sum_losses(get(cfl, "TotalOfBFLossesEarlierYrs"))
    };
    let bfla = get(body, "ScheduleBFLA");
    let bfla_setoff = if bfla.is_object() {
        num(bfla, &["TotalBFLossSetOff", "TotBFLossSetoff"])
    } else {
        0.0
    };
    if cfl_bf != bfla_setoff {
        report.add(
            "ScheduleCFL.AdjTotBFLossInBFLA",
            format!(
                "brought-forward loss set off {} does not tie to Schedule BFLA set-off {} (rules 234/235)",
                py_g(cfl_bf),
                py_g(bfla_setoff)
            ),
        );
    }
}

fn sum_losses(node: &Value) -> f64 {
    let detail = get(node, "LossSummaryDetail");
    if !detail.is_object() {
        return 0.0;
    }
    py_sum(values(detail).into_iter().map(float_of))
}

/// Rule 746: Schedule FA is required when any asset is held outside India.
fn check_schedule_fa(body: &Value, report: &mut ValidationReport) {
    let flag = get(get(body, "PartB_TTI"), "AssetOutIndiaFlag");
    let has = |k: &str| body.as_object().is_some_and(|m| m.contains_key(k));
    let yes = flag == &Value::from("YES");
    if yes && !has("ScheduleFA") {
        report.add(
            "PartB_TTI.AssetOutIndiaFlag",
            "AssetOutIndiaFlag=YES but ScheduleFA is absent".into(),
        );
    }
    if !yes && (has("ScheduleFA") || has("ScheduleFSI")) {
        report.add(
            "PartB_TTI.AssetOutIndiaFlag",
            "foreign assets or income are reported but AssetOutIndiaFlag is not YES".into(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimals_print_as_python() {
        for (text, want) in [
            ("1e+16", "1E+16"),
            ("1.5e-07", "1.5E-7"),
            ("3.0", "3.0"),
            ("-0.0", "-0.0"),
            ("0.1", "0.1"),
            ("39653.026", "39653.026"),
            ("1e-05", "0.00001"),
            ("0.0001", "0.0001"),
            ("123.0", "123.0"),
        ] {
            assert_eq!(Decimal::parse(text).to_python(), want, "{text}");
        }
    }

    #[test]
    fn multiples_are_exact() {
        let n = |x: f64| Number::from_f64(x).unwrap();
        assert!(is_multiple(&n(39653.02), &n(0.01)));
        assert!(!is_multiple(&n(39653.026), &n(0.01)));
        assert!(is_multiple(&n(0.1), &n(0.01)));
        assert!(is_multiple(&Number::from(7), &n(0.01)));
        assert!(is_multiple(&n(1e16), &n(0.0001)));
        assert!(!is_multiple(&n(1.5e-7), &n(0.0001)));
    }

    #[test]
    fn patterns_read_as_python() {
        assert!(matches("^[a-zA-Z0-9][a-zA-Z0-9/-]*$", "AB1/2\n"));
        assert!(!matches("^[a-zA-Z0-9][a-zA-Z0-9/-]*$", "AB1/2\n\n"));
        assert!(matches(r"\s", "a\x1cb"));
        assert!(matches("Y|N", "xYz"));
        assert!(!matches(r"[0-9]{12}", "²²²²²²²²²²²²"));
    }
}

#[cfg(test)]
mod limits {
    use super::*;

    #[test]
    fn a_file_with_millions_of_problems_lists_two_hundred() {
        let rows: Vec<Value> = (0..2000).map(|_| serde_json::json!({})).collect();
        let doc = serde_json::json!({"ITR": {"ITR2": {"ScheduleFA": {"DetailsFinancialInterest": rows}}}});
        let report = validate_itr_json(&doc, "2026-27".parse().unwrap(), "ITR-2").unwrap();
        let schema: Vec<_> = report
            .issues
            .iter()
            .filter(|i| i.rule == "schema")
            .collect();
        assert_eq!(schema.len(), MAX_ISSUES + 1);
        assert!(schema[MAX_ISSUES].message.starts_with("and "));
        assert!(!format!("{:?}", report.issues[0]).contains("required"));
    }
}
