//! With every extension on that comes with the program, all buttons of the player still have their room.
//! `GRAVIFY_LAB_OUT=<folder>` keeps the pictures.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::builtin::{BuiltIn, Change, Intent, LoopIntent};
use gravify_state::dialogs::TimerOptions;
use gravify_state::{Action, Event, RightPanel, Setting};

fn all_on(width: u32, theme: &str, right: Option<RightPanel>) -> Lab {
    let height = (width * 10 / 16).min(1200);
    let setup = Setup { page: "/playlist/showcase".into(), width, height, right, showcase: true, ..Setup::default() };
    let mut l = Lab::new(&setup).unwrap();
    l.theme(theme).unwrap();
    for one in BuiltIn::ALL {
        l.built_in(one.key(), true).unwrap();
    }
    let mut report = gravify_lab::fake::playing();
    (report.is_playing, report.position_ms, report.allowed.seek) = (true, 70_000, true);
    let song = report.playing.as_ref().unwrap().item.uri().clone();
    l.event(Event::Player(Box::new(report)));
    l.shape();
    let length = l.app().player.duration_ms;
    for (place, name) in [(8, "Intro"), (45, "Solo"), (95, "")] {
        let mark = Change::Mark { song: song.clone(), at_ms: length * place / 100, name: Some(name.into()) };
        l.act(Action::Set(Setting::BuiltIn(mark)));
    }
    l.act(Action::BuiltIn(Intent::Loop(LoopIntent::From(length * 25 / 100))));
    l.act(Action::BuiltIn(Intent::Loop(LoopIntent::To(length * 60 / 100))));
    l.wait(900);
    l
}

#[test]
fn nothing_in_the_player_is_cut_or_lies_over_something_else() {
    let out = std::env::var_os("GRAVIFY_LAB_OUT").map(std::path::PathBuf::from);
    let mut wrong = Vec::new();
    for theme in ["gravify", "original"] {
        for (width, right) in [
            (1100, None),
            (1100, Some(RightPanel::Queue)),
            (1440, None),
            (1440, Some(RightPanel::Queue)),
            (2000, Some(RightPanel::NowPlaying)),
            (2560, Some(RightPanel::Queue)),
        ] {
            let mut l = all_on(width, theme, right);
            let name = format!("{theme}-{width}{}", if right.is_some() { "-panel" } else { "" });
            if let Some(out) = &out {
                std::fs::create_dir_all(out).unwrap();
                std::fs::write(out.join(format!("{name}.png")), l.png().unwrap()).unwrap();
            }
            let all = l.outcome().elements;
            let row = [
                "jump-to-song",
                "sleep-timer",
                "loop-part",
                "song-marks",
                "lyrics-button",
                "control-button-queue",
                "connect-device-button",
                "volume-bar",
                "volume-number",
                "fullscreen-mode-button",
            ];
            let mut last = all.iter().find(|e| e.name == "playback-duration").map_or(0., |e| e.rect[0] + e.rect[2]);
            for part in row {
                let Some(e) = all.iter().find(|e| e.name == part) else {
                    // A narrow bar without columns leaves them out.
                    if theme == "gravify" || width > 1100 {
                        wrong.push(format!("{name}: {part} is missing"));
                    }
                    continue;
                };
                let [x, _, w, _] = e.rect;
                if x < last - 0.5 || x + w > width as f32 || e.visible[2] < w - 0.5 {
                    wrong.push(format!("{name}: {part} at {x} to {} after {last}", x + w));
                }
                last = x + w;
            }
            let volume = all.iter().find(|e| e.name == "volume-bar").map_or(0., |e| e.rect[2]);
            if volume < 70. && (theme == "gravify" || width > 1440) {
                wrong.push(format!("{name}: the volume is only {volume} wide"));
            }
            // A mark in the part that was played is told apart from it: beside it the line is dark.
            let first = all.iter().find(|e| e.name.starts_with("song-mark:")).unwrap().rect;
            let pixels = l.pixels();
            let light = |x: f32| {
                let at = ((first[1] + first[3] / 2.) as usize * width as usize + x as usize) * 4;
                pixels[at..at + 3].iter().map(|c| u32::from(*c)).sum::<u32>() / 3
            };
            let (on, beside) = (light(first[0] + 1.5), light(first[0] - 1.));
            if on < 200 || beside > 120 {
                wrong.push(format!("{name}: a mark is {on} light and what is beside it {beside}"));
            }
            for part in ["song-mark:", "loop-from", "loop-to", "loop-line"] {
                if !all.iter().any(|e| e.name.starts_with(part)) {
                    wrong.push(format!("{name}: {part} is missing"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The long form of key and tempo stayed while every other button was gone. It gets short first, then one button after
/// the other goes, and what has no room is in the menu of the song, on the line or under the pointer.
#[test]
fn a_narrow_player_gives_way_in_one_order_and_keeps_a_way_to_everything() {
    const ORDER: [&str; 5] = ["jump-to-song", "sleep-timer", "loop-part", "song-marks", "volume-number"];
    let mut counts = Vec::new();
    for width in [800, 950, 1100, 1200, 1300, 1440] {
        let mut l = all_on(width, "original", None);
        let timer = TimerOptions { duration: true, end: true, ..Default::default() };
        l.event(Event::TimerOptions(Some(timer)));
        l.wait(50);
        let find = |l: &Lab, name: &str| l.outcome().elements.into_iter().find(|e| e.name == name).map(|e| e.rect);
        let shown = ORDER.map(|name| find(&l, name).is_some());
        let count = shown.iter().take_while(|s| **s).count();
        assert_eq!(shown.iter().filter(|s| **s).count(), count, "{width}: {shown:?}");
        let key = find(&l, "key-tempo-button").map(|r| r[2]);
        assert!(key.is_none_or(|w| w <= 28. || count == ORDER.len()), "{width}: {key:?} while only {count} are there");
        counts.push(count);

        let name = |name: &str| Target::Name(name.into());
        let menu = |l: &mut Lab, at: &str| -> Vec<String> {
            l.step(&Step::RightClick(name(at))).unwrap();
            l.wait(200);
            let all = l.outcome().elements.into_iter().filter_map(|e| Some(e.name.strip_prefix("menu-item: ")?.into()));
            let all = all.collect();
            l.step(&Step::Key("Escape".into())).unwrap();
            l.wait(200);
            all
        };
        let song = menu(&mut l, "context-item-link");
        for entry in ["Go to the playing song", "Sleep timer", "Key & tempo"] {
            assert!(song.iter().any(|e| e == entry), "{width}: {entry} in {song:?}");
        }
        let line = menu(&mut l, "playback-progressbar");
        for entry in ["Repeat from ", "Repeat up to ", "Mark "] {
            assert!(line.iter().any(|e| e.starts_with(entry)), "{width}: {entry} in {line:?}");
        }
        if count < ORDER.len() {
            l.step(&Step::Hover(name("volume-slider"))).unwrap();
            l.wait(1200);
            assert!(find(&l, "hover-or-focus-tooltip").is_some(), "{width}: nothing says the volume");
        }
    }
    assert!(counts.is_sorted() && counts[2] >= 2 && counts[5] == ORDER.len(), "{counts:?}");
}
