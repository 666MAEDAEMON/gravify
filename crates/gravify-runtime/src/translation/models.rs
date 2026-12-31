//! Pinned release manifest. Only paths in the shipped registry can become files on disk.
use super::*;
use flate2::read::GzDecoder;
use ring::digest::{Context, SHA256};
use std::io::{Read, Write};

const REGISTRY: &str = include_str!("../../../gravify-translate/models.txt");
const BASE: &str = "https://storage.googleapis.com/moz-fx-translations-data--303e-prod-translations-data/";
const BAD: &str = "The downloaded translation model failed verification.";
const MISSING: &str = "No offline model for these languages. Choose another service in Settings.";

struct Asset {
    name: &'static str,
    size: u64,
    sha: &'static str,
    url: &'static str,
}
fn pairs() -> impl Iterator<Item = (&'static str, &'static str)> {
    REGISTRY.lines().filter_map(|l| l.split_once(' '))
}
fn assets(pair: &str) -> Result<Vec<Asset>> {
    let (_, line) = pairs().find(|(k, _)| *k == pair).ok_or(MISSING)?;
    let mut words = line.split_ascii_whitespace();
    let mut result = Vec::new();
    while let Some(name) = words.next() {
        let size = words.next().ok_or(BAD)?.parse().map_err(|_| BAD)?;
        let sha = words.next().ok_or(BAD)?;
        let url = words.next().ok_or(BAD)?;
        result.push(Asset { name, size, sha, url });
    }
    Ok(result)
}
pub fn installed(root: &Path) -> Vec<(String, u64)> {
    pairs()
        .filter_map(|(k, _)| {
            let path = root.join(k);
            if !path.is_dir() {
                return None;
            }
            let bytes =
                assets(k).ok()?.into_iter().filter_map(|a| fs::metadata(path.join(a.name)).ok()).map(|s| s.len()).sum();
            Some((k.into(), bytes))
        })
        .collect()
}
pub fn remove(root: &Path, pair: &str) -> Result<()> {
    let dir = root.join(pair);
    for a in assets(pair)? {
        let path = dir.join(a.name);
        if path.exists() {
            fs::remove_file(path).map_err(|_| DISK)?;
        }
    }
    let _ = fs::remove_dir(dir);
    Ok(())
}
fn checksum(
    mut reader: impl Read,
    mut writer: impl Write,
    asset: &Asset,
    mut progress: impl FnMut(u64) -> Result<()>,
) -> Result<()> {
    let mut hash = Context::new(&SHA256);
    let mut buf = [0; 65536];
    let mut count = 0;
    loop {
        let n = reader.read(&mut buf).map_err(|_| BAD)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > asset.size {
            return Err(BAD);
        }
        hash.update(&buf[..n]);
        writer.write_all(&buf[..n]).map_err(|_| DISK)?;
        progress(count)?;
    }
    if count != asset.size || hex::encode(hash.finish().as_ref()) != asset.sha {
        return Err(BAD);
    }
    Ok(())
}

fn load(root: &Path, pair: &str, job: &Job) -> Result<gravify_translate::Model> {
    let files = assets(pair)?;
    let total: u64 = files.iter().map(|a| a.size).sum();
    let path = root.join(pair);
    fs::create_dir_all(&path).map_err(|_| DISK)?;
    let mut done = 0;
    for asset in files {
        job.check()?;
        let file = path.join(asset.name);
        if fs::File::open(&file).is_ok_and(|f| checksum(f, std::io::sink(), &asset, |_| job.check()).is_ok()) {
            done += asset.size;
            continue;
        }
        job.check()?;
        let mut last = 0;
        (job.emit)(Update::Download(job.serial, pair.into(), (100 * done / total) as u8));
        let response = client(false)?.get(format!("{BASE}{}", asset.url)).send().map_err(|_| NETWORK)?;
        let response = success(response)?;
        let tmp = path.join(format!("{}.{}.part", asset.name, std::process::id()));
        let result = (|| {
            let tmp_file = fs::File::create(&tmp).map_err(|_| DISK)?;
            let data = GzDecoder::new(response.take(asset.size + 1024 * 1024));
            checksum(data, tmp_file, &asset, |n| {
                job.check()?;
                let percent = ((done + n) * 100 / total) as u8;
                if percent > last {
                    last = percent;
                    (job.emit)(Update::Download(job.serial, pair.into(), percent));
                }
                Ok(())
            })?;
            fs::rename(&tmp, &file).map_err(|_| DISK)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result?;
        done += asset.size;
    }
    job.check()?;
    gravify_translate::Model::load(&path)
}

pub fn translate(
    root: &Path,
    from: &str,
    to: &str,
    mut lines: Vec<String>,
    job: &Job,
    emit: &(impl Fn(usize, String) + Sync),
) -> Result<()> {
    let direct = format!("{from}-{to}");
    let path = if assets(&direct).is_ok() { vec![direct] } else { vec![format!("{from}-en"), format!("en-{to}")] };
    for pair in &path {
        assets(pair)?;
    }
    for (i, pair) in path.iter().enumerate() {
        let model = load(root, pair, job)?;
        (job.emit)(Update::Translating(job.serial));
        let last = i + 1 == path.len();
        let results = std::sync::Mutex::new(vec![None; lines.len()]);
        model.batch(
            &lines,
            |idx, result| {
                if job.check().is_err() {
                    return;
                }
                if let Ok(s) = &result {
                    if last && !s.is_empty() {
                        emit(idx, s.clone());
                    }
                }
                results.lock().unwrap()[idx] = Some(result);
            },
            || job.check().is_err(),
        );
        // A pivot releases the source weights before opening the second direction.
        drop(model);
        job.check()?;
        lines = results.into_inner().unwrap().into_iter().map(|r| r.ok_or(BAD)?).collect::<Result<_>>()?;
        if lines.iter().any(String::is_empty) {
            return Err("A line could not be translated.");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registry_has_only_known_paths_and_hashes() {
        for (k, _) in pairs() {
            assert!(k.bytes().all(|c| c.is_ascii_lowercase() || c == b'-' || c == b'_'));
            for a in assets(k).unwrap() {
                assert!(matches!(a.name, "lexicalShortlist" | "vocab" | "model" | "srcVocab" | "trgVocab"));
                assert!(a.url.starts_with("models/") && !a.url.contains(".."));
                assert_eq!(hex::decode(a.sha).unwrap().len(), 32);
            }
        }
        assert!(assets("../x").is_err());
    }
    #[test]
    fn reject_incorrect_length_and_hash() {
        let a = Asset {
            name: "model",
            size: 3,
            sha: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            url: "",
        };
        for s in ["ab", "abc", "abd", "abcd"] {
            assert_eq!(checksum(s.as_bytes(), std::io::sink(), &a, |_| Ok(())).is_ok(), s == "abc");
        }
    }
}

#[test]
#[ignore = "Downloads pinned Mozilla assets for the stand-alone inference benchmark"]
fn prepare_translation_benchmark() {
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("GravifyLab/native/translation");
    let job = Job { serial: 1, generation: Default::default(), ticket: 0, emit: Arc::new(|_| {}) };
    for k in ["en-tr", "tr-en", "es-en", "de-en", "ja-en", "ko-en", "en-ja"] {
        load(&root, k, &job).unwrap_or_else(|e| panic!("{k}: {e}"));
    }
}
