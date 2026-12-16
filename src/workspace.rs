//! Coordinate saved revisions between editors in one desktop workspace.
//! A browser folder grant has a distinct scope even when paths coincide.
use leptos::prelude::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

type Listener = Rc<dyn Fn(&str, &str, &str, &str)>;
thread_local! {
    static TABS: RefCell<BTreeMap<String, (String, Listener)>> = RefCell::default();
}

#[derive(Clone)]
pub(crate) struct Tab {
    id: String,
    scope: String,
}

impl Tab {
    pub fn install(host: &web_sys::HtmlElement) {
        if let Some(scope) = host.get_attribute("data-workspace-scope") {
            provide_context(Self {
                id: host.id(),
                scope,
            });
        }
    }

    pub fn listen(&self, listener: impl Fn(&str, &str, &str, &str) + 'static) {
        let id = self.id.clone();
        TABS.with_borrow_mut(|tabs| {
            tabs.insert(id.clone(), (self.scope.clone(), Rc::new(listener)));
        });
        on_cleanup(move || {
            TABS.with_borrow_mut(|tabs| {
                tabs.remove(&id);
            });
        });
    }

    pub fn saved(&self, path: &str, previous: &str, revision: &str, text: &str) {
        TABS.with_borrow(|tabs| {
            for (id, (scope, notify)) in tabs {
                if id != &self.id && scope == &self.scope {
                    notify(path, previous, revision, text);
                }
            }
        });
    }
}
