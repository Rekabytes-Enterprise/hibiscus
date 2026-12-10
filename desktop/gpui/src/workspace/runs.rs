//! The run store: one shown run plus up to `MAX_BACKGROUND` parked runs.
//! No GPUI types in here, so the parking rules can be unit tested.

use std::path::Path;

pub(super) const MAX_BACKGROUND: usize = 3;

/// What the store needs to know about a run.
pub(super) trait Run {
    fn id(&self) -> u64;
    fn session(&self) -> Option<&Path>;
}

pub(super) struct Runs<T> {
    pub shown: Option<T>,
    background: Vec<T>,
}

impl<T> Default for Runs<T> {
    fn default() -> Self {
        Self {
            shown: None,
            background: Vec::new(),
        }
    }
}

impl<T: Run> Runs<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Move the shown run to the background so another chat can open.
    /// On error the shown run stays in place.
    pub fn park(&mut self) -> Result<(), String> {
        let Some(shown) = self.shown.as_ref() else {
            return Ok(());
        };
        if shown.session().is_none() {
            return Err("Wait until the chat has started.".into());
        }
        if self.background.len() >= MAX_BACKGROUND {
            return Err(format!(
                "{MAX_BACKGROUND} sessions are already working in the background. Wait for one to finish, or stop this one first."
            ));
        }
        let run = self.shown.take().expect("checked above");
        self.background.push(run);
        Ok(())
    }

    /// Remove and return the background run for this session, if any.
    pub fn take(&mut self, session: &Path) -> Option<T> {
        let index = self
            .background
            .iter()
            .position(|run| run.session() == Some(session))?;
        Some(self.background.remove(index))
    }

    /// Find a run by id in shown or background; the bool says it's shown.
    pub fn get_mut(&mut self, id: u64) -> Option<(&mut T, bool)> {
        if let Some(shown) = self.shown.as_mut() {
            if shown.id() == id {
                return Some((shown, true));
            }
        }
        self.background
            .iter_mut()
            .find(|run| run.id() == id)
            .map(|run| (run, false))
    }

    /// Remove a run by id; the bool says it was the shown one.
    pub fn remove(&mut self, id: u64) -> Option<(T, bool)> {
        if self.shown.as_ref().is_some_and(|run| run.id() == id) {
            return self.shown.take().map(|run| (run, true));
        }
        let index = self.background.iter().position(|run| run.id() == id)?;
        Some((self.background.remove(index), false))
    }

    /// How many runs there are, shown plus background. The quit warning
    /// counts them.
    pub fn len(&self) -> usize {
        usize::from(self.shown.is_some()) + self.background.len()
    }

    /// Every run, shown first, for stopping them all on quit.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.shown.iter_mut().chain(self.background.iter_mut())
    }

    /// The sessions of every run, shown or parked. Step 1D's sidebar uses this.
    #[allow(dead_code)]
    pub fn working(&self) -> impl Iterator<Item = &Path> {
        self.shown
            .iter()
            .chain(self.background.iter())
            .filter_map(|run| run.session())
    }
}

#[cfg(test)]
mod tests {
    use super::{Run, Runs, MAX_BACKGROUND};
    use std::path::{Path, PathBuf};

    struct TestRun {
        id: u64,
        session: Option<PathBuf>,
    }

    impl Run for TestRun {
        fn id(&self) -> u64 {
            self.id
        }
        fn session(&self) -> Option<&Path> {
            self.session.as_deref()
        }
    }

    fn run(id: u64, session: Option<&str>) -> TestRun {
        TestRun {
            id,
            session: session.map(PathBuf::from),
        }
    }

    #[test]
    fn park_moves_the_shown_run_to_the_background() {
        let mut runs = Runs {
            shown: Some(run(1, Some("/a.jsonl"))),
            background: Vec::new(),
        };
        assert!(runs.park().is_ok());
        assert!(runs.shown.is_none());
        assert_eq!(runs.background.len(), 1);
        assert_eq!(runs.background[0].id, 1);
        // Nothing shown: parking again is a no-op.
        assert!(runs.park().is_ok());
        assert_eq!(runs.background.len(), 1);
    }

    #[test]
    fn park_refuses_a_fourth_run_and_keeps_it_shown() {
        let mut runs = Runs {
            shown: Some(run(4, Some("/d.jsonl"))),
            background: vec![
                run(1, Some("/a.jsonl")),
                run(2, Some("/b.jsonl")),
                run(3, Some("/c.jsonl")),
            ],
        };
        assert_eq!(runs.background.len(), MAX_BACKGROUND);
        assert_eq!(
            runs.park(),
            Err("3 sessions are already working in the background. Wait for one to finish, or stop this one first.".into())
        );
        assert_eq!(runs.shown.as_ref().unwrap().id, 4);
        assert_eq!(runs.background.len(), 3);
    }

    #[test]
    fn park_refuses_a_run_without_a_session() {
        let mut runs = Runs {
            shown: Some(run(1, None)),
            background: Vec::new(),
        };
        assert_eq!(runs.park(), Err("Wait until the chat has started.".into()));
        assert!(runs.shown.is_some());
        assert!(runs.background.is_empty());
    }

    #[test]
    fn take_brings_back_only_the_matching_session() {
        let mut runs = Runs {
            shown: None,
            background: vec![run(1, Some("/a.jsonl")), run(2, Some("/b.jsonl"))],
        };
        let taken = runs.take(Path::new("/b.jsonl")).unwrap();
        assert_eq!(taken.id, 2);
        assert_eq!(runs.background.len(), 1);
        assert!(runs.take(Path::new("/b.jsonl")).is_none());
        assert!(runs.take(Path::new("/missing.jsonl")).is_none());
        assert_eq!(runs.background[0].id, 1);
    }

    #[test]
    fn get_mut_and_remove_find_shown_and_background_runs_and_report_which() {
        let mut runs = Runs {
            shown: Some(run(1, Some("/a.jsonl"))),
            background: vec![run(2, Some("/b.jsonl"))],
        };
        let (found, shown) = runs.get_mut(1).unwrap();
        assert!(shown);
        found.id = 10;
        assert_eq!(runs.shown.as_ref().unwrap().id, 10);
        let (found, shown) = runs.get_mut(2).unwrap();
        assert!(!shown);
        assert_eq!(found.id, 2);
        assert!(runs.get_mut(99).is_none());

        let (removed, shown) = runs.remove(2).unwrap();
        assert!(!shown);
        assert_eq!(removed.id, 2);
        assert!(runs.background.is_empty());
        let (removed, shown) = runs.remove(10).unwrap();
        assert!(shown);
        assert_eq!(removed.id, 10);
        assert!(runs.shown.is_none());
        assert!(runs.remove(10).is_none());
    }

    #[test]
    fn working_lists_shown_and_background_sessions() {
        let mut runs = Runs {
            shown: Some(run(1, Some("/a.jsonl"))),
            background: vec![run(2, Some("/b.jsonl")), run(3, None)],
        };
        assert_eq!(
            runs.working().collect::<Vec<_>>(),
            [Path::new("/a.jsonl"), Path::new("/b.jsonl")]
        );
        runs.shown = None;
        assert_eq!(runs.working().collect::<Vec<_>>(), [Path::new("/b.jsonl")]);
    }

    #[test]
    fn len_counts_shown_and_background_runs() {
        let mut runs = Runs {
            shown: None,
            background: Vec::new(),
        };
        assert_eq!(runs.len(), 0);
        runs.shown = Some(run(1, Some("/a.jsonl")));
        assert_eq!(runs.len(), 1);
        runs.background.push(run(2, Some("/b.jsonl")));
        runs.background.push(run(3, None));
        assert_eq!(runs.len(), 3);
        runs.shown = None;
        assert_eq!(runs.len(), 2);
    }
}
