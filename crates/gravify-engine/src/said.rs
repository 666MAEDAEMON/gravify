//! Orders as the log has them: what was asked, but no lists, no devices and no names.

use crate::connect::command::Order;
use gravify_state::{Command, StartAt};

pub fn command(command: &Command) -> String {
    use Command::*;
    match command {
        PlayContext { uri, start, shuffle } => {
            let from = match start {
                Some(StartAt::Item(song)) => format!(" from {}", song.as_str()),
                Some(_) => " from a row".into(),
                None => String::new(),
            };
            format!("play {}{from}, shuffle {shuffle:?}", uri.as_str())
        }
        PlayItems { items, start, .. } => format!("play row {start} of {} songs", items.len()),
        AddToQueue(items) => format!("add {} to the queue", items.len()),
        InsertIntoQueue { items, .. } => format!("put {} into the queue", items.len()),
        RemoveFromQueue(rows) => format!("take {} out of the queue", rows.len()),
        MoveInQueue { .. } => "move a row of the queue".into(),
        PlayQueued(_) => "play a row of the queue".into(),
        TransferTo { play, .. } => format!("play on another device, {play:?}"),
        SeekTo(ms) => format!("jump to {ms} ms"),
        StartJam | Resume | Pause | Next | Previous | SetVolume(_) | SetShuffle(_) | SetRepeat(_) | SetSpeed(_)
        | ClearQueue => format!("{command:?}"),
    }
}

pub fn order(order: &Order) -> String {
    match order {
        Order::Command(asked) => command(asked),
        Order::AddAttributed(_) => "add to the queue".into(),
        Order::Take(from) => format!("take over at {} ms, play {}", from.position_ms, from.play),
        Order::Options { .. } => format!("{order:?}"),
        Order::Jump { .. } => "skip to a row".into(),
        Order::Coming(rows) => format!("{} rows follow", rows.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::Uri;

    #[test]
    fn a_long_list_is_one_number_and_a_device_has_no_name() {
        let items = vec![Uri::track("a"); 5_000].into();
        assert_eq!(command(&Command::PlayItems { context: None, items, start: 7 }), "play row 7 of 5000 songs");
        let device = command(&Command::TransferTo { device: "kitchen".into(), play: None });
        assert!(!device.contains("kitchen"), "{device}");
        assert_eq!(order(&Order::Command(Command::SeekTo(9))), "jump to 9 ms");
    }
}
