//! A new message invalidates older bridge requests. Only the last input timestamp is read.
use std::{cell::Cell, sync::Mutex};

#[derive(Default)]
struct Lease {
    epoch: u64,
    tick: Option<u32>,
}
impl Lease {
    fn stopped(&self, epoch: u64, tick: Option<u32>) -> bool {
        self.epoch != epoch || tick.is_none() || self.tick != tick
    }
}
static LEASE: Mutex<Lease> = Mutex::new(Lease {
    epoch: 0,
    tick: None,
});
thread_local! { static REQUEST: Cell<u64> = const {Cell::new(0)}; }
pub fn begin() -> u64 {
    let mut lease = LEASE.lock().unwrap();
    lease.epoch += 1;
    lease.tick = crate::desktop::last_input_tick();
    lease.epoch
}
pub fn current(epoch: u64) -> bool {
    LEASE.lock().unwrap().epoch == epoch
}
pub fn enter(epoch: u64) {
    REQUEST.set(epoch)
}
pub fn superseded() -> bool {
    REQUEST.get() != 0 && !current(REQUEST.get())
}
pub fn stopped() -> bool {
    LEASE
        .lock()
        .unwrap()
        .stopped(REQUEST.get(), crate::desktop::last_input_tick())
}
#[cfg(target_os = "windows")]
pub fn acknowledge_input() {
    let mut lease = LEASE.lock().unwrap();
    if lease.epoch == REQUEST.get() {
        lease.tick = crate::desktop::last_input_tick();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn control_requires_the_same_turn_and_no_new_input() {
        let lease = Lease {
            epoch: 5,
            tick: Some(42),
        };
        assert!(!lease.stopped(5, Some(42)));
        assert!(lease.stopped(4, Some(42)));
        assert!(lease.stopped(5, Some(43)));
        assert!(lease.stopped(5, None));
    }
}
