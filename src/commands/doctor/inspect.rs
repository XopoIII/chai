//! Parallel inspection of several binaries without changing report order.

use std::sync::Mutex;

type Slots<S> = Mutex<Vec<Option<Result<S, String>>>>;

/// Applies `state` to every item on its own thread, keeping input order.
pub(super) fn all<T, S, F>(items: &[T], state: F) -> Vec<Result<S, String>>
where
    T: Sync,
    S: Send,
    F: Fn(&T) -> Result<S, String> + Sync,
{
    let slots: Slots<S> = Mutex::new((0..items.len()).map(|_| None).collect());
    std::thread::scope(|scope| {
        for (index, item) in items.iter().enumerate() {
            let state = &state;
            let slots = &slots;
            scope.spawn(move || {
                let result = state(item);
                if let Ok(mut slots) = slots.lock() {
                    slots[index] = Some(result);
                }
            });
        }
    });
    let slots = slots.into_inner().unwrap_or_default();
    slots
        .into_iter()
        .map(|slot| slot.unwrap_or_else(|| Err("inspection did not complete".to_owned())))
        .collect()
}
