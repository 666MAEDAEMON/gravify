//! Work that takes longer than a frame, on a thread of its own. The page asks for the result in every frame.
use std::sync::mpsc::{channel, Receiver, TryRecvError};

pub(crate) enum Progress<T> {
    Busy,
    Done(T),
    /// The thread ended without a result.
    Lost,
}

pub(crate) struct Job<T> {
    answer: Receiver<T>,
    ready: Option<T>,
}

impl<T: Send + 'static> Job<T> {
    pub fn start(work: impl FnOnce() -> Option<T> + Send + 'static) -> Self {
        let (to, answer) = channel();
        std::thread::spawn(move || {
            if let Some(result) = work() {
                // Nobody waits any more after the page was left.
                let _ = to.send(result);
            }
        });
        Self { answer, ready: None }
    }

    pub fn poll(&mut self) -> Progress<T> {
        if let Some(result) = self.ready.take() {
            return Progress::Done(result);
        }
        match self.answer.try_recv() {
            Ok(result) => Progress::Done(result),
            Err(TryRecvError::Empty) => Progress::Busy,
            Err(TryRecvError::Disconnected) => Progress::Lost,
        }
    }

    /// Blocks until the thread is through. Only the lab may do that.
    pub fn finish(&mut self) {
        if self.ready.is_none() {
            self.ready = self.answer.recv().ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_job_keeps_its_result_for_the_next_frame() {
        let (go, wait) = channel::<()>();
        let mut job = Job::start(move || wait.recv().ok().map(|()| 7));
        assert!(matches!(job.poll(), Progress::Busy));
        go.send(()).unwrap();
        job.finish();
        assert!(matches!(job.poll(), Progress::Done(7)));
        let mut empty = Job::<u8>::start(|| None);
        empty.finish();
        assert!(matches!(empty.poll(), Progress::Lost));
    }
}
