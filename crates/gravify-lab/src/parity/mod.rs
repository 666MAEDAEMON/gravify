//! Only approved case names and numeric measurements may leave the private lab directory.
mod compare;
mod facts;
mod fixture;
mod interact;
mod project;
mod render;
mod review;

use compare::Layout;
use fixture::Fixture;
use image::RgbImage;
use render::Covers;
use serde::{Deserialize, Serialize};
use std::{
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

const CASES: &str = include_str!("cases.txt");
const SIZES: &[(u32, u32)] = &[(1440, 900), (1920, 1080), (800, 600)];
const HELP: &str =
    "--parity <page/state|all> [--size 1440x900] [--offline] [--review] or --parity-summary [--date YYYY-MM-DD]";

fn date(s: &str) -> bool {
    s.len() == 10 && s.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() })
}

#[derive(Serialize, Deserialize)]
struct Metrics {
    elements: usize,
    off: usize,
    changed: u64,
    compared: u64,
    missing_covers: usize,
    replayed: usize,
    projected: usize,
}

impl Metrics {
    fn percent(&self) -> f64 {
        100. * self.changed as f64 / self.compared as f64
    }
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn number<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(|| "-".into(), |n| n.to_string())
}

fn has_content(key: &str, cmp: &compare::Comparison) -> bool {
    let required = match key.split('/').next() {
        Some("library") => "library-item#",
        Some("panels") => "queue-row#",
        Some("playlist" | "album" | "artist") => "entity-header#",
        _ => "main-view#",
    };
    cmp.rows.iter().any(|r| r.name.starts_with(required))
}

async fn measure(
    root: &Path,
    out: &Path,
    key: &str,
    size: (u32, u32),
    covers: &mut Covers,
    review: bool,
) -> Result<(), &'static str> {
    let base = root.join("reference").join(key);
    let mut fixture: Fixture = read(&base.with_extension("player.json")).ok_or("missing or invalid player fixture")?;
    fixture.height = size.1;
    fixture.case = key.rsplit_once('-').ok_or("case")?.0.into();
    let mut page = base.with_extension("page.json");
    if fixture.case == "artist/paired" {
        // Captured without its page. The same artist is in the default state.
        page = root.join("reference").join(key.replace("paired", "default")).with_extension("page.json");
    }
    if fixture.case == "playlist/paired" {
        // The same list as in another state. What the pointer did there does not belong to this one.
        page = root.join("reference").join(key.replace("paired", "wide-artwork")).with_extension("page.json");
    }
    if page.exists() {
        fixture.page = read(&page).ok_or("invalid page")?;
        if fixture.case == "playlist/paired" {
            fixture.page["hover"] = serde_json::Value::Null;
            fixture.page["scroll"] = serde_json::Value::Null;
        }
    }
    let layout: Layout = read(&base.with_extension("json")).ok_or("invalid layout")?;
    fixture.facts = covers.facts(root, &fixture.snapshot);
    fixture.complete(root, key, &layout);
    fixture.project_destinations(&layout);
    let reference = image::open(base.with_extension("png")).map_err(|_| "reference image")?.into_rgb8();
    if reference.dimensions() != size {
        return Err("reference size");
    }
    let render = render::draw(root, &fixture, size, covers, &layout).await?;
    if fixture.case == "library/expanded-full" {
        // A hidden Home slot stays in the DOM underneath the full library.
        fixture.masks.retain(|m| m[1] < 64);
    }
    fixture.masks.extend(fixture.filled(&layout));
    fixture.masks.extend(&render.gaps);
    let diff = compare::pixels(&reference, &render.pixels, &fixture.masks)?;
    let cmp = compare::elements(&layout, &render.marks);
    if !review && (!render.loaded || !has_content(key, &cmp)) {
        return Err("requested view has no matching content marks");
    }
    let metrics = Metrics {
        elements: cmp.rows.len(),
        off: cmp.rows.iter().filter(|r| r.distance() > 1.).count(),
        changed: diff.changed,
        compared: diff.compared,
        missing_covers: render.missing,
        replayed: render.queries,
        projected: render.projected,
    };
    let mut table = String::from("element\tdx\tdy\tdw\tdh\ttext_changed\tfont_delta\tmax_rgb_delta\n");
    for row in &cmp.rows {
        let [x, y, w, h] = row.delta;
        writeln!(
            table,
            "{}\t{x:.2}\t{y:.2}\t{w:.2}\t{h:.2}\t{}\t{}\t{}",
            row.name,
            number(row.text.map(u8::from)),
            number(row.font),
            number(row.color)
        )
        .unwrap();
    }
    let dest = out.join(key);
    fs::create_dir_all(&dest).map_err(|_| "output folder")?;
    fs::write(dest.join("elements.tsv"), table).map_err(|_| "element table")?;
    fs::write(dest.join("unmatched.txt"), format!("element reference native\n{}\n", cmp.unmatched.join("\n")))
        .map_err(|_| "count table")?;
    if review {
        review::save(&dest, &fixture.case, &layout, &render, &metrics, &cmp, &diff)?;
        println!(
            "{key} {:.2}% loaded {} replay {} bridge {}",
            metrics.percent(),
            render.loaded,
            metrics.replayed,
            metrics.projected
        );
        return Ok(());
    }
    let mut side = RgbImage::new(size.0 * 2, size.1);
    image::imageops::replace(&mut side, &reference, 0, 0);
    image::imageops::replace(&mut side, &render.pixels, size.0 as i64, 0);
    side.save(dest.join("side.png")).map_err(|_| "side image")?;
    diff.heat.save(dest.join("heat.png")).map_err(|_| "heat image")?;
    fs::write(dest.join("metrics.json"), serde_json::to_vec(&metrics).unwrap()).map_err(|_| "metrics")?;
    println!(
        "{key} elements {} off {} pixels {:.2}% covers_missing {} replay {} bridge {}",
        metrics.elements,
        metrics.off,
        metrics.percent(),
        metrics.missing_covers,
        metrics.replayed,
        metrics.projected
    );
    for row in cmp.rows.iter().take(4) {
        println!("{} {:?}", row.name, row.delta)
    }
    Ok(())
}

fn summary(root: &Path, out: &Path, day: &str) -> Result<(), &'static str> {
    let mut doc=format!("# Parity measurements\n\n{day} UTC. A dash means no paired measurement. Counts cover matched marks only. Pixels exclude masks and allow for antialiasing. See [the lab guide](../crates/gravify-lab/PARITY.md) for inputs and limitations.\n\n| Page | State | Size | Compared | Off by >1 px | Different pixels |\n|---|---|---|---:|---:|---:|\n");
    let mut measured = 0;
    for case in CASES.lines() {
        let (page, state) = case.split_once('/').ok_or("case name")?;
        for (w, h) in SIZES {
            let key = format!("{case}-{w}x{h}");
            if !root.join("reference").join(&key).with_extension("png").exists() {
                continue;
            }
            write!(doc, "| {page} | {state} | {w}x{h} | ").unwrap();
            if let Some(m) = read::<Metrics>(&out.join(key).join("metrics.json")) {
                measured += 1;
                writeln!(doc, "{} | {} | {:.2}% |", m.elements, m.off, m.percent()).unwrap();
            } else {
                doc.push_str("— | — | — |\n")
            }
        }
    }
    if measured == 0 {
        return Err("no measurements for this date");
    }
    fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/parity.md"), doc).map_err(|_| "summary")?;
    println!("measured {measured}");
    Ok(())
}

pub fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let summary_only = args.next().as_deref() == Some("--parity-summary");
    let case = if summary_only { "all".into() } else { args.next().ok_or(HELP)? };
    if case != "all" && !CASES.lines().any(|v| v == case) {
        return Err("unknown parity case".into());
    }
    let mut size = None;
    let mut offline = false;
    let mut review = false;
    let mut day = time::OffsetDateTime::now_utc().date().to_string();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--offline" => offline = true,
            "--review" if !summary_only => {
                review = true;
                offline = true;
            }
            "--date" if summary_only => day = args.next().filter(|d| date(d)).ok_or(HELP)?,
            "--size" if !summary_only => {
                let value = args.next().ok_or(HELP)?;
                size = Some(*SIZES.iter().find(|(w, h)| format!("{w}x{h}") == value).ok_or(HELP)?);
            }
            _ => return Err(HELP.into()),
        }
    }
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("lab folder")?).join("GravifyLab");
    let out = root.join("parity").join(if review { "review" } else { &day });
    let out = if let Ok(name) = std::env::var("GRAVIFY_PARITY_RUN") {
        if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
            return Err("invalid parity run name".into());
        }
        out.join(name)
    } else {
        out
    };
    if summary_only {
        return summary(&root, &out, &day).map_err(Into::into);
    }
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| "runtime")?;
    let mut covers = Covers::new(&root, offline)?;
    let mut counts = [0, 0, 0];
    for case in CASES.lines().filter(|&v| case == "all" || case == v) {
        for &dims in SIZES.iter().filter(|&&s| size.is_none_or(|v| s == v)) {
            let key = format!("{case}-{}x{}", dims.0, dims.1);
            if !root.join("reference").join(&key).with_extension("player.json").is_file() {
                counts[1] += 1;
                continue;
            }
            match rt.block_on(measure(&root, &out, &key, dims, &mut covers, review)) {
                Ok(()) => counts[0] += 1,
                Err(reason) => {
                    counts[2] += 1;
                    eprintln!("{key} {reason}")
                }
            }
        }
    }
    println!("measured {} unpaired {} failed {}", counts[0], counts[1], counts[2]);
    if counts[0] == 0 || counts[2] > 0 {
        return Err("parity incomplete".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_shell_alone_cannot_stand_in_for_a_panel() {
        let shell = compare::Comparison {
            rows: vec![compare::Row {
                name: "main-view#0".into(),
                delta: [0.; 4],
                text: None,
                font: None,
                color: None,
            }],
            unmatched: vec![],
        };
        assert!(!has_content("panels/paired", &shell));
        assert!(!has_content("library/paired", &shell));
        assert!(!has_content("playlist/paired", &shell));
    }
}
