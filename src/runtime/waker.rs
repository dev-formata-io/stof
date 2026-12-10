//
// Copyright 2025 Formata, Inc. All rights reserved.
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//    http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.
//

use std::{ops::DerefMut, sync::Arc, time::Duration};
use parking_lot::RwLock;
use crate::model::SId;


/// Wake reference.
/// Will wake when value is true.
pub type WakeRef = Arc<RwLock<bool>>;


/// Helper function for waking a process.
/// Returns true if the process was not yet awake.
///
/// Note: if a waker has an "at" duration, this will override that
/// and wake the process anyways.
///
/// If using this from a tokio runtime (or similar), you'll have to
/// have the runtime in a separate thread so that it can make progress
/// independantly from this runtime loop.
pub fn wake(wref: &WakeRef) -> bool {
    let res = {
        let mut val = wref.write();
        let val = val.deref_mut();
        let res = !*val;
        *val = true;
        res
    };
    if let Some(hook) = *WAKE_HOOK.read() { hook(wake_id(wref)); }
    res
}


/// Told the ID of each wake reference `wake` sets (see `wake_id`), from whichever thread sets it: set by a host that
/// steps a runtime itself (the JavaScript and Python hosts), so a call that's only waiting sleeps until what it waits
/// on is set (or its wake time comes) instead of checking back on a timer.
static WAKE_HOOK: RwLock<Option<fn(usize)>> = parking_lot::const_rwlock(None);


/// Set (or clear) the hook told of each wake reference `wake` sets (one per process: the host's).
pub fn set_wake_hook(hook: Option<fn(usize)>) {
    *WAKE_HOOK.write() = hook;
}


/// A wake reference's ID: the same for every clone of it, while it's alive.
pub fn wake_id(wref: &WakeRef) -> usize {
    Arc::as_ptr(wref) as *const () as usize
}


/// Helper function for resetting a wake value.
/// Returns true if the reset took place.
pub fn reset(wref: &WakeRef) -> bool {
    let mut val = wref.write();
    let val = val.deref_mut();
    let res = *val;
    *val = false;
    res
}


#[derive(Debug, Default)]
/// Waker.
pub struct Waker {
    pub pid: SId,
    pub at: Option<Duration>,
    pub with: WakeRef,
}
impl Waker {
    /// Woken up?
    pub fn woken(&self, dur: &Duration) -> bool {
        if let Some(at) = &self.at {
            if at <= dur { return true; }
        }
        *self.with.read()
    }

    /// Create a function that when called, will notify the waker and wake it up.
    pub fn waker(&self) -> Box<dyn Fn()> {
        let clone = self.with.clone();
        let func = move || { wake(&clone); };
        Box::new(func)
    }
}


#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use super::*;

    static WOKEN: Mutex<Vec<usize>> = Mutex::new(Vec::new());
    fn record(id: usize) { WOKEN.lock().unwrap().push(id); }

    #[test]
    /// The host's hook is told of each wake reference `wake` sets, by an ID every clone shares (`wake_id`), and a
    /// waker's function goes through `wake` too.
    fn wake_tells_the_hook() {
        set_wake_hook(Some(record));
        let wref = WakeRef::default();
        let clone = wref.clone();
        assert!(wake(&clone), "it wasn't awake yet");
        assert!(*wref.read());
        assert_eq!(wake_id(&wref), wake_id(&clone));
        assert!(WOKEN.lock().unwrap().contains(&wake_id(&wref)));

        let waker = Waker::default();
        (waker.waker())();
        assert!(*waker.with.read());
        assert!(WOKEN.lock().unwrap().contains(&wake_id(&waker.with)));
        set_wake_hook(None);
    }
}
