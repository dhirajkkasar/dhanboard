//! How the monthly email looks: the same report as plain text and as HTML. No figures are
//! worked out here. Ported from `app/services/inbox/summary_view.py`.
//!
//! Mail programs drop style sheets, flexbox and web fonts, so the HTML is tables with inline
//! styles, in the web app's light theme.

use std::fmt::Write as _;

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
    pub month: String,
    pub net_worth: String,
    /// `up ₹50,000 (5.0%) since 21 Nov 2026`.
    pub change: Option<String>,
    pub fell: bool,
    pub goals: Option<GoalBar>,
    pub types: Vec<TypeRow>,
    /// Each section's title and lines.
    pub sections: Vec<(String, Vec<String>)>,
    pub footer: String,
}

pub const FOOTER: &str = "Details are on the Imports page of the tracker.";

pub fn as_text(r: &Report) -> String {
    let mut lines = vec![format!(
        "Net worth {}{}.",
        r.net_worth,
        r.change
            .as_ref()
            .map_or(String::new(), |c| format!(", {c}"))
    )];
    if let Some(g) = &r.goals {
        lines.push(String::new());
        lines.push(format!("All goals together: {:.1}%", g.pct));
        lines.push(format!("  {}, {}", g.held, g.left));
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
    lines.push(r.footer.clone());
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

pub fn as_html(r: &Report) -> String {
    let change = r.change.as_ref().map_or(String::new(), |c| {
        format!(
            r#"<p style="margin:10px 0 0;font-size:15px;color:{}">{}</p>"#,
            if r.fell { LOSS } else { GAIN },
            text(&capitalised(c))
        )
    });
    let mut blocks = vec![format!(
        r#"<tr><td style="padding:26px 24px 22px"><p style="margin:0;font-size:15px;color:{GREY}">Net worth, {}</p><p style="margin:6px 0 0;{SERIF};font-size:38px;line-height:1.1;color:{INK}">{}</p>{change}</td></tr>"#,
        text(&r.month),
        text(&r.net_worth)
    )];
    if let Some(g) = &r.goals {
        blocks.push(block(&goal_bar(g)));
    }
    blocks.push(block(&(heading("By type") + &types(&r.types))));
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
        r#"<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head><body style="margin:0;padding:0;background:{PAGE}"><table {TABLE} bgcolor="{PAGE}"><tr><td align="center" style="padding:20px 10px;{SANS}"><table {TABLE} bgcolor="{CARD}" style="max-width:640px;text-align:left;border:1px solid {LINE};border-radius:14px">{}</table><p style="margin:16px 0 0;font-size:13px;color:{GREY}">{}</p></td></tr></table></body></html>
"#,
        blocks.concat(),
        text(&r.footer)
    )
}
