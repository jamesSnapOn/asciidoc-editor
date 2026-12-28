//! Coordinate saved revisions between editors in one desktop workspace.
//! A browser folder grant has a distinct scope even when paths coincide.
use crate::{i18n, project::Reply};
use leptos::prelude::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::task::{Poll, Waker};

/// How often a text is saved again because it changed during the save.
pub(crate) const TRIES: usize = 5;
pub(crate) const STILL_CHANGING: &str = "The text changed again while it was being saved. Try again.";
const NOT_SAVABLE: &str = "This document can't be saved in the project.";

/// Hears of a file that has another text now: its path, the revision that the
/// text replaced, its own revision, and the text. False when the editor goes on
/// showing another text of that file, because it has unsaved changes there or
/// never had the one that was replaced.
pub(crate) type Listener = Rc<dyn Fn(&str, &str, &str, &str) -> bool>;
thread_local! {
    static TABS: RefCell<BTreeMap<String, Open>> = RefCell::default();
}

struct Open {
    scope: String,
    text: OpenText,
    notify: Option<Listener>,
    news: Option<Rc<dyn Fn(News)>>,
}

/// What one tab tells the others in its workspace.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum News {
    /// The files in the folder can be others than the open documents show,
    /// because the project is back at its own versions.
    WentBack,
    /// A document that is out of sight has this to say to the writer. The one
    /// on show says it instead. True when it stays while the writer types.
    Said(String, bool),
    /// A tab has unsaved text now, or has none any more.
    Unsaved,
    /// This file was restored, but the tab still shows another text of it.
    Older(String),
    /// These pictures were restored. Each has its new revision.
    Pictures(BTreeMap<String, String>),
    /// The project has this name now.
    Named(String),
}

/// Tells every tab in `scope` but the one called `from`.
fn tell(scope: &str, from: &str, news: News) {
    let others: Vec<_> = TABS.with_borrow(|tabs| {
        let others = tabs
            .iter()
            .filter(|(id, tab)| *id != from && tab.scope == scope);
        others.filter_map(|(_, tab)| tab.news.clone()).collect()
    });
    others.iter().for_each(|listener| listener(news.clone()));
}

/// The text that an editor holds: its document and the edits in included files.
#[derive(Clone)]
pub(crate) struct OpenText {
    pub held: Rc<dyn Fn() -> Held>,
    /// Saves all of it. An error names the file that couldn't be saved.
    pub save: Rc<dyn Fn() -> Reply<'static, ()>>,
}

/// What an editor holds at one moment. The default is for an editor that is
/// closed.
#[derive(Default)]
pub(crate) struct Held {
    pub document: String,
    /// The document has text that isn't saved.
    pub changed: bool,
    /// The document is just being saved.
    pub saving: bool,
    /// The document is a single file that isn't part of the project.
    pub loose: bool,
    /// An included file with text that isn't saved, or is just being saved.
    pub included: Option<String>,
}

impl Held {
    /// The first file that the project doesn't have the text of yet.
    pub fn unsaved(self) -> Option<String> {
        let document = self.saving || self.changed && !self.loose;
        self.included.or(document.then_some(self.document))
    }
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

    /// Every editor in a tab does this before it can `listen`.
    pub fn register(&self, text: OpenText) {
        let id = self.id.clone();
        TABS.with_borrow_mut(|tabs| {
            let scope = self.scope.clone();
            tabs.insert(
                id.clone(),
                Open {
                    scope,
                    text,
                    notify: None,
                    news: None,
                },
            );
        });
        on_cleanup(move || {
            // What it held is dropped after the list is free again.
            let closed = TABS.with_borrow_mut(|tabs| tabs.remove(&id));
            if let Some(closed) = closed {
                tell(&closed.scope, &id, News::Unsaved);
            }
        });
    }

    pub fn listen(&self, listener: Listener) {
        TABS.with_borrow_mut(|tabs| {
            if let Some(tab) = tabs.get_mut(&self.id) {
                tab.notify = Some(listener);
            }
        });
    }

    pub fn saved(&self, path: &str, previous: &str, revision: &str, text: &str) {
        TABS.with_borrow(|tabs| {
            for (id, tab) in tabs {
                if id != &self.id
                    && tab.scope == self.scope
                    && let Some(notify) = &tab.notify
                {
                    notify(path, previous, revision, text);
                }
            }
        });
    }

    /// Tells every tab of the workspace, also this one, that a file has the text
    /// of an older version again. False when this tab still shows another text.
    /// Any other tab with another text is told so.
    pub fn restored(&self, path: &str, previous: &str, revision: &str, text: &str) -> bool {
        let tabs: Vec<_> = TABS.with_borrow(|tabs| {
            let tabs = tabs.iter().filter(|(_, tab)| tab.scope == self.scope);
            tabs.map(|(id, tab)| (*id == self.id, tab.notify.clone(), tab.news.clone()))
                .collect()
        });
        let mut shown = true;
        for (own, notify, news) in tabs {
            if notify.is_none_or(|notify| notify(path, previous, revision, text)) {
                continue;
            }
            if own {
                shown = false;
            } else if let Some(news) = news {
                news(News::Older(path.to_owned()));
            }
        }
        shown
    }

    /// Hears what the other tabs `tell`.
    pub fn on_news(&self, listener: impl Fn(News) + 'static) {
        TABS.with_borrow_mut(|tabs| {
            if let Some(tab) = tabs.get_mut(&self.id) {
                tab.news = Some(Rc::new(listener));
            }
        });
    }

    /// Tells every other tab in this workspace.
    pub fn tell(&self, news: News) {
        tell(&self.scope, &self.id, news);
    }

    /// True when a tab in this workspace has text that the project doesn't have
    /// yet. A single file that isn't part of the project doesn't count.
    pub fn has_unsaved(&self) -> bool {
        TABS.with_borrow(|tabs| {
            let mut tabs = tabs.values().filter(|tab| tab.scope == self.scope);
            tabs.any(|tab| (tab.text.held)().unsaved().is_some())
        })
    }

    /// Saves the text of every tab in this workspace, one after another, and
    /// stops at the first that can't be saved. Succeeds only when no open tab
    /// has unsaved text at that moment, so also not when the writer goes on
    /// typing in a tab that was saved before the others. A single file that
    /// isn't part of the project is left alone and keeps its unsaved text.
    pub fn save_all(&self) -> Reply<'static, ()> {
        let scope = self.scope.clone();
        let open = move || -> Vec<OpenText> {
            TABS.with_borrow(|tabs| {
                let tabs = tabs.values().filter(|tab| tab.scope == scope);
                tabs.map(|tab| tab.text.clone()).collect()
            })
        };
        Box::pin(async move {
            for _ in 0..TRIES {
                for text in open() {
                    if (text.held)().unsaved().is_some() {
                        (text.save)().await?;
                    }
                }
                if open().iter().all(|text| (text.held)().unsaved().is_none()) {
                    return Ok(());
                }
            }
            let left = open().iter().find_map(|text| (text.held)().unsaved());
            left.map_or(Ok(()), |name| Err(about(&name, STILL_CHANGING)))
        })
    }
}

/// Saves until the editor holds nothing unsaved. `included` and `document` start
/// one save, or answer `None` when they can't.
pub(crate) async fn save_rest(
    saving: Saving,
    held: impl Fn() -> Held,
    included: impl Fn() -> Option<Reply<'static, ()>>,
    document: impl Fn() -> Option<Reply<'static, ()>>,
) -> Result<(), String> {
    for _ in 0..TRIES {
        // A save that is under way can have an older text.
        saving.finished().await;
        let held = held();
        let save = if held.included.is_some() {
            &included as &dyn Fn() -> _
        } else {
            &document
        };
        let Some(name) = held.unsaved() else {
            return Ok(());
        };
        save().ok_or_else(|| about(&name, NOT_SAVABLE))?.await?;
    }
    saving.finished().await;
    held()
        .unsaved()
        .map_or(Ok(()), |name| Err(about(&name, STILL_CHANGING)))
}

/// Names the document that `reason` is about.
pub(crate) fn about(document: &str, reason: &str) -> String {
    format!("{document}. {}", i18n::message(reason))
}

/// The saves of one editor that are under way, so that others can wait for them.
#[derive(Clone, Default)]
pub(crate) struct Saving(Rc<RefCell<(usize, Vec<Waker>)>>);

impl Saving {
    /// The save lasts until the answer is dropped.
    pub fn begin(&self) -> UnderWay {
        self.0.borrow_mut().0 += 1;
        UnderWay(self.clone())
    }

    async fn finished(&self) {
        std::future::poll_fn(|context| {
            let (count, waiting) = &mut *self.0.borrow_mut();
            if *count == 0 {
                return Poll::Ready(());
            }
            waiting.push(context.waker().clone());
            Poll::Pending
        })
        .await;
    }
}

pub(crate) struct UnderWay(Saving);

impl Drop for UnderWay {
    fn drop(&mut self) {
        let waiting = {
            let (count, waiting) = &mut *self.0.0.borrow_mut();
            *count -= 1;
            std::mem::take(waiting)
        };
        waiting.into_iter().for_each(Waker::wake);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, task::Context};

    const REFUSED: &str = "The project file changed on disk.";

    /// An editor whose text and saved text are numbers.
    #[derive(Clone, Default)]
    struct Editor {
        name: &'static str,
        text: Rc<Cell<u32>>,
        disk: Rc<Cell<u32>>,
        closed: Rc<Cell<bool>>,
        refuses: Rc<Cell<bool>>,
        loose: Rc<Cell<bool>>,
        saving: Saving,
        busy: Rc<Cell<bool>>,
        /// Set by the test to let a save go on.
        answer: Rc<Cell<bool>>,
        log: Rc<RefCell<Vec<String>>>,
    }

    impl Editor {
        fn new(name: &'static str, log: &Rc<RefCell<Vec<String>>>) -> Self {
            let editor = Self {
                name,
                log: log.clone(),
                ..Self::default()
            };
            editor.answer.set(true);
            editor
        }

        fn held(&self) -> Held {
            if self.closed.get() {
                return Held::default();
            }
            Held {
                document: self.name.to_owned(),
                changed: self.text != self.disk,
                saving: self.busy.get(),
                loose: self.loose.get(),
                included: None,
            }
        }

        /// What a click on the save button starts.
        fn start(&self) -> Reply<'static, ()> {
            assert!(!self.busy.replace(true), "two saves at once");
            let (editor, under_way) = (self.clone(), self.saving.begin());
            let text = self.text.get();
            Box::pin(async move {
                let _under_way = under_way;
                std::future::poll_fn(|_| {
                    if editor.answer.get() {
                        Poll::Ready(())
                    } else {
                        Poll::Pending
                    }
                })
                .await;
                editor.busy.set(false);
                if editor.closed.get() {
                    return Ok(());
                }
                if editor.refuses.get() {
                    return Err(about(editor.name, REFUSED));
                }
                editor
                    .log
                    .borrow_mut()
                    .push(format!("{} {text}", editor.name));
                editor.disk.set(text);
                Ok(())
            })
        }

        fn save(&self) -> Reply<'static, ()> {
            let (named, started) = (self.clone(), self.clone());
            Box::pin(save_rest(
                self.saving.clone(),
                move || named.held(),
                || unreachable!(),
                move || Some(started.start()),
            ))
        }

        fn open(&self, scope: &str) -> Tab {
            let tab = Tab {
                id: self.name.to_owned(),
                scope: scope.to_owned(),
            };
            let (named, saved) = (self.clone(), self.clone());
            tab.register(OpenText {
                held: Rc::new(move || named.held()),
                save: Rc::new(move || saved.save()),
            });
            tab
        }
    }

    fn look<T>(future: &mut Reply<'static, T>) -> Poll<Result<T, String>> {
        future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
    }

    #[test]
    fn saves_every_tab_of_its_own_workspace() {
        let log = Rc::default();
        let [a, b, c, other] =
            ["a.adoc", "b.txt", "c.asc", "other.ad"].map(|n| Editor::new(n, &log));
        let tab = a.open("project");
        b.open("project");
        c.open("project");
        other.open("folder");
        a.text.set(1);
        c.text.set(3);
        other.text.set(4);
        assert_eq!(look(&mut tab.save_all()), Poll::Ready(Ok(())));
        assert_eq!(*log.borrow(), ["a.adoc 1", "c.asc 3"]);
        assert_eq!(other.disk.get(), 0);
    }

    #[test]
    fn stops_at_the_first_that_cannot_be_saved() {
        let log = Rc::default();
        let [a, b, c] = ["a.adoc", "b.txt", "c.asc"].map(|name| Editor::new(name, &log));
        let tab = c.open("project");
        a.open("project");
        b.open("project");
        for editor in [&a, &b, &c] {
            editor.text.set(1);
        }
        b.refuses.set(true);
        let refused = Err("b.txt. The project file changed on disk.".to_owned());
        assert_eq!(look(&mut tab.save_all()), Poll::Ready(refused));
        assert_eq!(*log.borrow(), ["a.adoc 1"]);
        assert!(c.held().changed);
    }

    #[test]
    fn a_file_outside_the_project_is_left_alone() {
        let log = Rc::default();
        let [a, loose, c] = ["a.adoc", "b.txt", "c.asc"].map(|name| Editor::new(name, &log));
        let tab = a.open("project");
        loose.open("project");
        c.open("project");
        loose.loose.set(true);
        loose.text.set(1);
        assert_eq!(look(&mut tab.save_all()), Poll::Ready(Ok(())));
        a.text.set(1);
        c.text.set(1);
        assert_eq!(look(&mut tab.save_all()), Poll::Ready(Ok(())));
        assert_eq!(*log.borrow(), ["a.adoc 1", "c.asc 1"]);
        assert!(loose.held().changed);
        // The project's own document is still being saved in that tab.
        loose.answer.set(false);
        let mut clicked = loose.start();
        let mut all = tab.save_all();
        assert!(look(&mut clicked).is_pending() && look(&mut all).is_pending());
        loose.answer.set(true);
        assert_eq!(look(&mut clicked), Poll::Ready(Ok(())));
        drop(clicked);
        assert_eq!(look(&mut all), Poll::Ready(Ok(())));
    }

    #[test]
    fn included_files_are_saved_before_the_document() {
        let log = Rc::default();
        let [guide, part] = ["guide.adoc", "part.txt"].map(|name| Editor::new(name, &log));
        let save = |goes_on: bool| -> Reply<'static, ()> {
            let ([guide, part], [first, second]) =
                ([guide.clone(), part.clone()], [part.clone(), guide.clone()]);
            Box::pin(save_rest(
                Saving::default(),
                move || Held {
                    included: part.held().changed.then(|| part.name.to_owned()),
                    ..guide.held()
                },
                move || {
                    let save = first.start();
                    if goes_on {
                        first.text.set(first.text.get() + 1);
                    }
                    Some(save)
                },
                move || Some(second.start()),
            ))
        };
        guide.text.set(1);
        part.text.set(1);
        assert_eq!(look(&mut save(false)), Poll::Ready(Ok(())));
        assert_eq!(*log.borrow(), ["part.txt 1", "guide.adoc 1"]);
        part.text.set(2);
        let changing = Err(format!("part.txt. {STILL_CHANGING}"));
        assert_eq!(look(&mut save(true)), Poll::Ready(changing));
    }

    #[test]
    fn a_text_that_cannot_be_saved_is_named() {
        let held = |included: Option<&str>| {
            let included = included.map(str::to_owned);
            move || Held {
                document: "guide.adoc".into(),
                changed: true,
                included: included.clone(),
                ..Held::default()
            }
        };
        for (included, name) in [(None, "guide.adoc"), (Some("part.txt"), "part.txt")] {
            let mut save: Reply<'static, ()> = Box::pin(save_rest(
                Saving::default(),
                held(included),
                || None,
                || None,
            ));
            let refused = Err(format!("{name}. {NOT_SAVABLE}"));
            assert_eq!(look(&mut save), Poll::Ready(refused));
        }
    }

    #[test]
    fn text_typed_during_a_save_is_saved_too() {
        let log = Rc::default();
        let [a, b] = ["a.adoc", "b.txt"].map(|name| Editor::new(name, &log));
        let tab = a.open("project");
        b.open("project");
        a.text.set(1);
        b.text.set(1);
        a.answer.set(false);
        b.answer.set(false);
        let mut all = tab.save_all();
        assert!(look(&mut all).is_pending());
        // While it is saved itself.
        a.text.set(2);
        a.answer.set(true);
        assert!(look(&mut all).is_pending());
        assert_eq!(*log.borrow(), ["a.adoc 1", "a.adoc 2"]);
        // And while another one is.
        a.text.set(3);
        b.answer.set(true);
        assert_eq!(look(&mut all), Poll::Ready(Ok(())));
        assert_eq!(
            *log.borrow(),
            ["a.adoc 1", "a.adoc 2", "b.txt 1", "a.adoc 3"]
        );
    }

    #[test]
    fn a_text_that_never_rests_is_not_called_saved() {
        let log = Rc::default();
        let a = Editor::new("a.adoc", &log);
        let (named, typing) = (a.clone(), a.clone());
        a.text.set(1);
        let mut save: Reply<'static, ()> = Box::pin(save_rest(
            a.saving.clone(),
            move || named.held(),
            || unreachable!(),
            move || {
                let save = typing.start();
                typing.text.set(typing.text.get() + 1);
                Some(save)
            },
        ));
        let changing = Err(format!("a.adoc. {STILL_CHANGING}"));
        assert_eq!(look(&mut save), Poll::Ready(changing));
        assert_eq!(log.borrow().len(), TRIES);
    }

    #[test]
    fn waits_for_a_save_that_a_button_started() {
        let log = Rc::default();
        let a = Editor::new("a.adoc", &log);
        let tab = a.open("project");
        a.answer.set(false);
        a.text.set(1);
        let mut clicked = a.start();
        assert!(look(&mut clicked).is_pending());
        // Undone again: the file still gets the text of the click.
        a.text.set(0);
        let mut all = tab.save_all();
        assert!(look(&mut all).is_pending());
        a.answer.set(true);
        assert!(look(&mut all).is_pending());
        assert_eq!(look(&mut clicked), Poll::Ready(Ok(())));
        drop(clicked);
        assert_eq!(look(&mut all), Poll::Ready(Ok(())));
        assert_eq!(*log.borrow(), ["a.adoc 1", "a.adoc 0"]);
    }

    #[test]
    fn a_tab_that_is_closed_meanwhile_is_no_error() {
        let log = Rc::default();
        let [a, b] = ["a.adoc", "b.txt"].map(|name| Editor::new(name, &log));
        let owner = Owner::new();
        owner.with(|| a.open("project"));
        let tab = b.open("project");
        a.text.set(1);
        b.text.set(1);
        a.answer.set(false);
        a.refuses.set(true);
        let mut all = tab.save_all();
        assert!(look(&mut all).is_pending());
        a.closed.set(true);
        owner.cleanup();
        a.answer.set(true);
        assert_eq!(look(&mut all), Poll::Ready(Ok(())));
        assert_eq!(*log.borrow(), ["b.txt 1"]);
        TABS.with_borrow(|tabs| assert!(tabs.keys().eq(["b.txt"])));
    }

    #[test]
    fn a_save_reaches_only_the_tabs_that_listen() {
        let log = Rc::default();
        let [a, b, c] = ["a.adoc", "b.txt", "c.asc"].map(|name| Editor::new(name, &log));
        let tab = a.open("project");
        let listening = b.open("project");
        c.open("project");
        let heard = Rc::new(RefCell::new(Vec::new()));
        for tab in [&tab, &listening] {
            let (heard, id) = (heard.clone(), tab.id.clone());
            tab.listen(Rc::new(move |path, _, _, text| {
                heard.borrow_mut().push(format!("{id}: {path} {text}"));
                true
            }));
        }
        tab.saved("shared.ad", "1", "2", "New.");
        assert_eq!(*heard.borrow(), ["b.txt: shared.ad New."]);
    }

    #[test]
    fn every_tab_hears_of_a_restored_text() {
        let log = Rc::default();
        let [a, b, c, other] =
            ["a.adoc", "b.txt", "c.asc", "other.ad"].map(|name| Editor::new(name, &log));
        let tab = a.open("project");
        let heard = Rc::new(RefCell::new(Vec::new()));
        // `b` has an unsaved change in one file, and this tab in another.
        for (tab, own) in [
            (tab.clone(), "mine.ad"),
            (b.open("project"), "theirs.ad"),
            (c.open("project"), ""),
            (other.open("folder"), ""),
        ] {
            let (told, id) = (heard.clone(), tab.id.clone());
            tab.listen(Rc::new(move |path, previous, revision, _| {
                let line = format!("{id}: {path} {previous} {revision}");
                told.borrow_mut().push(line);
                path != own
            }));
            let (told, id) = (heard.clone(), tab.id.clone());
            // It can ask what the tabs hold, as an editor does.
            let asks = tab.clone();
            tab.on_news(move |news| {
                asks.has_unsaved();
                told.borrow_mut().push(format!("{id}: {news:?}"));
            });
        }
        assert!(tab.restored("x.ad", "1", "2", "Old."));
        let all = ["a.adoc: x.ad 1 2", "b.txt: x.ad 1 2", "c.asc: x.ad 1 2"];
        assert_eq!(heard.take(), all);
        assert!(!tab.restored("mine.ad", "1", "2", "Old."));
        assert_eq!(heard.take().len(), 3);
        assert!(tab.restored("theirs.ad", "1", "2", "Old."));
        assert_eq!(heard.borrow()[2], "b.txt: Older(\"theirs.ad\")");
    }

    #[test]
    fn the_other_tabs_of_the_project_hear_the_news() {
        let log = Rc::default();
        let [a, b, c, other] =
            ["a.adoc", "b.txt", "c.asc", "other.ad"].map(|name| Editor::new(name, &log));
        let tab = a.open("project");
        let heard = Rc::new(RefCell::new(Vec::new()));
        for tab in [tab.clone(), b.open("project"), other.open("folder")] {
            let (heard, id) = (heard.clone(), tab.id.clone());
            tab.on_news(move |news| heard.borrow_mut().push((id.clone(), news)));
        }
        let owner = Owner::new();
        owner.with(|| c.open("project"));
        tab.tell(News::WentBack);
        assert_eq!(heard.take(), [("b.txt".to_owned(), News::WentBack)]);
        // A tab that closes takes its unsaved text with it.
        owner.cleanup();
        let ids = ["a.adoc", "b.txt"].map(|id| (id.to_owned(), News::Unsaved));
        assert_eq!(heard.take(), ids);
    }

    #[test]
    fn unsaved_text_of_the_project_is_found_in_every_tab() {
        let log = Rc::default();
        let [a, b, other] = ["a.adoc", "b.txt", "other.ad"].map(|name| Editor::new(name, &log));
        let tab = a.open("project");
        b.open("project");
        other.open("folder");
        other.text.set(1);
        assert!(!tab.has_unsaved());
        b.text.set(1);
        assert!(tab.has_unsaved());
        b.loose.set(true);
        assert!(!tab.has_unsaved());
        // The file still gets the text of a save that is under way.
        b.busy.set(true);
        assert!(tab.has_unsaved());
    }
}
