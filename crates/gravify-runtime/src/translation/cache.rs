use super::*;
use ring::digest::{Context, SHA256};
use std::{collections::HashMap, sync::Mutex};

const LIMIT: u64 = 8 * 1024 * 1024;

fn key(song: &str, from: &str, config: &Config, lines: &[Arc<str>]) -> String {
    let mut hash = Context::new(&SHA256);
    let provider = format!("{:?}", config.provider);
    for part in
        [song, from, &config.target, &provider, &config.endpoint].into_iter().chain(lines.iter().map(AsRef::as_ref))
    {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part.as_bytes());
    }
    hex::encode(hash.finish().as_ref())
}

fn group(lines: &[Arc<str>]) -> (Vec<String>, Vec<Vec<usize>>) {
    let mut unique = vec![];
    let mut index: HashMap<&str, usize> = HashMap::new();
    let mut groups: Vec<Vec<usize>> = vec![];
    for (i, s) in lines.iter().enumerate() {
        let text = s.trim();
        if skip(text) {
            continue;
        }
        let slot = *index.entry(text).or_insert_with(|| {
            unique.push(text.to_owned());
            groups.push(Vec::new());
            unique.len() - 1
        });
        groups[slot].push(i);
    }
    (unique, groups)
}

fn prune(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut items = entries
        .flatten()
        .filter_map(|entry| {
            if entry.path().extension()?.to_str()? != "lines" {
                return None;
            }
            let info = entry.metadata().ok()?;
            Some((info.modified().ok()?, info.len(), entry.path()))
        })
        .collect::<Vec<_>>();
    items.sort_unstable();
    let mut size = 0;
    for (_, len, p) in items.into_iter().rev() {
        size += len;
        if size > LIMIT {
            let _ = fs::remove_file(p);
        }
    }
}
fn read(path: &Path) -> Option<Vec<String>> {
    if fs::metadata(path).ok()?.len() > LIMIT {
        return None;
    }
    let raw = fs::read(path).ok()?;
    #[cfg(windows)]
    return gravify_api::session::decode_protected(raw).ok();
    #[cfg(not(windows))]
    serde_json::from_slice(&raw).ok()
}
fn save(path: &Path, data: &[String]) {
    #[cfg(windows)]
    let encoded = gravify_api::session::encode_protected(&data);
    #[cfg(not(windows))]
    let encoded = serde_json::to_vec(data);
    if let Ok(raw) = encoded {
        if raw.len() as u64 <= LIMIT && write_file_atomic(path, &raw).is_ok() {
            if let Some(dir) = path.parent() {
                prune(dir);
            }
        }
    }
}

pub fn translate(root: &Path, config: &Config, job: &Job, song: &str, from: &str, lines: &[Arc<str>]) -> Result<()> {
    if lines.len() > 2048 || lines.iter().any(|l| l.len() > 4096) {
        return Err("Lyrics are too long to translate.");
    }
    let path = root.join("cache").join(format!("{}.lines", key(song, from, config, lines)));
    let (unique, groups) = group(lines);
    if unique.is_empty() {
        return Ok(());
    }
    let send = |index: usize, text: &str| {
        let text: Arc<str> = text.into();
        for &row in &groups[index] {
            (job.emit)(Update::Line(job.serial, row, text.clone()));
        }
    };
    if let Some(saved) = read(&path).filter(|v| v.len() == unique.len()) {
        for (i, s) in saved.iter().enumerate() {
            job.check()?;
            send(i, s);
        }
        if let Ok(f) = fs::File::options().write(true).open(&path) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
        return Ok(());
    }
    let results = Mutex::new(vec![String::new(); unique.len()]);
    let emit = |i: usize, s: String| {
        send(i, &s);
        results.lock().unwrap()[i] = s;
    };
    if config.provider == Provider::Mozilla {
        models::translate(root, from, &config.target, unique, job, &emit)?;
    } else {
        providers::translate(config, from, &unique, job, &emit)?;
    }
    job.check()?;
    save(&path, &results.into_inner().unwrap());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_lines_share_one_request_and_cache_is_scoped_to_song_language_and_text() {
        let lines = ["Test", "la la la", "♪", "Test", " Another ", ""].map(Arc::<str>::from);
        let (unique, indices) = group(&lines);
        assert_eq!(unique, ["Test", "Another"]);
        assert_eq!(indices, [vec![0, 3], vec![4]]);
        let cfg =
            Config { target: "tr".into(), provider: Provider::Mozilla, key: String::new(), endpoint: String::new() };
        let id = key("one", "en", &cfg, &lines);
        assert_ne!(id, key("two", "en", &cfg, &lines));
        assert_ne!(id, key("one", "de", &cfg, &lines));
        assert_ne!(id, key("one", "en", &cfg, &lines[..5]));
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("test.lines");
        save(&p, &unique);
        assert_eq!(read(&p).unwrap(), unique);
        fs::File::create(&p).unwrap().set_len(LIMIT + 1).unwrap();
        prune(dir.path());
        assert!(!p.exists());
    }
}
