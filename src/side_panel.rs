//! The side panel's two draggable borders: the one beside the document sets
//! its width, and the one between **Outline** and **Properties** divides its
//! height.
//!
//! `workspace.css` owns the defaults and the limits, since both depend on the
//! size of the window. What is kept here is only what the writer asked for.

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Element, KeyboardEvent, PointerEvent};

use crate::{
    i18n::tr,
    preferences::{self, Preferences},
    user_settings::SidePanel,
};

thread_local! {
    /// Shared by the documents open in this window, so that changing tabs
    /// never moves a border.
    static SIZES: ArcRwSignal<SidePanel> = ArcRwSignal::new(preferences::saved_side_panel());
}

#[derive(Clone, Copy)]
pub(crate) struct Sizes {
    chosen: RwSignal<SidePanel>,
    /// An embedded editor leaves its host page's storage alone.
    remembered: bool,
}

pub(crate) fn sizes() -> Sizes {
    let remembered = use_context::<Preferences>().is_some();
    let chosen = if remembered {
        SIZES.with(ArcRwSignal::clone)
    } else {
        ArcRwSignal::new(SidePanel::default())
    };
    Sizes { chosen: chosen.into(), remembered }
}

impl Sizes {
    pub(crate) fn width(self) -> Option<String> {
        self.chosen.get().width.map(|width| format!("{width}px"))
    }

    pub(crate) fn outline(self) -> Option<String> {
        self.chosen.get().outline.map(|share| format!("{share}%"))
    }

    fn set(self, border: Border, size: Option<f64>) {
        // A tenth of a percent is about a pixel.
        let size = size.map(|size| (size.max(0.0) * 10.0).round() / 10.0);
        self.chosen.update(|chosen| match border {
            Border::Width => chosen.width = size,
            Border::Split => chosen.outline = size.map(|size| size.min(100.0)),
        });
    }

    fn save(self) {
        if self.remembered {
            preferences::save_side_panel(self.chosen.get_untracked());
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Border {
    Width,
    Split,
}

impl Border {
    /// Where the pointer is along the direction this border moves.
    fn pointer(self, event: &PointerEvent) -> f64 {
        f64::from(match self {
            Border::Width => event.client_x(),
            Border::Split => event.client_y(),
        })
    }

    /// Where the border is on screen now.
    fn position(self, panel: &Element) -> Option<f64> {
        Some(match self {
            Border::Width => panel.get_bounding_client_rect().left(),
            Border::Split => {
                panel.query_selector(".dock-outline").ok()??.get_bounding_client_rect().bottom()
            }
        })
    }

    /// The size that puts the border at a position.
    fn size_at(self, panel: &Element, position: f64) -> f64 {
        let panel = panel.get_bounding_client_rect();
        match self {
            Border::Width => panel.right() - position,
            Border::Split => (position - panel.top()) / panel.height().max(1.0) * 100.0,
        }
    }

    /// How far a key moves the border, in pixels.
    fn step(self, key: &str) -> Option<f64> {
        match (self, key) {
            (Border::Width, "ArrowLeft") | (Border::Split, "ArrowUp") => Some(-24.0),
            (Border::Width, "ArrowRight") | (Border::Split, "ArrowDown") => Some(24.0),
            _ => None,
        }
    }
}

/// The size on screen, which the limits may have kept from what was asked.
fn shown(border: Border, panel: &Element) -> Option<f64> {
    Some(border.size_at(panel, border.position(panel)?))
}

/// What the border divides. The panel can have tabs above the part with
/// **Outline** and **Properties**.
fn panel(handle: NodeRef<leptos::html::Div>, border: Border) -> Option<Element> {
    let part = match border {
        Border::Width => ".selection-dock",
        Border::Split => ".dock-tab",
    };
    handle.get_untracked()?.closest(part).ok().flatten()
}

/// A border that can be dragged, or moved with the arrow keys. Double-click
/// or press Home to go back to the default.
#[component]
pub(crate) fn Resizer(sizes: Sizes, border: Border) -> impl IntoView {
    let handle = NodeRef::<leptos::html::Div>::new();
    // How far from the border it was grabbed, so it doesn't jump.
    let grabbed = RwSignal::new(None::<f64>);
    let moved = StoredValue::new(false);
    let value = RwSignal::new(None::<f64>);
    // The limits apply when the new style does, so read the size after that.
    let measure = move |then: fn(Sizes, Border, f64)| {
        request_animation_frame(move || {
            if let Some(size) = panel(handle, border).and_then(|panel| shown(border, &panel)) {
                value.set(Some(size));
                then(sizes, border, size);
            }
        });
    };
    let keep = |sizes: Sizes, border, size| {
        sizes.set(border, Some(size));
        sizes.save();
    };
    let reset = move || {
        sizes.set(border, None);
        sizes.save();
        measure(|_, _, _| ());
    };
    let drop = move |_: PointerEvent| {
        if grabbed.get_untracked().is_some() {
            grabbed.set(None);
            if moved.get_value() {
                measure(keep);
            }
        }
    };
    let (class, orientation, label) = match border {
        Border::Width => ("dock-resizer dock-width-resizer", "vertical", "Resize side panel"),
        Border::Split => ("dock-resizer dock-split-resizer", "horizontal", "Resize Outline and Properties"),
    };
    view! {
        <div class=class role="separator" tabindex="0" node_ref=handle
            class:dragging=move || grabbed.get().is_some()
            aria-orientation=orientation aria-label=tr(label) title=tr("Drag to resize. Double-click to reset.")
            aria-valuenow=move || value.get().map(|size| size.round().to_string())
            aria-valuetext=move || value.get().map(|size| match border {
                Border::Width => format!("{size:.0} px"),
                Border::Split => format!("{size:.0} %"),
            })
            on:focus=move |_| measure(|_, _, _| ())
            // Dragging must not take the caret out of the document.
            on:mousedown=|event| event.prevent_default()
            on:pointerdown=move |event: PointerEvent| {
                if event.button() != 0 {
                    return;
                }
                if let Some(position) = panel(handle, border).and_then(|panel| border.position(&panel)) {
                    // Without capture, the document's frame would take the pointer.
                    if let Some(target) = event.current_target() {
                        let _ = target.unchecked_into::<Element>().set_pointer_capture(event.pointer_id());
                    }
                    moved.set_value(false);
                    grabbed.set(Some(border.pointer(&event) - position));
                }
            }
            on:pointermove=move |event: PointerEvent| {
                if let Some(offset) = grabbed.get_untracked()
                    && let Some(panel) = panel(handle, border)
                {
                    moved.set_value(true);
                    sizes.set(border, Some(border.size_at(&panel, border.pointer(&event) - offset)));
                }
            }
            on:pointerup=drop
            on:pointercancel=drop
            on:dblclick=move |_| reset()
            on:keydown=move |event: KeyboardEvent| {
                let key = event.key();
                if key == "Home" {
                    event.prevent_default();
                    reset();
                } else if let Some(step) = border.step(&key)
                    && let Some(panel) = panel(handle, border)
                    && let Some(position) = border.position(&panel)
                {
                    event.prevent_default();
                    sizes.set(border, Some(border.size_at(&panel, position + step)));
                    measure(keep);
                }
            }
        ></div>
    }
}
