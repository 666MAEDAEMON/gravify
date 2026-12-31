//! What happens on a computer without a sound output. It asks the real system, so it runs only where that has none:
//! `cargo test -p rustify-audio --test no_output -- --ignored --nocapture` on a server.
#![cfg(not(windows))]
use rustify_audio::{EqShared, Player, StreamDecoder, Way};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
#[ignore = "looks for the sound outputs of this computer"]
fn without_an_output_the_list_is_empty_and_playing_fails_at_once() {
    let began = Instant::now();
    let (outputs, usual) = (Player::outputs(), Player::usual_output());
    println!("outputs: {outputs:?}, usual: {usual:?}, after {:?}", began.elapsed());
    assert!(began.elapsed() < Duration::from_secs(5), "somebody waits for this");
    // Linux names a usual device also where there is none.
    if !outputs.is_empty() {
        println!("this computer has an output, so nothing is played");
        return;
    }
    let mut wav = b"RIFF\x24\x20\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
    wav.extend([44_100u32, 176_400].map(u32::to_le_bytes).concat());
    wav.extend(b"\x04\0\x10\0data\0\x20\0\0");
    wav.resize(wav.len() + 8192, 0);
    let decoder = StreamDecoder::bytes(Arc::new(wav), "wav").expect("silence");
    let began = Instant::now();
    let played = Player::play_decoder(decoder, Way::PLAIN, 46, None, Arc::new(EqShared::new()), 0., "nothing");
    let error = played.err().expect("there is nothing to play on");
    println!("playing: {error}, after {:?}", began.elapsed());
    assert!(began.elapsed() < Duration::from_secs(5));
}
