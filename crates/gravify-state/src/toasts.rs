//! Short messages at the bottom. Behavior: `docs/spec/dialogs-and-feedback.md` section 3.

const MOST: usize = 3;
pub const FADE: f64 = 0.195;
pub const ENTER: f64 = 0.225;

#[derive(Clone, Debug, PartialEq)]
pub struct Toast<M, A> {
    pub id: u64,
    pub text: M,
    /// What the button does.
    pub action: Option<A>,
    pub shown_at: f64,
    /// When it starts to fade out.
    pub leaves_at: f64,
}

impl<M, A> Toast<M, A> {
    pub fn opacity(&self, now: f64) -> f32 {
        if !now.is_finite() {
            return 0.0;
        }
        if now <= self.leaves_at {
            ((now - self.shown_at) / ENTER).clamp(0.0, 1.0) as f32
        } else {
            let peak = ((self.leaves_at - self.shown_at) / ENTER).clamp(0.0, 1.0);
            let out = (1.0 - (now - self.leaves_at) / FADE).clamp(0.0, 1.0);
            (peak * out) as f32
        }
    }
}

#[derive(Clone, Debug)]
pub struct Toasts<M, A> {
    shown: Vec<Toast<M, A>>,
    next: u64,
}

impl<M, A> Default for Toasts<M, A> {
    fn default() -> Self {
        Self { shown: Vec::new(), next: 0 }
    }
}

impl<M: PartialEq, A> Toasts<M, A> {
    pub fn shown(&self) -> &[Toast<M, A>] {
        &self.shown
    }

    /// A message that is on screen already is not shown twice. A fourth one sends the oldest away.
    pub fn show(&mut self, text: M, action: Option<A>, now: f64) {
        let stay = if action.is_some() { 7.0 } else { 5.0 };
        self.insert(text, action, now, stay);
    }

    pub fn notify_for(&mut self, text: M, now: f64, duration: std::time::Duration) {
        self.insert(text, None, now, duration.as_secs_f64());
    }

    fn insert(&mut self, text: M, action: Option<A>, now: f64, stay: f64) {
        self.tick(now);
        if let Some(t) = self.shown.iter_mut().find(|t| t.text == text && t.leaves_at > now) {
            // A second quick save must offer Change for the most recent item.
            if action.is_some() {
                t.action = action;
                t.leaves_at = now + 7.0;
            }
            return;
        }
        if self.shown.len() >= MOST {
            let oldest = self.shown.iter().position(|t| t.leaves_at <= now).unwrap_or(0);
            self.shown.remove(oldest);
        }
        self.next += 1;
        self.shown.push(Toast { id: self.next, text, action, shown_at: now, leaves_at: now + stay });
    }

    pub fn dismiss_actions(&mut self, matches: impl Fn(&A) -> bool, now: f64) {
        for t in &mut self.shown {
            if t.action.as_ref().is_some_and(&matches) {
                t.leaves_at = t.leaves_at.min(now);
            }
        }
    }

    pub fn dismiss(&mut self, id: u64, now: f64) {
        if let Some(t) = self.shown.iter_mut().find(|t| t.id == id) {
            t.leaves_at = t.leaves_at.min(now);
        }
    }

    /// The button was pressed.
    pub fn take_action(&mut self, id: u64, now: f64) -> Option<A> {
        let toast = self.shown.iter_mut().find(|t| t.id == id && now < t.leaves_at)?;
        toast.leaves_at = now;
        toast.action.take()
    }

    pub fn tick(&mut self, now: f64) {
        self.shown.retain(|t| now < t.leaves_at + FADE);
    }

    /// When something changes next. While a message fades that is `now`.
    pub fn next_change(&self, now: f64) -> Option<f64> {
        if !now.is_finite() {
            return None;
        }
        self.shown
            .iter()
            .filter(|t| now < t.leaves_at + FADE)
            .map(|t| if now < t.shown_at + ENTER { now } else { t.leaves_at.max(now) })
            .min_by(f64::total_cmp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_notifications_keep_the_requested_duration_without_an_action() {
        let mut t: Toasts<&str, u8> = Toasts::default();
        t.notify_for("sample", 1.0, std::time::Duration::from_millis(3500));
        assert_eq!(t.next_change(2.0), Some(4.5));
        assert!(t.shown()[0].action.is_none());
    }

    #[test]
    fn stays_five_seconds_and_seven_with_a_button() {
        let mut t: Toasts<&str, u8> = Toasts::default();
        t.show("a", None, 0.0);
        t.show("b", Some(7), 0.0);
        t.show("a", None, 1.0);
        assert_eq!(t.shown().len(), 2);
        assert_eq!(t.next_change(0.1), Some(0.1));
        assert_eq!(t.next_change(1.0), Some(5.0));
        assert_eq!(t.shown()[0].opacity(1.0), 1.0);
        assert!((t.shown()[0].opacity(5.0975) - 0.5).abs() < 0.01);
        t.tick(5.4);
        assert_eq!(t.shown().len(), 1);
        let id = t.shown()[0].id;
        assert_eq!((t.take_action(id, 5.5), t.take_action(id, 5.5)), (Some(7), None));
        t.tick(5.9);
        assert_eq!((t.shown().len(), t.next_change(5.9)), (0, None));
    }

    #[test]
    fn duplicate_saves_keep_the_latest_target_and_expired_buttons_do_nothing() {
        let mut t = Toasts::default();
        t.show("saved", Some(1), 0.0);
        t.show("saved", Some(2), 2.0);
        assert_eq!(t.shown().len(), 1);
        assert_eq!(t.shown()[0].action, Some(2));
        assert_eq!(t.shown()[0].leaves_at, 9.0);
        assert_eq!(t.take_action(t.shown()[0].id, 9.1), None);
    }

    #[test]
    fn a_fourth_message_sends_the_oldest_away() {
        let mut t: Toasts<&str, u8> = Toasts::default();
        for (i, s) in ["a", "b", "c", "d"].into_iter().enumerate() {
            t.show(s, None, i as f64);
        }
        assert_eq!(t.shown().len(), 3);
        t.tick(3.3);
        assert_eq!(t.shown().iter().map(|t| t.text).collect::<Vec<_>>(), ["b", "c", "d"]);
    }

    #[test]
    fn next_change_stops_after_fade_out_without_tick() {
        let mut t: Toasts<&str, u8> = Toasts::default();
        t.show("a", None, 0.0);
        assert_eq!(t.next_change(5.1), Some(5.1));
        assert_eq!(t.next_change(5.3), None);
        assert_eq!(t.next_change(10.0), None);
        assert_eq!(t.next_change(f64::NAN), None);
    }

    #[test]
    fn early_dismiss_never_increases_opacity_and_nan_is_zero() {
        let mut t: Toasts<&str, u8> = Toasts::default();
        t.show("a", None, 0.0);
        let id = t.shown()[0].id;
        t.dismiss(id, 0.05);
        let at_dismiss = t.shown()[0].opacity(0.05);
        let later = t.shown()[0].opacity(0.15);
        assert!(later <= at_dismiss, "opacity jumped from {at_dismiss} to {later}");
        assert_eq!(t.shown()[0].opacity(f64::NAN), 0.0);
    }
}
