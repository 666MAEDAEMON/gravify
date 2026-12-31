//! Checks the output with real ears. It takes a minute.
//!
//! `hear` lists the devices and opens none of them. `hear --aloud` plays a quiet tone. With the number of a device
//! (`hear --aloud 2`) it plays there, and at the end once more with the device for itself alone.

#[cfg(any(not(any(windows, target_os = "linux", target_os = "macos")), feature = "silent"))]
fn main() {
    eprintln!("this build has no output with a device");
}

#[cfg(all(any(windows, target_os = "linux", target_os = "macos"), not(feature = "silent")))]
fn main() {
    use gravify_audio::device::{self, Choice};
    use gravify_audio::{Player, Reader, Request, Silent};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let (_feeder, _knobs, feed) = gravify_audio::ring::ring(64, Silent::RATE, 0.0);
    let (tx, rx) = mpsc::channel();
    let listed = match device::start(feed, Choice::default(), move |found| drop(tx.send(found))) {
        Ok(out) => out,
        Err(e) => {
            eprintln!("{e}");
            return;
        }
    };
    let devices = rx.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
    drop(listed);
    for (i, d) in devices.iter().enumerate() {
        println!("{i}: {}{}", d.name, if d.available { "" } else { " (not plugged in)" });
    }
    if !args.iter().any(|a| a == "--aloud") {
        println!("Nothing was played. `hear --aloud` plays a quiet tone on the default device, `hear --aloud 0` on 0.");
        return;
    }
    let number = args.iter().find_map(|a| a.parse::<usize>().ok());
    let id = number.and_then(|n| devices.get(n)).map(|d| d.id.clone());

    // Two tones by turns, 26 dB below the loudest, so that a gap or a repetition can be heard.
    let samples = (0..Silent::RATE * 120).flat_map(|i| {
        let hz = if (i / Silent::RATE).is_multiple_of(2) { 440.0 } else { 550.0 };
        let s = ((std::f64::consts::TAU * hz * f64::from(i) / f64::from(Silent::RATE)).sin() * 1640.0) as i16;
        [s.to_le_bytes(), s.to_le_bytes()].concat()
    });
    let samples: Vec<u8> = samples.collect();
    let mut file = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
    file.extend(Silent::RATE.to_le_bytes());
    file.extend((Silent::RATE * 4).to_le_bytes());
    file.extend(b"\x04\0\x10\0data");
    file.extend((samples.len() as u32).to_le_bytes());
    file.extend(samples);
    let size = file.len() as u32 - 8;
    file[4..8].copy_from_slice(&size.to_le_bytes());

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    let mut selector = None;
    let choice = Choice { id: id.clone(), exclusive: false };
    let output = |feed| -> Result<_, String> {
        let (output, s) = device::start(feed, choice, |_| println!("   (the list of devices was read)"))
            .map_err(|e| e.to_string())?;
        selector = Some(s);
        Ok(output)
    };
    let player = match Player::try_start(
        runtime.handle().clone(),
        Silent::RATE,
        1.0,
        |feed| output(feed).map_err(std::io::Error::other),
        Arc::new(|| {}),
    ) {
        Ok(player) => player,
        Err(e) => {
            eprintln!("{e}");
            return;
        }
    };
    let data: Arc<[u8]> = file.into();
    let open = Arc::new(move |_| -> gravify_audio::stream::Later<_> {
        let reader = Reader::memory(data.clone());
        Box::pin(async move { Ok(reader.into()) })
    });
    let wait = |seconds| std::thread::sleep(Duration::from_secs(seconds));
    println!("1. A quiet tone that changes every second, for 5 s. No cracks, no gaps.");
    player.load(
        Request {
            id: "tone".into(),
            title: Some("gravify Tone Check".into()),
            duration: None,
            spoken: false,
            costly: false,
            open,
        },
        Duration::ZERO,
        true,
    );
    wait(5);
    println!("2. Silence for 4 s.");
    player.pause();
    wait(1);
    let turns = player.turns();
    wait(3);
    println!("   the decoder woke up {} times meanwhile (0 is right)", player.turns() - turns);
    println!(
        "3. The tone for 25 s. Change the default device in the system, or unplug the active one and plug it back."
    );
    println!("   The tone has to follow within a second.");
    player.play();
    wait(25);
    if let (Some(id), Some(selector)) = (id, selector) {
        if cfg!(windows) {
            println!("4. The same device for this program alone, 8 s. Other programs are silent there meanwhile.");
            selector.choose(Choice { id: Some(id), exclusive: true });
            wait(8);
            println!("5. Shared again, 3 s.");
            selector.choose(Choice::default());
            wait(3);
        }
    }
    println!("Position at the end: {:.1} s", player.state().position.as_secs_f64());
}
