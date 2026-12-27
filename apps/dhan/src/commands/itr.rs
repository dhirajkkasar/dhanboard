//! `dhan itr`: a member's income tax return for a financial year.

use std::io::Write;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{file_name, read_file};
use crate::cli::{Itr, Year};
use crate::client::{Client, FilePart, Stop};
use crate::lookup;
use crate::show::{pad, thousands};
use crate::term::Term;

#[derive(Debug, Deserialize)]
struct Return {
    id: i64,
    fy_label: String,
    ay_label: String,
    form_type: Option<String>,
    status: String,
    schema_version: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Returns {
    returns: Vec<Return>,
}

pub(super) fn run(action: Itr, api: &Client, term: &mut dyn Term) -> Result<(), Stop> {
    match action {
        Itr::Prepare { year, member_name } => {
            let member = lookup::member(api, term, &year.pan, member_name.as_deref())?;
            let r: Return = api.post(
                "/itr/returns",
                &[],
                Some(&json!({"member_id": member, "fy": year.fy})),
            )?;
            term.say(&format!(
                "✓ Prepared ITR return {} — FY {} (AY {}, status={})",
                r.id, r.fy_label, r.ay_label, r.status
            ));
            Ok(())
        }
        Itr::List { pan } => list(api, term, &pan),
        Itr::Form16 { year, file } => {
            let (id, r) = document(api, &year, "form16", &file)?;
            let employers = r["input"]["salary"].as_array().map_or(0, Vec::len);
            term.say(&format!(
                "✓ Attached Form 16 to return {id} — {employers} employer(s) on file"
            ));
            warnings(term, &r);
            Ok(())
        }
        Itr::TaxStatement { year, file } => {
            let (id, r) = document(api, &year, "tax-statement", &file)?;
            term.say(&format!("✓ Read the tax statement into return {id}"));
            warnings(term, &r);
            Ok(())
        }
        Itr::Prefill { year, file } => {
            let (id, r) = document(api, &year, "prefill", &file)?;
            term.say(&format!("✓ Read the pre-filled file into return {id}"));
            warnings(term, &r);
            Ok(())
        }
        Itr::ImportFiled { pan, file } => {
            let member = lookup::existing_member(api, &pan)?.to_string();
            let bytes = read_file(&file, &[])?;
            let r: Value = api.upload(
                "/itr/returns",
                &[("member_id", &member)],
                &FilePart {
                    name: &file_name(&file),
                    content_type: "application/json",
                    bytes: &bytes,
                },
                &[],
            )?;
            term.say(&format!(
                "✓ Imported the filed return for AY {}",
                r["ay_label"].as_str().unwrap_or("?")
            ));
            warnings(term, &r);
            Ok(())
        }
        Itr::Revise(year) => {
            let id = find(api, &year)?;
            let r: Return = api.post(&format!("/itr/returns/{id}/revise"), &[], None)?;
            term.say(&format!(
                "✓ Return {} revises the filed one, which stays as it is",
                r.id
            ));
            Ok(())
        }
        Itr::Check(year) => check(api, term, &year),
        Itr::Assemble(year) => assemble(api, term, &year),
        Itr::Generate { year, confirm, out } => {
            let id = find(api, &year)?;
            let r = generate(api, term, id, confirm)?;
            term.say(&format!(
                "✓ ITR JSON generated — return {id}, status={}, schema={}",
                r.status,
                r.schema_version.as_deref().unwrap_or("None")
            ));
            if let Some(out) = out {
                write_file(api, term, id, &out)?;
            }
            Ok(())
        }
        Itr::Download { year, out } => {
            let id = find(api, &year)?;
            write_file(api, term, id, &out)
        }
    }
}

/// Makes the file. Where figures differ from the department's, the server says so: at a
/// terminal the reason is shown and `YES` asked for; elsewhere `--confirm` is needed, as in
/// Python.
fn generate(api: &Client, term: &mut dyn Term, id: i64, confirm: bool) -> Result<Return, Stop> {
    let path = format!("/itr/returns/{id}/generate");
    let query: &[(&str, &str)] = if confirm { &[("confirm", "true")] } else { &[] };
    match api.post(&path, query, None) {
        Err(e) if e.needs_confirmation().is_some() => {
            let reason = e.needs_confirmation().unwrap_or_default().to_owned();
            if !term.interactive() {
                return Err(Stop::say(format!(
                    "{reason} If so, repeat it with --confirm"
                )));
            }
            term.say(&format!("  ! {reason}"));
            if super::ask(term, "Type YES to make the file anyway: ")? != "YES" {
                return Err(Stop::say("No file was made."));
            }
            api.post(&path, &[("confirm", "true")], None)
        }
        other => other,
    }
}

/// The member's latest return for the year (a revision comes after the first).
fn find(api: &Client, year: &Year) -> Result<i64, Stop> {
    let member = lookup::existing_member(api, &year.pan)?.to_string();
    let all: Returns = api.get("/itr/returns", &[("member_id", &member)])?;
    all.returns
        .iter()
        .rev()
        .find(|r| r.fy_label == year.fy)
        .map(|r| r.id)
        .ok_or_else(|| {
            let pan = year.pan.trim().to_uppercase();
            Stop::say(format!(
                "No ITR return for PAN {pan} / FY {}.\n  → Run: dhan itr prepare --pan {pan} --fy {}",
                year.fy, year.fy
            ))
        })
}

fn list(api: &Client, term: &mut dyn Term, pan: &str) -> Result<(), Stop> {
    let member = lookup::existing_member(api, pan)?.to_string();
    let all: Returns = api.get("/itr/returns", &[("member_id", &member)])?;
    term.say(&format!(
        "{} {} {} {} {} Schema",
        pad("ID", 5),
        pad("FY", 9),
        pad("AY", 9),
        pad("Form", 6),
        pad("Status", 11)
    ));
    term.say(&"─".repeat(62));
    for r in &all.returns {
        term.say(&format!(
            "{} {} {} {} {} {}",
            pad(&r.id.to_string(), 5),
            pad(&r.fy_label, 9),
            pad(&r.ay_label, 9),
            pad(r.form_type.as_deref().unwrap_or("-"), 6),
            pad(&r.status, 11),
            r.schema_version.as_deref().unwrap_or("-")
        ));
    }
    Ok(())
}

/// A document read into the return: the return's ID and the server's answer.
fn document(api: &Client, year: &Year, kind: &str, file: &Path) -> Result<(i64, Value), Stop> {
    let id = find(api, year)?;
    let bytes = read_file(file, &[])?;
    let content_type = match file.extension().map(|e| e.to_string_lossy().to_lowercase()) {
        Some(e) if e == "pdf" => "application/pdf",
        Some(e) if e == "json" => "application/json",
        Some(e) if e == "zip" => "application/zip",
        _ => "application/octet-stream",
    };
    let r = api.upload(
        &format!("/itr/returns/{id}/documents"),
        &[("kind", kind)],
        &FilePart {
            name: &file_name(file),
            content_type,
            bytes: &bytes,
        },
        &[],
    )?;
    Ok((id, r))
}

fn warnings(term: &mut dyn Term, r: &Value) {
    for w in r["warnings"].as_array().into_iter().flatten() {
        term.say(&format!("  ⚠ {}", w.as_str().unwrap_or_default()));
    }
}

fn texts(v: &Value) -> impl Iterator<Item = &str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str)
}

fn check(api: &Client, term: &mut dyn Term, year: &Year) -> Result<(), Stop> {
    let id = find(api, year)?;
    let page: Value = api.get(&format!("/itr/returns/{id}"), &[("checks", "true")])?;
    let r = &page["readiness"];
    if r.is_null() {
        return Err(Stop::say(
            page["readiness_message"]
                .as_str()
                .unwrap_or("The return cannot be checked.")
                .to_owned(),
        ));
    }
    term.say(if r["ready"].as_bool() == Some(true) {
        "✓ Nothing is missing"
    } else {
        "Still missing:"
    });
    for item in texts(&r["missing"]) {
        term.say(&format!("  • {item}"));
    }
    for item in texts(&r["suggestions"]) {
        term.say(&format!("  Recommended: {item}"));
    }
    let sold: Vec<&str> = texts(&r["sold"]).collect();
    if !sold.is_empty() {
        term.say(&format!("  Sales on record: {}", sold.join(", ")));
    }
    Ok(())
}

fn assemble(api: &Client, term: &mut dyn Term, year: &Year) -> Result<(), Stop> {
    let id = find(api, year)?;
    let draft: Value = api.post(&format!("/itr/returns/{id}/assemble"), &[], None)?;
    let rupees = |v: &Value| thousands(v.as_f64().unwrap_or(0.0));
    term.say(&format!(
        "✓ Assembled return {id} — form={}, income ₹{}, tax ₹{}",
        draft["form"].as_str().unwrap_or("?"),
        rupees(&draft["tax"]["normal_income"]),
        rupees(&draft["tax"]["total_tax_inr"])
    ));
    let c = &draft["regime_comparison"];
    if let Some(better) = c["better"].as_str().filter(|b| !b.is_empty()) {
        term.say(&format!(
            "  regime: {better} cheaper — new ₹{} vs old ₹{} (saves ₹{})",
            rupees(&c["new"]["total_tax_inr"]),
            rupees(&c["old"]["total_tax_inr"]),
            rupees(&c["saving_inr"])
        ));
    }
    for row in draft["comparison"].as_array().into_iter().flatten() {
        if row["open"].as_bool() == Some(true) {
            term.say(&format!(
                "  ≠ {}: return ₹{}, department ₹{}",
                row["label"].as_str().unwrap_or("?"),
                rupees(&row["used"]),
                rupees(&row["theirs"])
            ));
        }
    }
    for w in texts(&draft["warnings"]) {
        term.say(&format!("  ⚠ {w}"));
    }
    Ok(())
}

/// The return file, written for its owner alone: it holds the PAN, Aadhaar and bank details.
/// It is written to a new file beside `out` and then put in its place, so an existing file
/// or a link at `out` is replaced, not written through, and never keeps looser permissions.
fn write_file(api: &Client, term: &mut dyn Term, id: i64, out: &Path) -> Result<(), Stop> {
    let bytes = api.download(&format!("/itr/returns/{id}/json"))?;
    let cannot = |e: std::io::Error| Stop::say(format!("Cannot write {}: {e}", out.display()));
    if out.is_dir() {
        return Err(Stop::say(format!("{} is a folder.", out.display())));
    }
    let name = out
        .file_name()
        .ok_or_else(|| Stop::say(format!("{} is not a file name.", out.display())))?;
    let folder = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let draft = folder.join(format!(
        ".{}.{}.part",
        name.to_string_lossy(),
        std::process::id()
    ));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options
        .open(&draft)
        .and_then(|mut f| f.write_all(&bytes).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&draft, out));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&draft);
        return Err(cannot(e));
    }
    term.say(&format!(
        "✓ Wrote {} — import it with the Common Offline Utility (offline import; do NOT upload the JSON to the portal).",
        out.display()
    ));
    Ok(())
}
