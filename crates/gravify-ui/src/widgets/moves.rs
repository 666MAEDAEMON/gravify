//! How Grave moves when something happens: on his buttons, and small beside what plays.

use super::grave::DOZE;
use crate::motion::grave::{self as times, Keys};
use crate::motion::{fade, Curve, WINK_MS};
use gravify_model::Uri;
use gravify_state::{App, Command};
use rust_glass::{Context, Id};
use std::time::Duration;

/// The least seconds from one frame to the next in a window without the focus.
const UNUSED: f64 = 1. / 30.;

/// His face on a button, in the units of its drawing. All zero is him with open eyes, which are the bars of pause.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Pose {
    /// How far his eyes have become the two halves of the triangle.
    pub triangle: f32,
    pub shut: f32,
    /// How far he looks to the right.
    pub look: f32,
    /// In degrees, to the right.
    pub lean: f32,
    pub up: f32,
    /// How flat he is. Below zero he is taller than usual.
    pub squash: f32,
    pub smile: f32,
    /// How far the right eye is closed while the pointer rests on him.
    pub wink: f32,
    /// How far his eyes are below their place in the head, and his lines below theirs, while he nods.
    pub nod: f32,
    pub lines: f32,
}

/// The parts of a pose with a course of their own.
#[derive(Clone, Copy)]
enum Of {
    Triangle,
    Shut,
    Look,
    Lean,
    Up,
    Squash,
    Smile,
}

/// A value on its way through its keys, from where it was when that began.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Course {
    from: f32,
    keys: Keys,
    /// -1 turns left and right around.
    by: f32,
    start: f64,
}

impl Course {
    fn new(from: f32, keys: Keys, by: f32, start: f64) -> Self {
        Self { from, keys, by, start }
    }

    /// Where it is, and whether it still moves.
    fn at(&self, now: f64) -> (f32, bool) {
        let ms = ((now - self.start) * 1000.) as f32;
        let mut before = (0., self.from);
        for &(end, value) in self.keys {
            let key = (end, value * self.by);
            if ms < end {
                let part = ((ms - before.0) / (key.0 - before.0)).clamp(0., 1.);
                return (before.1 + (key.1 - before.1) * part * part * (3. - 2. * part), true);
            }
            before = key;
        }
        (before.1, false)
    }
}

/// What a button knows from its last frame.
#[derive(Clone)]
struct Moves {
    playing: bool,
    frame: u64,
    courses: [Option<Course>; 7],
    skip: f64,
    liked: f64,
    /// When he blinks next.
    blink: Option<f64>,
}

impl Moves {
    fn value(&self, of: Of, now: f64) -> f32 {
        let rest = if matches!(of, Of::Triangle) { f32::from(!self.playing) } else { 0. };
        self.courses[of as usize].map_or(rest, |c| c.at(now).0)
    }

    fn run(&mut self, program: &[(Of, Keys)], by: f32, now: f64) {
        for &(of, keys) in program {
            self.courses[of as usize] = Some(Course::new(self.value(of, now), keys, by, now));
        }
    }
}

const PAUSE: [(Of, Keys); 7] = [
    (Of::Triangle, times::CLOSES),
    (Of::Shut, times::SHUTS),
    (Of::Squash, times::GIVES_WAY),
    (Of::Look, times::LOOKS_BACK),
    (Of::Lean, times::STANDS_UP),
    (Of::Up, times::LANDS),
    (Of::Smile, times::STOPS_SMILING),
];
const PLAY: [(Of, Keys); 5] = [
    (Of::Triangle, times::SPLITS),
    (Of::Shut, times::BLINKS_AWAKE),
    (Of::Squash, times::CROUCHES),
    (Of::Up, times::HOPS),
    (Of::Smile, times::STOPS_SMILING),
];
const SKIP: [(Of, Keys); 2] = [(Of::Look, times::LOOKS), (Of::Lean, times::LEANS)];
const LIKE: [(Of, Keys); 3] = [(Of::Shut, times::BEAMS), (Of::Smile, times::SMILES), (Of::Up, times::BOUNCES)];

/// What happens to the song that plays. The button of the player and the small Grave answer to it.
#[derive(Default)]
pub(crate) struct Cues {
    /// When somebody went on (1) or back (-1), and when the song was saved.
    skip: (f64, f32),
    liked: f64,
    /// When somebody clicked the large one. Nobody else answers to that.
    petted: f64,
    window: usize,
    windows: [Beside; 2],
}

/// The small Grave of a window.
#[derive(Default)]
struct Beside {
    playing: bool,
    seen: bool,
    /// How deep he sleeps.
    doze: Option<Course>,
}

impl Beside {
    fn depth(&self, now: f64) -> f32 {
        self.doze.map_or(f32::from(!self.playing), |c| c.at(now).0)
    }
}

impl Cues {
    /// Once per frame of a window, before anything is drawn.
    pub fn begin(&mut self, ctx: &Context, mini: bool, playing: bool) {
        self.window = usize::from(mini);
        let (now, w) = (ctx.time, &mut self.windows[usize::from(mini)]);
        let moves = seen(ctx);
        if w.playing != playing {
            let keys = if playing { times::WAKES } else { times::DOZES };
            w.doze = (moves && w.seen).then(|| Course::new(w.depth(now), keys, 1., now));
            w.playing = playing;
        }
        if !moves || w.doze.is_some_and(|c| !c.at(now).1) {
            w.doze = None;
        }
        w.seen = moves;
    }

    pub fn act(&mut self, command: &Command, now: f64) {
        match command {
            Command::Next => self.skip = (now, 1.),
            Command::Previous => self.skip = (now, -1.),
            _ => {}
        }
    }

    /// `before` is what the user changed, and whether it had the check mark.
    pub fn saved(&mut self, before: &[(Uri, bool)], app: &App, now: f64) {
        let Some(playing) = app.player.playing.as_ref().filter(|_| app.player.is_playing.get()) else { return };
        let uri = playing.item.uri();
        if before.iter().any(|(u, was)| u == uri && !was) && app.store.is_curated(uri) {
            self.liked = now;
        }
    }

    /// The miniplayer lies above other windows and is never told whether it has the focus, so nobody may be looking. There
    /// he answers to what happens, and does nothing on his own.
    fn on_his_own(&self) -> bool {
        self.window == 0
    }

    /// How deep the small one sleeps, from 0 to [`DOZE`], and when that changes next.
    pub fn doze(&self, now: f64) -> (usize, Option<f64>) {
        let w = &self.windows[self.window];
        let step = |at| (w.depth(at) * DOZE as f32).round() as usize;
        let is = step(now);
        let next = w.doze.and_then(|c| {
            let mut ahead = (1..).map(|i| now + f64::from(i) * 0.004);
            ahead.find(|&at| step(at) != is || !c.at(at).1)
        });
        (is, next)
    }

    /// The same without steps, for the large one, and whether that still changes.
    pub fn nap(&self, now: f64) -> (f32, bool) {
        let w = &self.windows[self.window];
        (w.depth(now).clamp(0., 1.), w.doze.is_some_and(|c| c.at(now).1))
    }

    /// Somebody clicked the large one.
    pub fn petted(&mut self, now: f64) {
        self.petted = now;
    }

    /// Whether he has only just been put to sleep, so that his head may still have to come to rest.
    pub fn drops_off(&self) -> bool {
        self.windows[self.window].doze.is_some()
    }
}

/// Seconds until he blinks again. Nobody should see a rhythm in it.
fn pause_to_blink(now: f64) -> f64 {
    let (from, to) = times::BLINK_APART;
    let mix = (now * 1000.).to_bits().wrapping_mul(0x9e37_79b9_7f4a_7c15);
    from + (to - from) * ((mix ^ (mix >> 29)) % 1000) as f64 / 1000.
}

/// Whether he moves: when less motion is wanted he does not, and not where other windows cover all of this one. The focus
/// does not matter, many people have the window beside the one that they work in.
pub(crate) fn seen(ctx: &Context) -> bool {
    !ctx.theme.reduce_motion && !ctx.covered
}

/// Asks for a frame in so many seconds. Beside a window that somebody works in 30 in a second are enough.
pub(crate) fn again(ctx: &mut Context, seconds: f64) {
    let least = if ctx.input.focused { 0. } else { UNUSED };
    match seconds.max(least) {
        now if now <= 0. => ctx.request_repaint(),
        later => ctx.request_repaint_after(Duration::from_secs_f64(later)),
    }
}

/// How he looks on the button `id` now. He moves when `playing` is not what it was in the frame before, and stands still
/// on a button that was not there, in a window that others cover, and when less motion is wanted. Only the button of
/// the player has `cues`. `rests` is the pointer on it.
pub(crate) fn pose(ctx: &mut Context, id: Id, playing: bool, rests: bool, cues: Option<&Cues>) -> Pose {
    pose_after(ctx, id, playing, rests, cues, cues.map_or(0., |c| c.liked))
}

/// The same for the large one, who also smiles when somebody clicks him.
pub(crate) fn dancer_pose(ctx: &mut Context, id: Id, playing: bool, cues: &Cues) -> Pose {
    pose_after(ctx, id, playing, false, Some(cues), cues.liked.max(cues.petted))
}

/// `liked` is when something last pleased him.
fn pose_after(ctx: &mut Context, id: Id, playing: bool, rests: bool, cues: Option<&Cues>, liked: f64) -> Pose {
    let (now, frame, id) = (ctx.time, ctx.frame, id.with("grave"));
    let moves = seen(ctx);
    let skip = cues.map_or(0., |c| c.skip.0);
    // One that was not drawn in the last frame, or not in motion then, starts at rest.
    let last = ctx.try_get::<Moves>(id).filter(|m| moves && m.frame + 1 >= frame);
    let mut m = last.unwrap_or(Moves { playing, frame, courses: [None; 7], skip, liked, blink: None });
    if m.playing != playing {
        m.run(if playing { &PLAY } else { &PAUSE }, 1., now);
        m.playing = playing;
        m.blink = None;
    }
    if m.skip != skip {
        m.run(&SKIP, cues.map_or(1., |c| c.skip.1), now);
    }
    if m.liked != liked && playing {
        m.run(&LIKE, 1., now);
    }
    (m.skip, m.liked) = (skip, liked);
    m.courses.iter_mut().for_each(|c| *c = c.filter(|c| c.at(now).1));
    let mut busy = m.courses.iter().any(Option::is_some);
    let on_his_own = cues.is_none_or(Cues::on_his_own);
    if cues.is_some() && on_his_own && playing && moves {
        let mut next = m.blink.unwrap_or_else(|| now + pause_to_blink(now));
        if now >= next {
            // While he does something else he goes without it.
            if !busy && !rests {
                m.run(&[(Of::Shut, times::BLINKS)], 1., now);
                busy = true;
            }
            next = now + pause_to_blink(now);
        }
        ctx.request_repaint_after(Duration::from_secs_f64(next - now));
        m.blink = Some(next);
    }
    // The wink waits until the rest is over. In the miniplayer it is there at once.
    let ms = if moves && on_his_own { WINK_MS } else { 0. };
    let wink = fade(ctx, id.with("wink"), playing && rests && moves && !busy, ms, Curve::PRODUCTIVE);
    let of = |of| m.value(of, now);
    let pose = Pose {
        triangle: of(Of::Triangle),
        shut: of(Of::Shut),
        look: of(Of::Look),
        lean: of(Of::Lean),
        up: of(Of::Up),
        squash: of(Of::Squash),
        smile: of(Of::Smile),
        wink,
        ..Pose::default()
    };
    if busy {
        again(ctx, 0.);
    }
    // While nobody sees him nothing is kept, so that he does not make up for it later.
    m.frame = if moves { frame } else { 0 };
    ctx.set(id, m);
    pose
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_glass::input::Event;
    use rust_glass::vec2;

    /// A button that is drawn again and again.
    struct Button {
        ctx: Context,
        cues: Cues,
        time: f64,
        playing: bool,
        rests: bool,
        players: bool,
    }

    impl Button {
        fn new(playing: bool) -> Self {
            let mut b =
                Self { ctx: Context::new(), cues: Cues::default(), time: 1., playing, rests: false, players: true };
            b.after(0., &[]);
            b
        }

        fn after(&mut self, seconds: f64, events: &[Event]) -> Pose {
            self.time += seconds;
            self.ctx.begin_frame(vec2(100., 100.), 1., self.time, events);
            let cues = self.players.then_some(&self.cues);
            let pose = pose(&mut self.ctx, Id::new("button"), self.playing, self.rests, cues);
            self.ctx.end_frame();
            pose
        }

        /// Frames until nothing asks for one at once, with the seconds that took.
        fn run(&mut self) -> (Vec<Pose>, f64) {
            let from = self.time;
            let mut all = vec![self.after(0., &[])];
            while self.ctx.wants_repaint() {
                all.push(self.after(1. / 120., &[]));
                assert!(all.len() < 400, "it never ends");
            }
            (all, self.time - from)
        }
    }

    const EYES: Pose = Pose {
        triangle: 0.,
        shut: 0.,
        look: 0.,
        lean: 0.,
        up: 0.,
        squash: 0.,
        smile: 0.,
        wink: 0.,
        nod: 0.,
        lines: 0.,
    };
    const TRIANGLE: Pose = Pose { triangle: 1., ..EYES };

    fn most(all: &[Pose], of: fn(&Pose) -> f32) -> f32 {
        all.iter().map(of).fold(f32::MIN, f32::max)
    }

    #[test]
    fn on_pause_he_shuts_his_eyes_before_they_become_the_triangle() {
        let mut b = Button::new(true);
        b.playing = false;
        let (all, seconds) = b.run();
        assert_eq!((all[0], *all.last().unwrap()), (EYES, TRIANGLE));
        assert!((0.3..0.38).contains(&seconds), "{seconds}");
        let first = all.iter().position(|p| p.triangle > 0.).unwrap();
        assert!(all[first].shut > 0.99, "his eyes are shut when they begin to open into the triangle");
        assert!(most(&all, |p| p.squash) > 0.9, "he gives way");
        b.after(1., &[]);
        assert!(!b.ctx.wants_repaint() && b.ctx.repaint_deadline().is_none());
    }

    #[test]
    fn on_play_he_hops_and_blinks_once() {
        let mut b = Button::new(false);
        b.playing = true;
        let (all, seconds) = b.run();
        assert_eq!((all[0], *all.last().unwrap()), (TRIANGLE, EYES));
        assert!((0.6..0.65).contains(&seconds), "{seconds}");
        assert!((2. ..=3.).contains(&most(&all, |p| p.up)));
        let blinks = all.windows(2).filter(|w| w[0].shut < 0.5 && w[1].shut >= 0.5).count();
        assert_eq!(blinks, 1);
        assert!(all.iter().all(|p| p.shut == 0. || p.triangle == 0.), "he has eyes again before he blinks");
    }

    #[test]
    fn a_press_on_the_way_goes_on_from_where_he_is() {
        for wait in [0.03, 0.09, 0.15, 0.2, 0.3] {
            for playing in [true, false] {
                let mut b = Button::new(playing);
                b.playing = !playing;
                b.after(0., &[]);
                let before = b.after(wait, &[]);
                b.playing = playing;
                b.cues.act(&Command::Next, b.time);
                assert_eq!(b.after(0., &[]), before, "after {wait}");
                let (all, _) = b.run();
                assert_eq!(*all.last().unwrap(), if playing { EYES } else { TRIANGLE });
            }
        }
    }

    #[test]
    fn he_looks_where_the_songs_go() {
        for (command, side) in [(Command::Next, 1.), (Command::Previous, -1.)] {
            let mut b = Button::new(true);
            b.cues.act(&command, b.time);
            let (all, seconds) = b.run();
            assert!((0.45..0.56).contains(&seconds), "{seconds}");
            assert!(most(&all, |p| p.look.abs()) > 3. && most(&all, |p| p.lean.abs()) <= 5.);
            assert!(all.iter().all(|p| p.look * side >= 0. && p.lean * side >= 0.));
            assert!(all.iter().all(|p| p.shut == 0. && p.triangle == 0.), "they stay the bars of pause");
            assert_eq!(*all.last().unwrap(), EYES);
        }
        let mut other = Button::new(true);
        other.players = false;
        other.cues.act(&Command::Next, other.time);
        assert_eq!(other.run().0, [EYES], "only the button of the player");
    }

    #[test]
    fn he_smiles_for_a_moment_but_not_while_nothing_plays() {
        let mut b = Button::new(true);
        b.cues.liked = b.time;
        let (all, _) = b.run();
        let smiles = all.iter().filter(|p| p.smile > 0.5).count() as f32 / 120.;
        assert!((0.65..0.85).contains(&smiles), "{smiles}");
        assert!(all.iter().all(|p| p.smile == 0. || p.shut > 0.85), "the arch comes out of a closed eye");
        assert_eq!(*all.last().unwrap(), EYES);
        b.playing = false;
        b.run();
        b.cues.liked = b.time;
        assert_eq!(b.run().0, [TRIANGLE]);
    }

    #[test]
    fn a_blink_needs_one_frame_to_begin_and_comes_without_a_rhythm() {
        let mut b = Button::new(true);
        let mut apart = vec![];
        for _ in 0..12 {
            assert!(!b.ctx.wants_repaint());
            let next = b.ctx.repaint_deadline().unwrap() - b.time;
            assert!((14. ..=30.).contains(&next), "{next}");
            // A frame for something else moves nothing.
            let at = b.ctx.repaint_deadline();
            assert_eq!(b.after(1., &[]), EYES);
            assert!((b.ctx.repaint_deadline().unwrap() - at.unwrap()).abs() < 1e-6);
            let rest = b.ctx.repaint_deadline().unwrap() - b.time;
            b.after(rest + 0.0001, &[]);
            let (all, seconds) = b.run();
            assert!(most(&all, |p| p.shut) > 0.9 && (0.18..0.21).contains(&seconds));
            apart.push(next.round() as i64);
        }
        apart.sort_unstable();
        apart.dedup();
        assert!(apart.len() > 4, "{apart:?}");

        let deadline = |change: fn(&mut Button), events: &[Event]| {
            let mut b = Button::new(true);
            change(&mut b);
            b.after(0.01, events);
            b.run();
            b.ctx.repaint_deadline()
        };
        assert_eq!(deadline(|b| b.playing = false, &[]), None);
        assert_eq!(deadline(|b| b.ctx.covered = true, &[]), None);
        assert!(deadline(|_| {}, &[Event::Focus(false)]).unwrap() > 14., "beside another window he blinks as well");
        assert_eq!(deadline(|b| b.ctx.theme.reduce_motion = true, &[]), None);
        assert_eq!(deadline(|b| b.players = false, &[Event::Focus(true)]), None);
    }

    #[test]
    fn he_winks_only_after_everything_else_and_blinks_not_meanwhile() {
        let mut b = Button::new(false);
        (b.playing, b.rests) = (true, true);
        let (all, _) = b.run();
        assert!(all.iter().all(|p| p.wink == 0. || (p.shut == 0. && p.up == 0.)));
        let winks = Pose { wink: 1., ..EYES };
        assert_eq!(*all.last().unwrap(), winks);
        let rest = b.ctx.repaint_deadline().unwrap() - b.time;
        assert_eq!(b.after(rest + 0.0001, &[]), winks);
        assert!(!b.ctx.wants_repaint());
        // Pause takes the closed eye along.
        b.playing = false;
        let (all, _) = b.run();
        assert_eq!((all[0], *all.last().unwrap()), (winks, TRIANGLE));
    }

    #[test]
    fn he_does_not_move_where_nobody_looks() {
        type Change = (&'static str, fn(&mut Button));
        let changes: [Change; 4] = [
            ("in a window that others cover", |b| b.ctx.covered = true),
            ("with less motion", |b| b.ctx.theme.reduce_motion = true),
            ("when it was not drawn", |b| {
                b.ctx.begin_frame(vec2(100., 100.), 1., b.time, &[]);
                b.ctx.end_frame();
            }),
            ("when the others go away", |b| {
                b.ctx.covered = true;
                b.after(0.1, &[]);
                b.ctx.covered = false;
            }),
        ];
        for (when, change) in changes {
            for playing in [true, false] {
                let mut b = Button::new(playing);
                change(&mut b);
                b.playing = !playing;
                b.cues.act(&Command::Next, b.time);
                assert_eq!(b.run().0, [if playing { TRIANGLE } else { EYES }], "{when}");
            }
        }
        // In the middle of it he is at the end at once.
        let mut b = Button::new(true);
        b.playing = false;
        b.after(0., &[]);
        assert_ne!(b.after(0.1, &[]), TRIANGLE);
        b.ctx.covered = true;
        assert_eq!(b.after(0.01, &[]), TRIANGLE);
        assert!(!b.ctx.wants_repaint() && b.ctx.repaint_deadline().is_none());
    }

    #[test]
    fn beside_another_window_he_moves_with_half_the_frames_and_then_rests() {
        let mut b = Button::new(true);
        b.after(0.1, &[Event::Focus(false)]);
        b.playing = false;
        let (from, mut all) = (b.time, vec![b.after(0., &[])]);
        while let Some(next) = b.ctx.repaint_deadline() {
            assert!(!b.ctx.wants_repaint() && next - b.time > 1. / 31.);
            all.push(b.after(next - b.time + 1e-6, &[]));
            assert!(all.len() < 40, "it never ends");
        }
        assert_eq!((all[0], *all.last().unwrap()), (EYES, TRIANGLE));
        assert!(all.len() > 8 && b.time - from < 0.45, "{} frames in {}", all.len(), b.time - from);
    }

    #[test]
    fn the_small_one_falls_asleep_slowly_and_wakes_at_once() {
        let mut ctx = Context::new();
        let mut cues = Cues::default();
        let mut at = |time: f64, playing: bool, covered: bool| {
            ctx.covered = covered;
            ctx.begin_frame(vec2(100., 100.), 1., time, &[]);
            cues.begin(&ctx, false, playing);
            ctx.end_frame();
            cues.doze(time)
        };
        assert_eq!(at(1., false, false), (DOZE, None), "at the start he sleeps already");
        at(2., true, false);
        assert_eq!(at(3., true, false), (0, None));
        // Asleep, as often as something changes.
        let (mut time, mut seen) = (4., vec![]);
        loop {
            let (step, next) = at(time, false, false);
            seen.push(step);
            let Some(next) = next else { break };
            assert!(next > time);
            time = next + 0.0001;
        }
        assert!((5.2..5.3).contains(&time), "{time}");
        assert_eq!((seen[0], *seen.last().unwrap()), (0, DOZE));
        assert!(seen.windows(2).all(|w| w[0].abs_diff(w[1]) <= 1));
        assert!(seen.windows(2).any(|w| w[1] < w[0]), "he fights it once: {seen:?}");
        assert!(seen.len() < 20, "{}", seen.len());
        // Awake.
        assert_eq!(at(6., true, false).0, DOZE);
        assert_eq!(at(6.14, true, false), (0, None));
        // Behind other windows he is where he belongs.
        at(7., true, true);
        assert_eq!(at(7.1, false, true), (DOZE, None));
        assert_eq!(at(7.2, false, false), (DOZE, None));
    }
}
