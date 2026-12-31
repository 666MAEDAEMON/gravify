//! Looks through several folders at once, each on a thread of its own. One on a drive that does not answer keeps nobody
//! from what lies in the others.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How often it is seen whether a folder still answers, while somebody waits for it.
const SEES: Duration = Duration::from_millis(50);

/// What a search says each time that something came from its folder.
pub struct Sign(Mutex<Instant>);

impl Sign {
    pub fn alive(&self) {
        *lock(&self.0) = Instant::now();
    }

    fn quiet(&self) -> Duration {
        lock(&self.0).elapsed()
    }
}

/// What the last search of each folder found.
pub struct Folders<T> {
    /// Nobody waits for a folder that said nothing for so long. Its search goes on, and no other begins meanwhile.
    patience: Duration,
    state: Mutex<State<T>>,
    ended: Condvar,
}

struct State<T> {
    looks: u64,
    /// Those of the newest look.
    listed: Vec<PathBuf>,
    found: Vec<Found<T>>,
    running: Vec<(u64, PathBuf, Arc<Sign>)>,
}

struct Found<T> {
    look: u64,
    folder: PathBuf,
    all: Arc<Vec<T>>,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

impl<T: Send + Sync + 'static> Folders<T> {
    pub fn new(patience: Duration) -> Arc<Self> {
        let state = State { looks: 0, listed: Vec::new(), found: Vec::new(), running: Vec::new() };
        Arc::new(Self { patience, state: Mutex::new(state), ended: Condvar::new() })
    }

    /// Searches the folders and waits for those that answer. A search that gives `None` was broken off and changes
    /// nothing. `came` is told what each folder has, also when nobody waits for it any more.
    pub fn look(
        self: &Arc<Self>,
        folders: &[PathBuf],
        search: impl Fn(&Path, &Sign) -> Option<Vec<T>> + Send + Sync + 'static,
        came: impl Fn(&[T]) + Send + Sync + 'static,
    ) {
        let (search, came) = (Arc::new(search), Arc::new(came));
        let mut state = lock(&self.state);
        state.looks += 1;
        let look = state.looks;
        state.listed = folders.to_vec();
        state.found.retain(|f| folders.contains(&f.folder));
        for folder in folders {
            if state.running.iter().any(|(_, busy, sign)| busy == folder && sign.quiet() > self.patience) {
                continue;
            }
            let sign = Arc::new(Sign(Mutex::new(Instant::now())));
            let (this, at, search, came, said) =
                (self.clone(), folder.clone(), search.clone(), came.clone(), sign.clone());
            let run = move || {
                let all = catch_unwind(AssertUnwindSafe(|| search(&at, &said))).ok().flatten();
                let all = this.end(look, &at, all.map(Arc::new));
                if let Some(all) = all {
                    came(&all);
                }
            };
            state.running.push((look, folder.clone(), sign));
            if std::thread::Builder::new().name("gravify-folder".into()).spawn(run).is_err() {
                state.running.pop();
            }
        }
        while state.running.iter().any(|(of, _, sign)| *of == look && sign.quiet() <= self.patience) {
            state = self.ended.wait_timeout(state, SEES).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Keeps what a search found, unless a later one was faster or nobody wants the folder any more.
    fn end(&self, look: u64, folder: &Path, all: Option<Arc<Vec<T>>>) -> Option<Arc<Vec<T>>> {
        let mut state = lock(&self.state);
        state.running.retain(|(of, at, _)| *of != look || at != folder);
        self.ended.notify_all();
        let newer = state.found.iter().any(|f| f.folder == folder && f.look > look);
        let all = all.filter(|_| !newer && state.listed.iter().any(|f| f == folder))?;
        state.found.retain(|f| f.folder != folder);
        state.found.push(Found { look, folder: folder.to_path_buf(), all: all.clone() });
        Some(all)
    }

    /// What is known of each folder, in the order in which they were listed. Of one that does not answer it is what was
    /// there before.
    pub fn found(&self) -> Vec<(PathBuf, Arc<Vec<T>>)> {
        let state = lock(&self.state);
        let of = |folder: &PathBuf| state.found.iter().find(|f| f.folder == *folder);
        state.listed.iter().filter_map(of).map(|f| (f.folder.clone(), f.all.clone())).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn a_folder_that_does_not_answer_holds_up_no_other() {
        let folders = Folders::new(Duration::from_millis(300));
        let (dead, live) = (PathBuf::from("dead"), PathBuf::from("live"));
        let all = [dead.clone(), live.clone()];
        // It answered once.
        folders.look(&all, |_, _| Some(vec![1]), |_| {});
        let (answer, waits) = channel::<()>();
        let (waits, begun) = (Mutex::new(waits), Arc::new(Mutex::new(0)));
        let (count, what) = (begun.clone(), dead.clone());
        let search = Arc::new(move |at: &Path, _: &Sign| {
            if at == what {
                *lock(&count) += 1;
                lock(&waits).recv().ok()?;
            }
            Some(vec![2])
        });
        let (tell, told) = channel();
        let look = || {
            let (search, tell) = (search.clone(), tell.clone());
            let began = Instant::now();
            folders.look(&all, move |at, sign| search(at, sign), move |new| _ = tell.send(new.to_vec()));
            began.elapsed()
        };
        let known = || folders.found().into_iter().map(|(at, all)| (at, all[0])).collect::<Vec<_>>();
        assert!(look() < Duration::from_secs(5));
        assert_eq!(known(), [(dead.clone(), 1), (live.clone(), 2)], "what it had is still known");
        look();
        assert_eq!(*lock(&begun), 1, "nobody asks it again as long as it is silent");
        assert_eq!((told.recv(), told.recv()), (Ok(vec![2]), Ok(vec![2])));
        answer.send(()).unwrap();
        assert_eq!(told.recv_timeout(Duration::from_secs(10)), Ok(vec![2]), "it is told once it answers");
        assert_eq!(known(), [(dead, 2), (live, 2)]);
    }

    #[test]
    fn a_folder_that_takes_long_but_answers_is_waited_for() {
        let folders = Folders::new(Duration::from_millis(400));
        let slow = |_: &Path, sign: &Sign| {
            for _ in 0..12 {
                std::thread::sleep(Duration::from_millis(50));
                sign.alive();
            }
            Some(vec![()])
        };
        folders.look(&["slow".into()], slow, |_| {});
        assert_eq!(folders.found().len(), 1);
    }

    #[test]
    fn what_is_broken_off_or_not_listed_any_more_changes_nothing() {
        let folders = Folders::new(Duration::from_secs(5));
        let (a, b) = (PathBuf::from("a"), PathBuf::from("b"));
        folders.look(&[a.clone(), b.clone()], |_, _| Some(vec![1]), |_| {});
        folders.look(&[a.clone(), b], |_, _| None, |_| panic!("nothing came"));
        assert_eq!(folders.found().len(), 2);
        folders.look(std::slice::from_ref(&a), |_, _| panic!("a broken file"), |_| {});
        assert_eq!(folders.found().into_iter().map(|f| f.0).collect::<Vec<_>>(), [a]);
    }
}
