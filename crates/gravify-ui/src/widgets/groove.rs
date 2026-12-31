//! One head for everybody who nods: the large Grave and the small ones follow the same song. Finding the beat is the work
//! of `gravify-beat`.

use super::grave::NOD;
use super::moves::{self, Pose};
use crate::motion::grave as times;
use gravify_beat::{Bow, Head, Heard, Plan};
use gravify_model::UriKind;
use gravify_state::App;
use rust_glass::Context;

/// How high the head of a small one is when he stands still, and so much higher while there is a beat to nod to.
const REST: f32 = 0.375 * NOD as f32;
const HIGHER: f32 = 0.5 * NOD as f32;

pub(crate) struct Groove {
    head: Head,
    now: f64,
    /// He nods to what plays where he can be seen. As long as nobody has seen the window he may.
    nods: bool,
}

impl Default for Groove {
    fn default() -> Self {
        Self { head: Head::default(), now: 0., nods: true }
    }
}

impl Groove {
    /// Once per frame of the main window, before anything is drawn. `heard` is what our own player says.
    pub fn begin(&mut self, ctx: &Context, app: &App, heard: Option<&Heard>) {
        self.nods = crate::theme::grave().nods && !ctx.theme.reduce_motion;
        self.now = ctx.time;
        if !app.player.is_playing.get() {
            return self.head.rest(ctx.time);
        }
        let heard = match crate::shell::remote(app) {
            Some(_) => Self::far(app, ctx.time),
            None => heard.filter(|_| !app.player.is_buffering && is_song(app)).copied(),
        };
        self.head.hear(heard.as_ref(), ctx.time);
    }

    /// Whether he would nod to what the player here plays, and its tempo if that is known. It does not matter whether he
    /// can be seen, or whether it is paused: a beat takes seconds to be found, and he should be on it when somebody looks.
    pub fn wants(&self, app: &App) -> Option<Option<f64>> {
        (self.nods && (app.player.playing.is_none() || is_song(app))).then(|| tempo(app))
    }

    /// Another device plays. Its sound is not here, but the tempo may be known and the place is.
    fn far(app: &App, now: f64) -> Option<Heard> {
        if !is_song(app) {
            return None;
        }
        let Some(tempo) = tempo(app) else {
            return Some(Heard { song: 0, place: now, speed: 1., plan: Plan::steady(0., times::CALM, 0.6) });
        };
        let mut period = 60. / tempo;
        while period < times::CALM * 0.88 {
            period *= 2.;
        }
        while period > times::CALM * 1.9 {
            period /= 2.;
        }
        let place = app.player.position_ms(now) as f64 / 1000.;
        Some(Heard { song: 1, place, speed: f64::from(app.player.speed.get()), plan: Plan::steady(0., period, 0.8) })
    }

    /// The large one. Asks for the next frame when he looks different by a seventh of a pixel.
    pub fn pose(&self, ctx: &mut Context, unit: f32) -> Pose {
        let least = 0.15 / (unit * ctx.pixels_per_point);
        // The corners of his head are about 20 units from where he leans.
        let same = |a: &Bow, b: &Bow| {
            let (a, b) = (self.turned(a), self.turned(b));
            (a.up - b.up).abs() < least
                && (a.lines - b.lines).abs() < least
                && (a.lean - b.lean).abs().to_radians() * 20. < least
                && (a.look - b.look).abs() < least
        };
        self.again(ctx, same);
        self.turned(&self.head.bow(self.now))
    }

    fn turned(&self, bow: &Bow) -> Pose {
        let groove = self.head.groove;
        Pose {
            up: times::RISES * groove - times::BOWS * bow.down,
            lean: bow.side * (times::LEANS_OVER + times::LEANS_MORE * bow.more) + times::SWINGS * bow.sway,
            look: bow.side * bow.more * times::GLANCES,
            squash: 0.5 * bow.down.max(0.),
            nod: times::EYES_BOW * bow.down,
            lines: times::LINES_BOW * bow.trail,
            ..Pose::default()
        }
    }

    /// How high the head of the small ones is, from 0 to [`NOD`]. Asks for the next frame when that changes.
    pub fn small(&self, ctx: &mut Context) -> usize {
        self.again(ctx, |a, b| self.high(a) == self.high(b));
        self.high(&self.head.bow(self.now))
    }

    fn high(&self, bow: &Bow) -> usize {
        let top = REST + HIGHER * self.head.groove;
        (top * (1. - bow.down) + 0.12 * NOD as f32 * bow.sway).round().clamp(0., NOD as f32) as usize
    }

    fn again(&self, ctx: &mut Context, same: impl Fn(&Bow, &Bow) -> bool) {
        if !self.head.is_still() {
            moves::again(ctx, self.head.next(self.now, same) - self.now);
        }
    }

    /// After the song stopped: his head is where it stays.
    pub fn is_still(&self) -> bool {
        self.head.is_still()
    }
}

fn is_song(app: &App) -> bool {
    app.player.playing.as_ref().is_some_and(|p| p.item.uri().kind() != UriKind::Episode)
}

fn tempo(app: &App) -> Option<f64> {
    let song = app.player.playing.as_ref()?.item.uri();
    app.store.audio.get(song)?.bpm.filter(|bpm| (30. ..300.).contains(bpm))
}
