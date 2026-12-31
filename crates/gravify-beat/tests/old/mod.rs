//! What he did until 30 December 2026, to compare with: any rise of the loudness is a beat.

use crate::band::RATE;

/// The places at which he set out for a hop, which is when he was lowest. He looked 30 times in a second at the peak of the
/// last block, which is 10 ms of sound.
pub fn nods(sound: &[f32]) -> Vec<f64> {
    let (mut level, mut most, mut beat, mut out) = (0.0f32, 0.0f32, -9.0f64, vec![]);
    let passed = 0.03f32;
    for n in 1.. {
        let now = f64::from(n) * f64::from(passed);
        let end = (now * f64::from(RATE)) as usize;
        if end >= sound.len() {
            return out;
        }
        let loud = sound[end.saturating_sub(RATE as usize / 100)..end].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let rise = loud - level;
        level += rise * (1.0 - (-passed / 0.1).exp());
        most = (most * (-passed / 3.0).exp()).max(rise);
        let since = now - beat;
        if loud > 0.001 && (since > 0.27 && rise > 0.55 * most || since > 1.4) {
            beat = now;
            out.push(now);
        }
    }
    out
}
