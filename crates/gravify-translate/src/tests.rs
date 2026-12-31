use crate::Model;
use std::{path::PathBuf, time::Instant};

#[cfg(windows)]
fn memory() -> (usize, usize) {
    use windows_sys::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
    // SAFETY: a valid process pseudo-handle and writable structure of the declared size.
    unsafe {
        let mut counts: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        let size = std::mem::size_of_val(&counts) as u32;
        assert_ne!(
            K32GetProcessMemoryInfo(GetCurrentProcess(), (&mut counts as *mut PROCESS_MEMORY_COUNTERS_EX).cast(), size),
            0
        );
        (counts.PrivateUsage / 1024, counts.PeakPagefileUsage / 1024)
    }
}
#[cfg(not(windows))]
fn memory() -> (usize, usize) {
    (0, 0)
}

#[test]
#[ignore = "requires verified Mozilla files under GravifyLab/native/translation"]
fn real() {
    let root = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("GravifyLab/native/translation");
    for (key, s) in [
        ("en-tr", "The little blue boat is waiting near the bridge."),
        ("tr-en", "Küçük kedi pencerenin önünde uyuyor."),
        ("es-en", "La tienda de mi barrio abre a las nueve."),
        ("de-en", "Am Montag bringe ich das Fahrrad zur Schule."),
        ("ja-en", "昨日、駅の近くで赤い傘を買いました。"),
        ("ko-en", "내일 아침에 공원에서 만나요."),
        ("en-ja", "We planted three trees in the garden."),
    ] {
        let start = Instant::now();
        let model = Model::load(&root.join(key)).unwrap_or_else(|e| panic!("{key} {e}"));
        let translated = model.translate(s).unwrap();
        let hint = match key {
            "en-tr" => "tekne",
            "tr-en" => "cat",
            "es-en" => "nine",
            "de-en" => "monday",
            "ja-en" => "umbrella",
            "ko-en" => "park",
            "en-ja" => "庭",
            _ => unreachable!(),
        };
        assert!(translated.to_lowercase().contains(hint), "{key}: {translated}");
        println!("{key} {translated} {:?} {:?} KiB", start.elapsed(), memory());
        if std::env::var_os("GRAVIFY_BENCH").is_some() {
            let lines = (0..50).map(|i| format!("{s} {}", i + 1)).collect::<Vec<_>>();
            let now = Instant::now();
            model.batch(&lines, |_, r| assert!(!r.unwrap().is_empty()), || false);
            println!("50 {key} {:?} {:?} KiB", now.elapsed(), memory());
        }
        drop(model);
        println!("after drop {:?} KiB", memory());
    }
}
