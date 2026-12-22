//! Bugs in the core. The bindings end the app on a panic, and the rider's phone is in a pocket: so a
//! panic is caught here, the call it happened in returns nothing, and the log says where it was.

use std::collections::VecDeque;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Mutex, Once, PoisonError};

/// The same bug may strike with every picture: enough to know it, not enough to fill the log.
const MOST: usize = 20;

struct Faults {
    seen: Vec<String>,
    unread: VecDeque<String>,
}

static FAULTS: Mutex<Faults> = Mutex::new(Faults {
    seen: Vec::new(),
    unread: VecDeque::new(),
});

/// Notes every panic from now on.
pub fn watch() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let before = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            note(format!("bug: {info}").replace('\n', " "));
            before(info);
        }));
    });
}

/// What `work` returns, or nothing if it panicked.
pub fn catch<T>(work: impl FnOnce() -> T) -> Option<T> {
    panic::catch_unwind(AssertUnwindSafe(work)).ok()
}

/// The next line for the log.
pub fn next() -> Option<String> {
    faults(|faults| faults.unread.pop_front())
}

fn note(line: String) {
    faults(|faults| {
        if faults.seen.len() < MOST && !faults.seen.contains(&line) {
            faults.seen.push(line.clone());
            faults.unread.push_back(line);
        }
    });
}

fn faults<T>(work: impl FnOnce(&mut Faults) -> T) -> T {
    work(&mut FAULTS.lock().unwrap_or_else(PoisonError::into_inner))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_costs_one_answer_and_is_logged_once() {
        watch();
        for _ in 0..2 {
            assert_eq!(catch(|| Vec::<u8>::new()[3]), None);
        }
        assert!(next().is_some_and(|line| line.contains("faults.rs")));
        assert_eq!(next(), None);
        assert_eq!(catch(|| 7), Some(7));
    }
}
