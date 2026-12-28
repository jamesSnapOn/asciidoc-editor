//! Hears what happens on a page in a frame.

use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{Event, EventTarget};

/// Hears events for as long as it is kept.
pub(super) struct Listener {
    target: EventTarget,
    event: &'static str,
    act: Closure<dyn FnMut(Event)>,
}

impl Listener {
    /// Hears them on their way down, because a picture tells only itself that
    /// it has come in.
    pub(super) fn new(
        target: &EventTarget,
        event: &'static str,
        act: impl FnMut(Event) + 'static,
    ) -> Self {
        let act = Closure::new(act);
        let _ = target.add_event_listener_with_callback_and_bool(
            event,
            act.as_ref().unchecked_ref(),
            true,
        );
        Self {
            target: target.clone(),
            event,
            act,
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.target.remove_event_listener_with_callback_and_bool(
            self.event,
            self.act.as_ref().unchecked_ref(),
            true,
        );
    }
}
