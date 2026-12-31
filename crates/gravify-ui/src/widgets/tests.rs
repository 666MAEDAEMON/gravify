use super::popup::select_choices;
use super::*;
use crate::{pictures::Pictures, Local, View};
use gravify_model::{EntityCard, Image, ImageSet, Uri, UriKind};
use gravify_state::{App, SavedPanels};
use rust_glass::{
    input::{Event, Key},
    prelude::*,
};

pub(crate) fn frame<R>(
    ctx: &mut Context,
    time: f64,
    events: &[Event],
    draw: impl FnOnce(&mut Ui, &mut View) -> R,
) -> R {
    let app = App::new(1440, &SavedPanels::default());
    let mut local = Local::default();
    let mut pictures = Pictures::default();
    let mut v = View {
        app: &app,
        local: &mut local,
        pictures: &mut pictures,
        window: vec![],
        actions: vec![],
        marks: Some(vec![]),
        scroll: Default::default(),
        arriving: 1.,
        narrow: false,
    };
    ctx.begin_frame(vec2(568., 600.), 1., time, events);
    let id = Id::new("sample");
    let layer = ctx.layer(id, Order::Content);
    let area = ctx.screen;
    let result = draw(&mut Ui::new(ctx, layer, id, area), &mut v);
    ctx.end_frame();
    result
}

#[test]
fn grid_wraps_long_names_and_reads_only_the_rows_close_to_the_view() {
    let mut ctx = Context::new();
    let long = EntityCard {
        title: "A deliberately long title that wraps twice and ends with العربية".into(),
        uri: Uri::album("a"),
        ..Default::default()
    };
    let short = EntityCard { title: "Short".into(), uri: Uri::album("b"), ..Default::default() };
    frame(&mut ctx, 0., &[], |ui, v| {
        let side = crate::theme::space::content(ui.available_width()) - 12.;
        let seen = grid_with(ui, v, 10000, side, 24., |i| {
            assert!(i < 18, "covers are looked up for a little more than one view ahead");
            Some(if i == 1 { &long } else { &short })
        });
        assert_eq!(seen, 0..9, "only what is in the view asks for its page");
        let marks = v.marks.as_ref().unwrap();
        let boxes: Vec<_> = marks.iter().filter(|m| m.name == "card").map(|m| m.rect).collect();
        assert_eq!(boxes[0].height(), boxes[2].height());
        assert!((boxes[0].height() - boxes[3].height() - 22.).abs() < 0.1);
        assert!((boxes[3].min.y - boxes[0].max.y - 24.).abs() < 0.01, "a gap between the rows of a finite grid");
    });
}

/// The artist of a song that lies on this PC has no page: no hand, no line below, no click, no menu.
#[test]
fn a_name_without_an_address_is_no_link() {
    let mut ctx = Context::new();
    let mut hovered = |to: &Uri| {
        let (inside, mut acted) = (vec2(5., 5.), false);
        let steps = [&[Event::PointerMoved(inside)][..], &[], &[Event::PointerDown], &[Event::PointerUp], &[]];
        for (n, events) in steps.iter().enumerate() {
            let size = frame(&mut ctx, n as f64, events, |ui, v| {
                let size = link(
                    ui,
                    v,
                    "name",
                    Vec2::ZERO,
                    "Fern",
                    crate::theme::Text::Small,
                    crate::theme::DARK.text,
                    90.,
                    to,
                );
                acted |= !v.actions.is_empty();
                size
            });
            assert!(size.x > 0., "it is still written");
        }
        acted
    };
    assert!(hovered(&Uri::artist("a")));
    assert!(!hovered(&Uri::default()));
}

#[test]
fn date_and_length_of_an_episode_are_light_and_close_to_their_dot() {
    use crate::theme::Text;
    let mut ctx = Context::new();
    let e = gravify_model::Episode {
        release_date: Some("2001-05-25T08:00:00Z".into()),
        duration_ms: 86 * 60_000,
        ..Default::default()
    };
    frame(&mut ctx, 0., &[], |ui, v| {
        let row = EpisodeRow {
            uri: &e.uri,
            title: "Title",
            show: "Show",
            images: &e.images,
            episode: Some(&e),
            duration_ms: e.duration_ms,
            query: "",
            active: false,
            playing: false,
            playable: true,
        };
        episode_row(ui, v, Id::new("row"), rect(0., 0., 560., 224.), true, &row);
        let place = |name: &str| v.marks.as_ref().unwrap().iter().find(|m| m.name == name).unwrap().rect;
        let (date, length) = (place("episode-date"), place("episode-length"));
        assert_eq!(length.width(), v.text(ui, "1 hr 26 min", Text::Small).size.x);
        let dot = v.text(ui, "•", Text::Small).size.x;
        assert!((length.min.x - date.max.x - dot - 8.).abs() < 0.01);
    });
}

#[test]
fn selector_arrows_preview_and_enter_commits() {
    let mut ctx = Context::new();
    let mut at = 0.;
    let mut step = |events: &[Event]| {
        at += 0.05;
        frame(&mut ctx, at, events, |ui, v| {
            select(ui, v, "choice", rect(8., 8., 200., 32.), "Choice", &["One", "Two"], 0)
        })
    };
    step(&[]);
    step(&[Event::PointerMoved(vec2(48., 20.))]);
    step(&[Event::PointerDown]);
    assert_eq!(step(&[Event::PointerUp]), None);
    assert_eq!(step(&[Event::Key(Key::Down)]), None);
    assert_eq!(step(&[Event::Key(Key::Enter)]), Some(1));
    step(&[Event::PointerDown]);
    step(&[Event::PointerUp]);
    step(&[Event::PointerMoved(vec2(50., 100.))]);
    step(&[Event::PointerDown]);
    assert_eq!(step(&[Event::PointerUp]), Some(1));
}

#[test]
fn the_keys_keep_the_chosen_row_of_a_tall_list_with_explanations_in_view() {
    let mut ctx = Context::new();
    let names: Vec<String> = (0..30).map(|i| format!("Choice {i}")).collect();
    let long = "What this choice does, in so many words that they need a second line below the first one";
    let mut at = 0.;
    let mut step = |events: &[Event]| {
        at += 0.05;
        frame(&mut ctx, at, events, |ui, v| {
            let option = |i: usize| Choice {
                label: &names[i],
                note: Some(if i.is_multiple_of(3) { "Short" } else { long }),
                checked: i == 21,
                ..Default::default()
            };
            select_choices(ui, v, "choice", rect(8., 8., 200., 32.), "Choice", 21, (names.len(), option));
            let marks = v.marks.as_ref().unwrap();
            let rows = marks.iter().filter_map(|m| Some((m.name.strip_prefix("menu-item: ")?.to_owned(), m.rect)));
            rows.collect::<Vec<_>>()
        })
    };
    step(&[]);
    step(&[Event::Key(Key::Tab)]);
    step(&[Event::Key(Key::Down)]);
    let mut seen = |key: Option<Key>, chosen: usize| {
        let mut rows = step(&key.map(Event::Key).into_iter().collect::<Vec<_>>());
        if key.is_none() {
            rows = step(&[]);
        }
        let row = rows.iter().find(|(name, _)| *name == names[chosen]).unwrap().1;
        assert!(row.min.y >= 20. && row.max.y <= 580., "{chosen}: {row:?}");
    };
    seen(None, 21);
    for (key, chosen) in [(Key::Down, 22), (Key::Down, 23), (Key::Up, 22)] {
        seen(Some(key), chosen);
    }
    for chosen in 23..30 {
        seen(Some(Key::Down), chosen);
    }
    seen(Some(Key::Down), 0);
    seen(Some(Key::Up), 29);
    // A click opens it right under the pointer. That is no choice of the row that happens to be there.
    step(&[Event::Key(Key::Escape)]);
    step(&[Event::PointerMoved(vec2(48., 20.))]);
    step(&[Event::PointerDown]);
    step(&[Event::PointerUp]);
    let rows = step(&[]);
    let row = rows.iter().find(|(name, _)| *name == names[21]).unwrap().1;
    assert!(row.min.y >= 20. && row.max.y <= 580., "{row:?}");
}

#[test]
fn only_liked_songs_have_the_heart_and_your_episodes_the_bookmark() {
    let uri = |text: &str| Uri::parse(text).unwrap();
    for (uri, cover) in [
        (Uri::liked_songs(), Some("liked-songs-cover")),
        (uri("spotify:user:someone:collection"), Some("liked-songs-cover")),
        (uri("spotify:collection:your-episodes"), Some("your-episodes-cover")),
        (uri("spotify:user:someone:collection:your-episodes"), Some("your-episodes-cover")),
        (uri("spotify:collection:local-files"), None),
    ] {
        let mut ctx = Context::new();
        frame(&mut ctx, 0., &[], |ui, v| {
            v.marks = Some(vec![]);
            let blank = Blank::of(&uri, uri.kind());
            picture(ui, v, rect(8., 8., 48., 48.), &ImageSet::default(), blank, Shape::Square(4.));
            let marks: Vec<_> = v.marks.iter().flatten().map(|m| m.name.to_string()).collect();
            assert_eq!(marks, cover.into_iter().map(str::to_owned).collect::<Vec<_>>(), "{uri}");
        });
    }
}

#[test]
fn cover_groups_only_request_visible_tiles() {
    let mut ctx = Context::new();
    frame(&mut ctx, 0., &[], |ui, v| {
        let covers: Vec<_> =
            (0..5).map(|i| ImageSet::from_vec(vec![Image::new(format!("sample-{i}"), None, None)])).collect();
        let mask = ui.mask;
        mosaic(ui, v, rect(1., 1., 64., 64.), &covers, 6.);
        assert_eq!(ui.mask, mask);
        assert_eq!(v.pictures.end(ui.ctx).len(), 4);
        stacked(ui, v, rect(80., 1., 104., 40.), &covers, UriKind::Artist, Shape::Round, 8.);
        let requests = v.pictures.end(ui.ctx);
        assert_eq!(requests.len(), 3);
        assert!(requests.iter().all(|r| r.px == (40, 40)));
        mosaic(ui, v, rect(1000., 1., 96., 96.), &covers, 6.);
        assert!(v.pictures.end(ui.ctx).is_empty());
    });
}

#[test]
fn scrollbar_has_an_eight_pixel_handle_and_drags_to_the_end() {
    let mut ctx = Context::new();
    let mut offset = 0.;
    let mut at = 0.;
    let mut step = |events: &[Event]| {
        at += 0.05;
        frame(&mut ctx, at, events, |ui, _| {
            scrollbar(ui, Id::new("s"), rect(0., 0., 200., 200.), 10000., &mut offset).0.rect
        })
    };
    assert_eq!(step(&[]), rect(192., 0., 8., 30.));
    step(&[Event::PointerMoved(vec2(196., 12.))]);
    step(&[Event::PointerDown]);
    step(&[Event::PointerMoved(vec2(196., 300.))]);
    step(&[Event::PointerUp]);
    assert_eq!(offset, 9800.);
}

#[test]
fn reduced_motion_keeps_waiting_views_and_playing_icons_still() {
    let mut ctx = Context::new();
    ctx.theme.reduce_motion = true;
    for i in 0..3 {
        frame(&mut ctx, i as f64, &[], |ui, v| {
            loading(ui, v);
            skeleton(ui, rect(0., 0., 48., 48.), 4.);
            equalizer(ui, rect(0., 0., 14., 14.));
        });
    }
    assert!(!ctx.wants_repaint());
    // Only the words for a slow server are still to come, and they come once.
    assert_eq!(ctx.repaint_deadline(), Some(crate::motion::SLOW));
}

#[test]
fn the_playing_bars_move_as_slowly_as_the_official_ones() {
    // Every bar falls once and rises once in its round of 30 steps of 30 ms.
    assert_eq!(crate::motion::EQUALIZER_MS, 30);
    for bar in 0..4 {
        let at = |step| (picture::bar_height(bar, step) * 24.).round() as i32;
        let round: Vec<_> = (0..30).map(at).collect();
        assert_eq!((round.iter().max(), round.iter().min()), (Some(&24), Some(&3)), "bar {bar}");
        assert!((0..30).all(|step| (at(step + 1) - at(step)).abs() <= 5 && at(step + 30) == at(step)));
        let lows = (0..30).filter(|&step| at(step) == 3 && at(step + 29) > 3).count();
        assert_eq!(lows, 1, "bar {bar} goes down once in 900 ms");
    }
    // The first frame, as in the official picture.
    assert_eq!([0, 1, 2, 3].map(|bar| (picture::bar_height(bar, 0) * 24.).round()), [14., 24., 13., 20.]);
}

#[test]
fn the_playing_bars_ask_for_a_frame_only_when_one_of_them_changes() {
    let bars = |ui: &mut Ui, _: &mut View| equalizer(ui, rect(0., 0., 14., 14.));
    let mut ctx = Context::new();
    let mut step = 0;
    let mut frames = 0;
    // One round takes 900 ms.
    while step < 30 {
        frame(&mut ctx, step as f64 * 0.03 + 0.001, &[], bars);
        assert!(!ctx.wants_repaint());
        let next = (ctx.repaint_deadline().unwrap() / 0.03).round() as u64;
        let heights = |n| [0, 1, 2, 3].map(|bar| (picture::bar_height(bar, n) * 14.).round());
        assert!((step + 1..next).all(|n| heights(n) == heights(step)));
        assert_ne!(heights(next), heights(step));
        step = next;
        frames += 1;
    }
    assert!(frames <= 30);
    let still = |events: &[Event], draw: &mut dyn FnMut(&mut Ui)| {
        let mut ctx = Context::new();
        frame(&mut ctx, 0., events, |ui, _| draw(ui));
        ctx.repaint_deadline()
    };
    assert_eq!(still(&[Event::Focus(false)], &mut |ui| equalizer(ui, rect(0., 0., 14., 14.))), None);
    assert_eq!(still(&[], &mut |ui| equalizer(ui, rect(0., 700., 14., 14.))), None);
}

/// A song plays here.
fn playing_app() -> App {
    let mut app = App::new(1440, &SavedPanels::default());
    app.handle(gravify_state::Event::SignedIn, 0.);
    let song = gravify_model::Track { uri: Uri::track("a"), duration_ms: 60_000, ..Default::default() };
    let playing = gravify_state::player::Playing {
        uid: "1".into(),
        item: gravify_model::PlaylistItemContent::Track(Box::new(song)),
        kind: gravify_state::PlayingKind::Audio,
    };
    let report = gravify_state::Report {
        playing: Some(playing.into()),
        is_playing: true,
        duration_ms: 60_000,
        ..Default::default()
    };
    app.handle(gravify_state::Event::Player(Box::new(report)), 0.);
    app
}

/// Two nods in a second, or silence.
fn heard(now: f64, beat: bool) -> gravify_beat::Heard {
    let plan = if beat { gravify_beat::Plan::steady(0., 0.5, 1.) } else { Default::default() };
    gravify_beat::Heard { song: 1, place: now, speed: 1., plan }
}

#[test]
fn grave_nods_on_the_beat_and_asks_for_a_frame_only_when_he_moves() {
    crate::theme::put_on("gravify");
    let app = playing_app();
    let here = rect(0., 0., 24., 24.);
    let mut ctx = Context::new();
    let mut groove = Groove::default();
    let (mut now, mut seen) = (0.001, vec![]);
    while now < 6. {
        frame(&mut ctx, now, &[], |ui, _| {
            groove.begin(ui.ctx, &app, Some(&heard(now, true)));
            picture::nod(ui, &groove, here);
        });
        assert!(groove.wants(&app).is_some());
        assert!(!ctx.wants_repaint());
        seen.push((now, groove.small(&mut ctx)));
        now = ctx.repaint_deadline().unwrap() + 1e-6;
    }
    let later: Vec<_> = seen.iter().copied().filter(|s| s.0 > 3.).collect();
    let low = |w: &[(f64, usize)]| w[1].1 < w[0].1 && w[1].1 <= w[2].1;
    let nods: Vec<f64> = later.windows(3).filter(|w| low(w) && w[1].1 < 5).map(|w| w[1].0).collect();
    assert_eq!(nods.len(), 5, "{nods:?}");
    assert!(nods.iter().all(|t| (t * 2. - (t * 2.).round()).abs() < 0.04), "{nods:?}");
    let changes = later.windows(2).filter(|w| w[0].1 != w[1].1).count();
    assert!(changes + 8 >= later.len() - 1, "{changes} of {} frames show something new", later.len());
    assert!(later.windows(2).all(|w| w[0].1.abs_diff(w[1].1) <= 3), "he never jumps");

    let first = |events: &[Event], reduced, covered, area: Rect, beat| {
        let (mut ctx, mut groove) = (Context::new(), Groove::default());
        (ctx.theme.reduce_motion, ctx.covered) = (reduced, covered);
        frame(&mut ctx, 0., events, |ui, _| {
            groove.begin(ui.ctx, &app, Some(&heard(0., beat)));
            picture::nod(ui, &groove, area);
        });
        assert!(!ctx.wants_repaint());
        (ctx.repaint_deadline(), groove.wants(&app).is_some())
    };
    let away = rect(0., 700., 24., 24.);
    for beat in [false, true] {
        // The beat is looked for all the time, so that he is on it when somebody looks. Only less motion ends that.
        assert_eq!(first(&[], true, false, here, beat), (None, false));
        assert_eq!(first(&[], false, true, here, beat), (None, true), "in a window that others cover");
        assert_eq!(first(&[], false, false, away, beat), (None, true));
        assert!(first(&[], false, false, here, beat).0.is_some());
        let beside = first(&[Event::Focus(false)], false, false, here, beat).0.unwrap();
        assert!(beside >= 1. / 31., "no more than 30 frames a second beside another window: {beside}");
    }
    crate::theme::put_on("original");
    let mut groove = Groove::default();
    frame(&mut Context::new(), 0., &[], |ui, _| groove.begin(ui.ctx, &app, None));
    assert_eq!(groove.wants(&app), None, "he is not in this theme");
}

#[test]
fn on_another_device_he_nods_with_the_tempo_that_is_known_or_calmly() {
    use gravify_state::{Answer, Event, Query};
    let mut app = playing_app();
    let device = gravify_state::Device { name: "Kitchen".into(), active: true, ..Default::default() };
    app.handle(Event::Devices([device].into()), 0.);
    let nods = |app: &App| {
        let (mut ctx, mut groove) = (Context::new(), Groove::default());
        let mut seen = vec![];
        for i in 0..600 {
            let now = f64::from(i) / 60.;
            frame(&mut ctx, now, &[], |ui, _| {
                // The player here is silent, whatever it says.
                groove.begin(ui.ctx, app, Some(&heard(now, true)));
                seen.push((now, groove.small(ui.ctx)));
            });
        }
        seen.windows(2).filter(|w| w[0].1 >= 12 && w[1].1 < 12).map(|w| w[1].0).filter(|t| *t > 1.).collect::<Vec<_>>()
    };
    let apart = |nods: Vec<f64>| (nods[nods.len() - 1] - nods[0]) / (nods.len() - 1) as f64;
    assert!((apart(nods(&app)) - crate::motion::grave::CALM).abs() < 0.01);
    let ask = Query::TrackAudio([Uri::track("a")].into());
    let known = gravify_model::TrackAudioInfo { bpm: Some(150.), ..Default::default() };
    app.act(gravify_state::Action::Want(ask.clone()), 0.);
    app.handle(Event::Answer(ask, Ok(Answer::TrackAudio(vec![(Uri::track("a"), known)]))), 0.);
    assert!((apart(nods(&app)) - 0.8).abs() < 0.01, "every second beat of a fast song");
}

#[test]
fn he_rises_out_of_his_lines_and_ends_as_the_icon() {
    let end = crate::motion::RISE_SECONDS;
    let high = |part: f64| logo::rise(end * part).0;
    assert_eq!(high(0.), 0.);
    assert!((high(1.) - 1.).abs() < 0.001);
    let all: Vec<f32> = (0..=100).map(|i| high(f64::from(i) / 100.)).collect();
    let top = all.iter().copied().fold(0., f32::max);
    assert!(top > 1.02 && top < 1.1, "a little too far: {top}");
    assert!(all.windows(2).all(|w| (w[1] - w[0]).abs() < 0.1), "without a jump");
    assert_eq!(logo::rise(0.).1, Grave::Shut);
    assert_eq!(logo::rise(end).1, Grave::Winks);
}

#[test]
fn the_eyes_close_in_turn_and_rest_in_between() {
    use crate::motion::BLINK_SECONDS;
    assert!(grave::blink(0.05).0 != 0, "at once, so that nobody takes them for the bars of pause");
    let all: Vec<_> = (0..96).map(|i| grave::blink(f64::from(i) * BLINK_SECONDS / 96.)).collect();
    let most = grave::BLINK as i32;
    assert_eq!((all.iter().map(|b| b.0).max(), all.iter().map(|b| b.0).min()), (Some(most), Some(-most)));
    let rests: Vec<f64> = all.iter().filter_map(|b| b.1).collect();
    assert!(rests.len() > 20 && rests.iter().all(|r| *r > 0. && *r < 0.2));
    assert!(all.iter().filter(|b| b.1.is_some()).all(|b| b.0 == 0));
}

#[test]
fn failures_offer_the_right_recovery_and_loading_honors_the_motion_setting() {
    use gravify_state::{Failure, Query};
    let mut ctx = Context::new();
    ctx.theme.reduce_motion = true;
    frame(&mut ctx, 0., &[], |ui, v| {
        feedback::waiting(ui, v, &Query::Home(None));
        let marks = v.marks.as_mut().unwrap();
        assert!(marks.iter().any(|m| m.name == "home-page-skeleton"));
        marks.clear();
        failed(ui, v, &Failure::NotFound);
        assert!(!v.marks.as_ref().unwrap().iter().any(|m| m.name == "Reload"));
        assert_eq!(v.marks.as_ref().unwrap().iter().filter(|m| m.name == "grave").count(), 1);
        failed(ui, v, &Failure::Other);
        assert!(v.marks.as_ref().unwrap().iter().any(|m| m.name == "Reload"));
    });
}

#[test]
fn grain_is_desaturated_and_bounded_after_compositing() {
    let grain = crate::theme::grain();
    assert_eq!(grain.len(), 300 * 300 * 4);
    let (pixels, _) = grain.as_chunks::<4>();
    assert!(pixels.iter().all(|&[r, g, b, a]| r == g && g == b && a == 8 && r.abs_diff(156) <= 36));
    let mean = pixels.iter().map(|p| p[0] as f32).sum::<f32>() / pixels.len() as f32;
    assert!((mean - 157.).abs() < 3., "{mean}");
}

#[test]
fn an_elided_artist_ends_the_byline_even_with_a_wide_removed_glyph() {
    use crate::theme::{Text, DARK};
    let mut ctx = Context::new();
    frame(&mut ctx, 0., &[], |ui, v| {
        for style in [Text::Small, Text::SmallBold, Text::Marginal] {
            let dots = v.text(ui, "…", style).size.x;
            let first = v.text(ui, "Ty", style).size.x;
            let gap = v.text(ui, ", ", style).size.x;
            let start = vec2(10., 0.);
            for (name, width) in [("TyWWWWWW", first + dots + 2.), ("Ty", first + gap + dots - 1.)] {
                let mut line = Byline::new(start, width, style, DARK.subdued);
                let (_, text) = line.next(ui, v, name, Some("More")).unwrap();
                assert!(text.size.x <= width && line.clipped);
                let end = line.at;
                assert!(line.next(ui, v, "More", None).is_none());
                assert_eq!(line.at, end);
            }
            let mut line = Byline::new(start, 400., style, DARK.subdued);
            line.next(ui, v, "Ty", Some("More")).unwrap();
            let (at, _) = line.next(ui, v, "More", None).unwrap();
            assert!((at.x - start.x - first - gap).abs() < 0.01);
            assert!(!line.clipped);
            let short = v.text(ui, "I", style).size.x;
            let mut line = Byline::new(start, first + gap + short + 0.1, style, DARK.subdued);
            line.next(ui, v, "Ty", Some("I")).unwrap();
            assert!(line.next(ui, v, "I", None).is_some() && !line.clipped);
        }
    });
}

#[test]
fn tab_skips_disabled_controls_and_activation_stays_with_one_control() {
    let mut ctx = Context::new();
    let mut time = 0.;
    let mut step = |events: &[Event]| {
        time += 0.06;
        frame(&mut ctx, time, events, |ui, v| {
            let button = button(ui, v, "action", vec2(10., 10.), "Open", Fill::White, Size::Small);
            let disabled =
                icon_button(ui, v, "disabled", vec2(200., 24.), crate::Icon::Close, 16., false, false, "Close");
            assert!(!disabled.clicked && !disabled.focused);
            let chip = chip(ui, v, "chip", vec2(10., 64.), "Albums", false);
            let toggle = toggle(ui, v, "switch", vec2(48., 128.), false);
            let checkbox = checkbox(ui, v, "check", vec2(40., 164.), Some(false));
            let play = play_button(ui, v, "play", vec2(40., 220.), 48., false);
            [button.clicked, chip.clicked, toggle, checkbox, play.clicked]
        })
    };
    step(&[]);
    for i in 0..5 {
        assert_eq!(step(&[Event::Key(Key::Tab)]), [false; 5]);
        for key in [Key::Space, Key::Enter] {
            assert_eq!(step(&[Event::Key(key)]), std::array::from_fn(|n| n == i));
        }
    }
    step(&[Event::Key(Key::Tab)]);
    assert_eq!(step(&[Event::Key(Key::Enter)]), [true, false, false, false, false]);
}

#[test]
fn slider_distinguishes_hover_drag_keyboard_and_disabled() {
    let mut ctx = Context::new();
    let mut time = 0.;
    let mut step = |enabled, events: &[Event]| {
        time += 0.05;
        frame(&mut ctx, time, events, |ui, v| {
            let slider = super::Slider { label: "Level", value: 5., max: 10., step: 1., enabled, highlight: false };
            let slide = slider.draw(ui, v, Id::new("level"), rect(10., 12., 100., 20.));
            let marked = |s: &str| v.marks.as_ref().unwrap().iter().any(|m| m.name == s);
            (slide.preview, slide.keyboard, marked("progress-bar-knob"), marked("slider-focus"))
        })
    };
    assert_eq!(step(true, &[]), (None, None, false, false));
    assert_eq!(step(true, &[Event::PointerMoved(vec2(35., 22.))]), (None, None, true, false));
    assert_eq!(step(true, &[Event::PointerDown]).0, Some(2.5));
    assert_eq!(step(true, &[Event::PointerMoved(vec2(130., 22.))]).0, Some(10.));
    assert_eq!(step(true, &[Event::PointerUp]).0, Some(10.));
    step(true, &[Event::Key(Key::Tab)]);
    for (key, want) in [(Key::Home, 0.), (Key::Left, 4.), (Key::Right, 6.), (Key::End, 10.)] {
        assert_eq!(step(true, &[Event::Key(key)]), (None, Some(want), true, true));
    }
    assert_eq!(step(false, &[Event::Key(Key::Right)]), (None, None, false, false));
}

#[test]
fn a_closed_selector_opens_from_the_keyboard_and_escape_keeps_the_value() {
    let mut ctx = Context::new();
    let mut time = 0.;
    let mut step = |events: &[Event]| {
        time += 0.05;
        frame(&mut ctx, time, events, |ui, v| {
            let choice = select(ui, v, "choices", rect(8., 8., 200., 32.), "Choice", &["One", "Two"], 0);
            (choice, v.marks.as_ref().unwrap().iter().any(|m| m.name == "menu-item: Two"))
        })
    };
    step(&[]);
    step(&[Event::Key(Key::Tab)]);
    assert_eq!(step(&[Event::Key(Key::Down)]), (None, true));
    step(&[Event::Key(Key::Down)]);
    assert_eq!(step(&[Event::Key(Key::Escape)]), (None, false));
    step(&[Event::Key(Key::Space)]);
    step(&[Event::Key(Key::Down)]);
    assert_eq!(step(&[Event::Key(Key::Space)]).0, Some(1));
}

#[test]
fn disabled_card_never_reveals_a_play_target_or_keyboard_tooltip() {
    let mut ctx = Context::new();
    let item = EntityCard {
        title: "A long title to force clipping for a keyboard tooltip".into(),
        uri: Uri::album("a"),
        kind: UriKind::Album,
        ..Default::default()
    };
    let mut step = |time, enabled, events: &[Event]| {
        frame(&mut ctx, time, events, |ui, v| {
            ui.add_enabled(enabled, |ui| card(ui, v, rect(0., 0., 180., 258.), &item));
            tooltip::draw(ui.ctx, v);
            let shown = |name: &str| v.marks.as_ref().unwrap().iter().any(|m| m.name == name);
            (shown("play-button"), shown("card-focus"), shown("hover-or-focus-tooltip"))
        })
    };
    step(0., true, &[]);
    step(0.1, true, &[Event::Key(Key::Tab)]);
    assert_eq!(step(0.55, true, &[]), (true, true, true));
    assert_eq!(step(0.65, false, &[Event::PointerMoved(vec2(20., 20.))]), (false, false, false));
    assert_eq!(step(0.95, false, &[]), (false, false, false));
}

#[test]
fn switch_and_button_transitions_follow_the_control_timing_and_reduced_motion() {
    use crate::motion::{self, Curve};
    let mut ctx = Context::new();
    let switch = Id::new("switch");
    let hover = Id::new("hover");
    let mut sample = |time, reduced, pressed| {
        ctx.theme.reduce_motion = reduced;
        frame(&mut ctx, time, &[], |ui, _| {
            (
                motion::fade(ui.ctx, hover, pressed, motion::CONTROL_MS, Curve::PRODUCTIVE),
                motion::fade(ui.ctx, switch, pressed, motion::TOGGLE_MS, Curve::PRODUCTIVE),
            )
        })
    };
    assert_eq!(sample(0., false, false), (0., 0.));
    assert_eq!(sample(0.1, false, true), (0., 0.));
    let (button, switch) = sample(0.15, false, true);
    assert!((button - 1.).abs() < 0.001 && (switch - Curve::PRODUCTIVE.at(1. / 3.)).abs() < 0.001);
    assert_eq!(sample(0.25, false, true), (1., 1.));
    assert_eq!(sample(0.26, true, false), (0., 0.));
}

#[test]
fn button_and_chip_hit_boxes_stay_fixed_while_hovered_pressed_and_disabled() {
    for chip_case in [false, true] {
        let mut ctx = Context::new();
        let mut step = |time, enabled, events: &[Event]| {
            frame(&mut ctx, time, events, |ui, v| {
                ui.add_enabled(enabled, |ui| {
                    if chip_case {
                        chip(ui, v, "chip", vec2(10., 10.), "Music", false)
                    } else {
                        button(ui, v, "action", vec2(10., 10.), "Open", Fill::White, Size::Small)
                    }
                })
            })
        };
        let area = step(0., true, &[]).rect;
        let hover = step(0.1, true, &[Event::PointerMoved(area.center())]);
        assert!(hover.hovered && !hover.held);
        let held = step(0.2, true, &[Event::PointerDown]);
        assert!(held.held && !held.clicked);
        assert_eq!(area, held.rect);
        assert!(step(0.3, true, &[Event::PointerUp]).clicked);
        assert!(!step(0.4, false, &[Event::PointerDown]).held);
        let disabled = step(0.5, false, &[Event::PointerUp]);
        assert!(!disabled.clicked && !disabled.focused && !disabled.hovered);
    }
}

/// The editor of the toolkit draws a glass pill of its own. Only `widgets::field` and the plain code of the embed
/// dialog may use it.
#[test]
fn no_page_or_dialog_draws_the_field_of_the_toolkit() {
    fn look(folder: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                look(&path, found);
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let raw = text.lines().filter(|l| l.contains(concat!("TextEdit::", "new(")) && !l.contains(".plain()"));
            found.extend(raw.map(|l| format!("{}: {}", path.display(), l.trim())));
            let ready = [concat!(".text_", "edit("), concat!(".search_", "field(")];
            found.extend(ready.iter().filter(|r| text.contains(**r)).map(|r| format!("{}: {r}", path.display())));
        }
    }
    let mut found = Vec::new();
    look(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut found);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_link_to_all_of_it_tells_a_screen_reader_what_it_says() {
    use crate::theme::Text;
    let mut ctx = Context::new();
    ctx.set_accessibility(true);
    frame(&mut ctx, 0., &[], |ui, v| {
        for (i, label) in ["Show all", "See discography"].into_iter().enumerate() {
            let text = v.text(ui, label, Text::SmallBold);
            let place = Rect::from_min_size(vec2(20., 40. * (i + 1) as f32), text.size);
            show_all(ui, v, Id::new(label), place, label, &text);
        }
    });
    let nodes = ctx.access_nodes().iter().filter(|n| n.role == rust_glass::accessibility::Role::Link);
    assert_eq!(nodes.map(|n| n.label.as_str()).collect::<Vec<_>>(), ["Show all", "See discography"]);
}
