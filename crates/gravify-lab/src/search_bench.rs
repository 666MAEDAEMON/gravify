//! Measure the headless UI loop with the simulated network and image workers outside the frame.
use super::*;
use gravify_model::SearchTab;

fn percentiles(mut samples: Vec<f32>) -> [f32; 3] {
    samples.sort_by(f32::total_cmp);
    [50, 95, 99].map(|p| samples[(samples.len() * p).div_ceil(100) - 1])
}

#[test]
#[ignore = "run alone with CARGO_PROFILE_TEST_OPT_LEVEL=3 on a quiet machine"]
fn scroll_large_search() {
    for (category, tab) in
        [("tracks", SearchTab::Tracks), ("albums", SearchTab::Albums), ("episodes", SearchTab::Episodes)]
    {
        let mut lab = Lab::new(&Setup {
            page: format!("/search/long/{category}"),
            width: 2560,
            height: 1440,
            ..Setup::default()
        })
        .unwrap();
        lab.screen.ui.marks = None;
        lab.host.set_full_redraw(false);
        let mut ui = vec![];
        let mut cpu = vec![];
        let mut wall = vec![];
        for n in 0..660 {
            // The answers come from other threads in the program and are no part of the frame.
            let (events, pictures) = lab.screen.prepare(lab.host.ctx.time);
            for event in events {
                lab.screen.asked.extend(lab.screen.ui.event(event, lab.host.ctx.time));
            }
            pictures.into_iter().for_each(|picture| lab.screen.ui.picture(picture));
            let start = std::time::Instant::now();
            lab.host.step(
                &mut lab.screen,
                1. / 240.,
                &[Event::PointerMoved(vec2(1350., 740.)), Event::Scroll(vec2(0., -24.))],
            );
            if n >= 60 {
                wall.push(start.elapsed().as_secs_f32() * 1000.);
                ui.push(lab.host.info.ui_ms);
                cpu.push(lab.host.info.ui_ms + lab.host.info.encode_ms);
            }
        }
        let store = lab.app().store.search.view(&("long".into(), tab));
        let results = &store.ready().unwrap().rows;
        assert_eq!(results.len(), 10000);
        let last = results.loaded().map(|(i, _)| i).max().unwrap();
        assert!(last > 60, "scroll did not advance {category} beyond row {last}");
        println!(
            "{category} 600 frames through row {last}, p50/p95/p99 ms UI {:.3?}, UI + encode {:.3?}, full step {:.3?}",
            percentiles(ui),
            percentiles(cpu),
            percentiles(wall)
        );
    }
}
