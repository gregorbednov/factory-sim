use std::collections::VecDeque;

const LIMIT: usize = 40;

pub struct History<T> {
    undo: VecDeque<(T, T)>,
    redo: Vec<(T, T)>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            undo: VecDeque::new(),
            redo: Vec::new(),
        }
    }
}

impl<T: Clone> History<T> {
    pub fn record(&mut self, before: T, after: T) {
        if self.undo.len() == LIMIT {
            self.undo.pop_front();
        }
        self.undo.push_back((before, after));
        self.redo.clear();
    }

    pub fn can_step(&self, redo: bool) -> bool {
        if redo {
            !self.redo.is_empty()
        } else {
            !self.undo.is_empty()
        }
    }

    pub fn step(&mut self, redo: bool) -> Option<T> {
        if redo {
            let change = self.redo.pop()?;
            let state = change.1.clone();
            self.undo.push_back(change);
            Some(state)
        } else {
            let change = self.undo.pop_back()?;
            let state = change.0.clone();
            self.redo.push(change);
            Some(state)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_change_discards_redo_across_edit_kinds() {
        let mut history = History::default();
        history.record(("scene", 1), ("scene", 2));
        history.record(("model", 1), ("model", 2));
        assert_eq!(history.step(false), Some(("model", 1)));
        assert_eq!(history.step(false), Some(("scene", 1)));
        assert_eq!(history.step(true), Some(("scene", 2)));
        history.record(("scene", 2), ("scene", 3));
        assert!(!history.can_step(true));
        assert_eq!(history.step(false), Some(("scene", 2)));
    }
}
