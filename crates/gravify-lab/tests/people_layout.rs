//! Reference panel widths, with only synthetic data. Set GRAVIFY_PEOPLE_RENDERS to keep the lab output.
use gravify_lab::{Lab, Setup};
use gravify_state::{Action, Location, RightPanel};

#[test]
fn responsive_headers_and_action_rows() {
    let output = std::env::var_os("GRAVIFY_PEOPLE_RENDERS").map(std::path::PathBuf::from);
    for (width, height, scale) in
        [(800, 600, 1.0), (1440, 900, 1.0), (1920, 1080, 1.0), (1440, 900, 1.25), (1440, 900, 1.5)]
    {
        let mut l =
            Lab::new(&Setup { width, height, scale, right: Some(RightPanel::NowPlaying), ..Default::default() })
                .unwrap();
        if width == 800 {
            l.act(Action::DragLeft(72));
        } else if scale == 1.0 {
            l.act(Action::DragLeft(420));
            l.act(Action::DragRight(420));
        }
        for (name, path) in [
            ("own", "/user/mira"),
            ("foreign", "/user/other"),
            ("show", "/show/demo"),
            ("episode", "/episode/demo"),
            ("audiobook", "/show/book"),
        ] {
            l.act(Action::Go(Location::parse(path).unwrap()));
            l.wait(300);
            let outcome = l.outcome();
            if let Some(dir) = &output {
                let base = format!("{name}-{width}x{height}-{}", scale * 100.0);
                std::fs::write(dir.join(format!("{base}.png")), l.png().unwrap()).unwrap();
                std::fs::write(dir.join(format!("{base}.json")), serde_json::to_vec(&outcome).unwrap()).unwrap();
            }
            let rect = |name: &str| outcome.elements.iter().find(|e| e.name == name).unwrap().rect;
            let panel = rect("main-view");
            let header = rect("entity-header");
            let row = rect("action-bar-row");
            assert!((header[2] - panel[2]).abs() <= 1.0);
            assert!(row[0] >= panel[0] && row[0] + row[2] <= panel[0] + panel[2]);
            if scale == 1.0 {
                let (x, w, h) = match width {
                    800 => (88., 416., 186.),
                    1440 => (436., 568., 186.),
                    _ => (436., 1048., 324.),
                };
                assert_eq!(header, [x, 64., w, h], "{path} at {width}");
                assert_eq!(row[3], if width == 1920 { 56. } else { 48. });
            }
        }
    }
}
