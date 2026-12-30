//! How the summary email looks: the same report as plain text and as HTML. No figures are
//! worked out here. The lines are those of `app/services/inbox/summary_view.py`; the look, the
//! footer and what is said of an empty part are Dhanboard's own.
//!
//! Mail programs drop style sheets, flexbox and web fonts, so the HTML is tables with inline
//! styles, in the web app's light theme.

use std::fmt::Write as _;

use dhan_ports::LOGO;

const PAGE: &str = "#f5f5f2";
const CARD: &str = "#ffffff";
const LINE: &str = "#e2e2dc";
const SOFT: &str = "#ecece6";
const INK: &str = "#1a1a18";
const GREY: &str = "#5f5f5a";
const GAIN: &str = "#047857";
const LOSS: &str = "#c42121";
const GOLD: &str = "#a57c33";
const SANS: &str =
    "font-family:'DM Sans',-apple-system,'Segoe UI',Roboto,Helvetica,Arial,sans-serif";
const SERIF: &str =
    "font-family:'DM Serif Display',Georgia,'Times New Roman',serif;font-weight:400";
const TABLE: &str =
    r#"role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0""#;

/// All goals as one, as on the Overview page.
#[derive(Clone, Debug, PartialEq)]
pub struct GoalBar {
    /// 0 to 100.
    pub pct: f64,
    /// `₹10.0 L of ₹40.0 L`.
    pub held: String,
    /// `₹30.0 L to go`.
    pub left: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeRow {
    pub label: String,
    pub invested: String,
    pub value: String,
    pub xirr: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// `30 Dec 2026`.
    pub date: String,
    /// `December 2026`.
    pub month: String,
    pub net_worth: String,
    /// `up ₹50,000 (5.0%) since 21 Nov 2026`.
    pub change: Option<String>,
    pub fell: bool,
    pub goals: Option<GoalBar>,
    pub types: Vec<TypeRow>,
    /// Each section's title and lines.
    pub sections: Vec<(String, Vec<String>)>,
}

pub const FOOTER: &str = "Sent by Dhanboard, running on your own computer, after a statement check. Details are on its Imports page. To change who gets this email, open Statements by email settings there.";
const NO_CHANGE: &str = "There is no figure from a month ago to compare with yet.";
const NO_GOALS: &str = "No goals yet. Add one on the Goals page to follow it here.";
/// What an inbox shows beside the subject, also on a locked phone: no amounts.
const PREVIEW: &str = "Your net worth, goals and statements, in one place.";

pub fn as_text(r: &Report) -> String {
    let mut lines = vec![
        format!("Dhanboard, {}", r.date),
        String::new(),
        format!(
            "Net worth {}{}.",
            r.net_worth,
            r.change
                .as_ref()
                .map_or(String::new(), |c| format!(", {c}"))
        ),
    ];
    if r.change.is_none() {
        lines.push(NO_CHANGE.into());
    }
    if let Some(g) = &r.goals {
        lines.push(String::new());
        lines.push(format!("All goals together: {:.1}%", g.pct));
        lines.push(format!("  {}, {}", g.held, g.left));
    } else {
        lines.push(NO_GOALS.into());
    }
    lines.push(String::new());
    lines.push("By type (invested · current value · XIRR)".into());
    for t in &r.types {
        lines.push(format!(
            "  {}: {} · {} · {}",
            t.label, t.invested, t.value, t.xirr
        ));
    }
    for (title, said) in &r.sections {
        lines.push(String::new());
        lines.push(title.clone());
        lines.extend(said.iter().map(|l| format!("  {l}")));
    }
    lines.push(String::new());
    lines.push(FOOTER.into());
    lines.join("\n") + "\n"
}

/// Python's `html.escape(value, quote=False)`.
fn text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn heading(title: &str) -> String {
    format!(
        r#"<h2 style="margin:0 0 8px;{SERIF};font-size:21px;line-height:1.2;color:{INK}">{}</h2>"#,
        text(title)
    )
}

fn block(content: &str) -> String {
    format!(r#"<tr><td style="padding:22px 24px;border-top:1px solid {LINE}">{content}</td></tr>"#)
}

/// Python's `round(x, 1)`: the nearest tenth, as `{:.1}` writes it.
fn round_1(x: f64) -> f64 {
    format!("{x:.1}").parse().unwrap_or(x)
}

fn goal_bar(g: &GoalBar) -> String {
    // A cell of width 0 still takes space in some mail programs, so it is left out.
    let done = round_1(g.pct);
    let mut cells = String::new();
    for (width, colour) in [(done, GOLD), (100.0 - done, SOFT)] {
        if width > 0.0 {
            let _ = write!(
                cells,
                r#"<td width="{width:.1}%" height="10" bgcolor="{colour}" style="height:10px;font-size:0;line-height:0">&nbsp;</td>"#
            );
        }
    }
    let small = format!("font-size:14px;color:{GREY}");
    format!(
        r#"<table {TABLE}><tr><td style="padding-bottom:8px;color:{INK}"><b>All goals together</b></td><td align="right" style="padding-bottom:8px;color:{INK}"><b>{pct:.1}%</b></td></tr></table><table {TABLE} style="border-radius:5px;overflow:hidden"><tr>{cells}</tr></table><table {TABLE}><tr><td style="padding-top:8px;{small}">{held}</td><td align="right" style="padding-top:8px;{small}">{left}</td></tr></table>"#,
        pct = g.pct,
        held = text(&g.held),
        left = text(&g.left),
    )
}

fn types(rows: &[TypeRow]) -> String {
    let cells = |values: [&str; 4], tag: &str, style: &str| {
        let mut out = String::from("<tr>");
        for (i, v) in values.iter().enumerate() {
            let (align, pad) = if i == 0 { ("left", 0) } else { ("right", 10) };
            let _ = write!(
                out,
                r#"<{tag} align="{align}" style="padding:10px 0 10px {pad}px;{style}">{}</{tag}>"#,
                text(v)
            );
        }
        out + "</tr>"
    };
    let head = cells(
        ["Type", "Invested", "Current value", "XIRR"],
        "th",
        &format!("font-size:13px;font-weight:400;color:{GREY}"),
    );
    let style = format!("font-size:14px;color:{INK};border-top:1px solid {LINE}");
    let body: String = rows
        .iter()
        .map(|t| cells([&t.label, &t.invested, &t.value, &t.xirr], "td", &style))
        .collect();
    format!(
        r#"<table width="100%" cellpadding="0" cellspacing="0" border="0">{head}{body}</table>"#
    )
}

/// The first character in capitals, as Python's `s[0].upper() + s[1:]`.
fn capitalised(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The preview line, then enough unseen characters that the amounts below do not follow it.
fn preview() -> String {
    format!(
        r#"<div style="display:none;max-height:0;max-width:0;overflow:hidden;opacity:0;font-size:1px;line-height:1px;color:{PAGE}">{PREVIEW}{}</div>"#,
        "&#847;&zwnj;&nbsp;".repeat(100)
    )
}

fn header(date: &str) -> String {
    // The name is text, so it is there when a mail program holds pictures back.
    format!(
        r#"<table {TABLE} style="max-width:640px"><tr><td width="40" style="padding:0 0 14px"><img src="{LOGO}" width="40" height="40" alt="" style="display:block;border:0;border-radius:8px"></td><td align="left" style="padding:0 0 14px 10px;{SERIF};font-size:25px;line-height:1.1;color:{INK}">Dhanboard</td><td align="right" style="padding:0 0 14px 12px;font-size:14px;line-height:1.4;color:{GREY}">Portfolio summary<br>{}</td></tr></table>"#,
        text(date)
    )
}

pub fn as_html(r: &Report) -> String {
    let (colour, change) = match &r.change {
        Some(c) if r.fell => (LOSS, capitalised(c)),
        Some(c) => (GAIN, capitalised(c)),
        None => (GREY, NO_CHANGE.to_owned()),
    };
    let mut blocks = vec![
        format!(
            r#"<tr><td height="4" bgcolor="{GOLD}" style="height:4px;font-size:0;line-height:0;border-radius:14px 14px 0 0"></td></tr>"#
        ),
        format!(
            r#"<tr><td style="padding:26px 24px 24px"><p style="margin:0;font-size:15px;color:{GREY}">Net worth, {}</p><p style="margin:6px 0 0;{SERIF};font-size:42px;line-height:1.1;color:{INK}">{}</p><p style="margin:10px 0 0;font-size:15px;color:{colour}">{}</p></td></tr>"#,
            text(&r.month),
            text(&r.net_worth),
            text(&change)
        ),
        block(&r.goals.as_ref().map_or_else(
            || {
                format!(
                    r#"<p style="margin:0;font-size:15px;line-height:1.5;color:{GREY}">{NO_GOALS}</p>"#
                )
            },
            goal_bar,
        )),
        block(&(heading("By type") + &types(&r.types))),
    ];
    for (title, said) in &r.sections {
        let mut lines = String::new();
        for l in said {
            let _ = write!(
                lines,
                r#"<p style="margin:0;padding:6px 0;font-size:15px;line-height:1.5;color:{INK}">{}</p>"#,
                text(l)
            );
        }
        blocks.push(block(&(heading(title) + &lines)));
    }
    format!(
        r#"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="color-scheme" content="light"><title>Dhanboard</title></head><body style="margin:0;padding:0;background:{PAGE}">{}<table {TABLE} bgcolor="{PAGE}"><tr><td align="center" style="padding:24px 10px;{SANS}">{}<table {TABLE} bgcolor="{CARD}" style="max-width:640px;text-align:left;border:1px solid {LINE};border-radius:14px">{}</table><p style="max-width:600px;margin:18px auto 0;font-size:13px;line-height:1.5;color:{GREY}">{FOOTER}</p></td></tr></table></body></html>
"#,
        preview(),
        header(&r.date),
        blocks.concat(),
    )
}
