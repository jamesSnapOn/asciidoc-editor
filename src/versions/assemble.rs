//! A document with everything it includes, as it is now or as it was in a
//! version, and the files it is made of.

use super::{Version, Versions};
use crate::{
    include_edit::compose::Composition,
    line_ends, media_properties,
    preview_variant::{self, Overrides},
    project::{IncludedResource, Reader, Reply, Resources},
    project_images,
    render::{self, Preview},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

/// How many files are read at the same time for a page. A browser sends no more
/// requests than this to one address.
const READ_AT_ONCE: usize = 6;

/// Which state of the project a page shows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Side {
    Now,
    Version(Version),
}

pub(crate) struct Assembled {
    pub preview: Preview,
    pub composition: Composition,
    /// The text of the document itself, with the line ends the editor uses.
    pub source: String,
    /// The document first, then its included files in reading order.
    pub documents: Vec<String>,
    /// The project files of its pictures, video and sound. They needn't exist.
    pub pictures: Vec<String>,
    /// Some included files aren't shown where the document includes them. They
    /// can't be read, or the files include each other in a circle, also through
    /// the document itself. A plain circle that the parser ends after 64 levels
    /// doesn't count.
    pub incomplete: bool,
}

/// What came of drawing one side.
pub(crate) enum Outcome {
    Ready(Box<Assembled>),
    /// The version has no such document. It was made or renamed later.
    NotThere,
    /// Why the document can't be shown, for the writer.
    Failed(String),
}

/// The open document with its unsaved text.
pub(crate) struct Now {
    document: String,
    source: String,
    resources: Resources,
}

impl Now {
    /// `source` is the text in the editor, and `edits` has the included files
    /// that were changed on its page. Later changes don't show here.
    pub fn new(
        resources: &Resources,
        document: String,
        source: String,
        edits: Option<&Composition>,
    ) -> Self {
        let edits = edits.map(Composition::pending_saves).unwrap_or_default();
        let mut texts: BTreeMap<String, String> = edits
            .into_iter()
            .map(|(path, _, text)| (path, text))
            .collect();
        texts.insert(document.clone(), source.clone());
        let files = resources.reader.clone();
        Self {
            document,
            source,
            resources: Resources::reading(Rc::new(Unsaved { files, texts })),
        }
    }
}

/// Puts unsaved text in the place of the files in the folder.
struct Unsaved {
    files: Rc<dyn Reader>,
    texts: BTreeMap<String, String>,
}

impl Reader for Unsaved {
    fn read<'a>(&'a self, owner: &'a str, target: &'a str) -> Reply<'a, IncludedResource> {
        Box::pin(async move {
            // Only the project knows which file a target leads to.
            let mut file = self.files.read(owner, target).await?;
            file.revision = None;
            if let Some(text) = self.texts.get(&file.document) {
                file.source.clone_from(text);
            }
            Ok(file)
        })
    }
}

/// Draws the open document as it is on `side`. `overrides` are the settings
/// from **Preview variant…**; give both sides of a comparison the same ones.
/// `None` once `current` says that nobody waits for the page any more.
pub(crate) async fn assemble_side(
    side: &Side,
    versions: &dyn Versions,
    now: &Now,
    overrides: &Overrides,
    current: impl Fn() -> bool,
) -> Option<Outcome> {
    let assembled = match side {
        Side::Now => {
            let source = now.source.clone();
            assemble(&now.resources, &now.document, source, overrides, current).await?
        }
        Side::Version(version) => {
            let resources = Resources::reading(versions.reader(&version.id));
            let file = resources.read("", &now.document).await;
            if !current() {
                return None;
            }
            let file = match file {
                Ok(file) => file,
                Err(reason) => {
                    let document = std::slice::from_ref(&now.document);
                    let there = versions.pictures(Some(&version.id), document).await;
                    if !current() {
                        return None;
                    }
                    let missing =
                        there.is_ok_and(|files| matches!(files.get(&now.document), Some(None)));
                    return Some(if missing {
                        Outcome::NotThere
                    } else {
                        Outcome::Failed(reason)
                    });
                }
            };
            // The version can have the name in other letters.
            assemble(&resources, &file.document, file.source, overrides, current).await?
        }
    };
    Some(Outcome::Ready(Box::new(assembled)))
}

/// Draws the document `root` with the text `source`, and reads what it
/// includes through `resources`. The page is only for looking at.
/// `None` once `current` says that nobody waits for it any more.
pub(crate) async fn assemble(
    resources: &Resources,
    root: &str,
    source: String,
    overrides: &Overrides,
    current: impl Fn() -> bool,
) -> Option<Assembled> {
    let source = line_ends::for_editor(source);
    let composition = Composition::new(root.to_owned());
    let (preview, incomplete) = composition
        .assembled(resources, &source, false, overrides, READ_AT_ONCE, current)
        .await?;
    Some(Assembled {
        documents: composition.documents(),
        pictures: pictures(&composition, root, &source, overrides),
        preview,
        composition,
        source,
        incomplete,
    })
}

fn pictures(
    composition: &Composition,
    root: &str,
    source: &str,
    overrides: &Overrides,
) -> Vec<String> {
    let options = preview_variant::configure(render::preview_options(), overrides);
    let options = composition.options(options, source).catalog_assets(true);
    let document = asciidoc_html5::load_with(source, &options);
    let files: BTreeSet<String> = media_properties::addresses(&document)
        .iter()
        .filter_map(|address| project_images::file_at(root, address))
        .collect();
    files.into_iter().collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::{Page, Restored, Status, Uses};
    use super::*;
    use crate::user_settings::Writer;
    use std::{
        cell::{Cell, RefCell},
        task::{Context, Poll, Waker},
    };

    /// Runs a future whose parts are never waited for longer than one look.
    pub(crate) fn finish<T>(future: impl Future<Output = T>) -> T {
        let mut future = Box::pin(future);
        for _ in 0..1000 {
            if let Poll::Ready(answer) = future
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
            {
                return answer;
            }
        }
        panic!("it never finished");
    }

    /// Answers at the second look, as a service does.
    async fn later() {
        let mut waited = false;
        std::future::poll_fn(|_| {
            if std::mem::replace(&mut waited, true) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }

    #[derive(Clone, Default)]
    pub(crate) struct Folder {
        pub(crate) files: BTreeMap<String, String>,
        reads: Rc<RefCell<Vec<String>>>,
        open: Rc<Cell<usize>>,
        most_open: Rc<Cell<usize>>,
    }

    impl Folder {
        pub(crate) fn new(files: &[(&str, &str)]) -> Self {
            let files = files
                .iter()
                .map(|(name, text)| (name.to_string(), text.to_string()));
            Self {
                files: files.collect(),
                ..Self::default()
            }
        }
    }

    impl Reader for Folder {
        fn read<'a>(&'a self, owner: &'a str, target: &'a str) -> Reply<'a, IncludedResource> {
            Box::pin(async move {
                let path = project_images::file_at(owner, target).ok_or("outside")?;
                self.reads.borrow_mut().push(path.clone());
                self.open.set(self.open.get() + 1);
                self.most_open
                    .set(self.most_open.get().max(self.open.get()));
                later().await;
                self.open.set(self.open.get() - 1);
                let source = self.files.get(&path).ok_or("missing")?.clone();
                Ok(IncludedResource {
                    document: path,
                    source,
                    revision: Some("1".into()),
                })
            })
        }
    }

    pub(crate) fn drawn(folder: &Folder, root: &str, overrides: &Overrides) -> Assembled {
        let resources = Resources::reading(Rc::new(folder.clone()));
        let source = folder.files[root].clone();
        finish(assemble(&resources, root, source, overrides, || true)).unwrap()
    }

    #[test]
    fn follows_includes_and_finds_the_pictures() {
        let folder = Folder::new(&[
            (
                "guides/pump.adoc",
                "= Pump\n:imagesdir: ../art\n\nimage::cover.png[]\n\ninclude::parts/setup.asc[]\n\ninclude::parts/care.txt[]\n",
            ),
            (
                "guides/parts/setup.asc",
                "== Setup\n\nPress image:start%20key.svg[] now.\n\ninclude::../../shared/warning.ad[]\n",
            ),
            (
                "shared/warning.ad",
                "WARNING: Hot.\n\n:imagesdir: ../signs\n\nimage::hot.png[]\n\nvideo::tour.mp4[poster=tour.jpg]\n\nvideo::1234[youtube]\n\nimage::https://example.org/far.png[]\n",
            ),
            (
                "guides/parts/care.txt",
                "== Care\n\n[cols=\"a\"]\n|===\n|image::table.png[]\n\nvideo::cell.webm[poster=cell.jpg]\n\n[cols=\"a\"]\n!===\n!audio::inner.mp3[]\n!===\n|===\n\naudio::hum.ogg[]\n",
            ),
        ]);
        let page = drawn(&folder, "guides/pump.adoc", &Overrides::new());
        assert_eq!(
            page.documents,
            [
                "guides/pump.adoc",
                "guides/parts/setup.asc",
                "shared/warning.ad",
                "guides/parts/care.txt"
            ]
        );
        assert_eq!(
            page.pictures,
            [
                "art/cover.png",
                "art/start key.svg",
                "signs/cell.jpg",
                "signs/cell.webm",
                "signs/hot.png",
                "signs/hum.ogg",
                "signs/inner.mp3",
                "signs/table.png",
                "signs/tour.jpg",
                "signs/tour.mp4"
            ]
        );
        assert!(!page.incomplete);
        assert!(page.preview.html.contains("Hot."));
        let files = page.composition.files();
        assert_eq!(files, folder.files);
        // Nothing on this page can be saved over a file.
        assert!(page.composition.pending_saves().is_empty());
    }

    #[test]
    fn a_listing_in_an_included_file_has_its_line_numbers() {
        let folder = Folder::new(&[
            (
                "book.ad",
                "= Book\n:source-highlighter: rouge\n\ninclude::parts/run.txt[]\n",
            ),
            (
                "parts/run.txt",
                "[source,ruby,linenums,start=7,highlight=8]\n----\na\nb\n----\n",
            ),
        ]);
        let page = drawn(&folder, "book.ad", &Overrides::new());
        assert!(page.preview.compared);
        let html = page.preview.html;
        assert!(
            html.contains("data-page-first-line=\"7\" data-page-lines=\"1\""),
            "{html}"
        );
    }

    #[test]
    fn settings_reach_a_condition_in_an_included_file() {
        let folder = Folder::new(&[
            ("book.ad", "= Book\n\ninclude::one.ad[]\n"),
            (
                "one.ad",
                "ifdef::expert[]\ninclude::expert.ad[]\nendif::[]\nifndef::expert[]\nPlain.\nendif::[]\n",
            ),
            ("expert.ad", "Calibrate.\n"),
        ]);
        let plain = drawn(&folder, "book.ad", &Overrides::new());
        assert_eq!(plain.documents, ["book.ad", "one.ad"]);
        assert!(plain.preview.html.contains("Plain."));
        let expert = Overrides::from([("expert".into(), Some(String::new()))]);
        let expert = drawn(&folder, "book.ad", &expert);
        assert_eq!(expert.documents, ["book.ad", "one.ad", "expert.ad"]);
        assert!(expert.preview.html.contains("Calibrate."));
        assert!(!expert.preview.html.contains("Plain."));
    }

    #[test]
    fn a_file_that_only_an_earlier_pass_wanted_is_not_listed() {
        // Until `short.txt` is there, the condition holds, and by then
        // `long.adoc` has been on the page once.
        let folder = Folder::new(&[
            (
                "top.asciidoc",
                "= Top\n\ninclude::settings.txt[]\n\nifndef::short[]\ninclude::long.adoc[]\nendif::[]\n",
            ),
            ("settings.txt", "include::short.txt[]\n"),
            ("short.txt", ":short:\n"),
            ("long.adoc", "image::long.png[]\n"),
        ]);
        let page = drawn(&folder, "top.asciidoc", &Overrides::new());
        assert!(folder.reads.borrow().contains(&"long.adoc".to_string()));
        assert_eq!(
            page.documents,
            ["top.asciidoc", "settings.txt", "short.txt"]
        );
        assert!(!page.composition.files().contains_key("long.adoc"));
        assert_eq!(page.pictures, Vec::<String>::new());
        assert!(!page.incomplete);
    }

    #[test]
    fn a_missing_include_is_told() {
        let folder = Folder::new(&[
            (
                "a.adoc",
                "= A\n\ninclude::gone.adoc[]\n\ninclude::b.adoc[]\n",
            ),
            ("b.adoc", "Here.\n"),
        ]);
        let page = drawn(&folder, "a.adoc", &Overrides::new());
        assert!(page.incomplete);
        assert_eq!(page.documents, ["a.adoc", "b.adoc"]);
        assert!(page.preview.html.contains("Here."));
        assert_eq!(page.composition.left_out(), ["gone.adoc"]);

        // Each once, also those that no file can be found for.
        let folder = Folder::new(&[
            (
                "m/a.adoc",
                "= A\n\ninclude::p/b.txt[]\n\ninclude::{none}/c.txt[]\n\ninclude::{none}/c.txt[]\n",
            ),
            (
                "m/p/b.txt",
                "include::../../x/d.ad[]\n\ninclude::../../../out.txt[]\n",
            ),
        ]);
        let page = drawn(&folder, "m/a.adoc", &Overrides::new());
        let expected = ["x/d.ad", "../../../out.txt", "{none}/c.txt"];
        assert_eq!(page.composition.left_out(), expected);
    }

    #[test]
    fn files_have_the_line_ends_of_the_editor() {
        let folder = Folder::new(&[
            ("all.ad", "\u{feff}= All\r\n\r\ninclude::old/dos.txt[]\r\n"),
            ("old/dos.txt", "\u{feff}One.\r\nTwo.\r\n"),
        ]);
        let page = drawn(&folder, "all.ad", &Overrides::new());
        let files = page.composition.files();
        assert_eq!(files["all.ad"], "= All\n\ninclude::old/dos.txt[]\n");
        assert_eq!(files["old/dos.txt"], "One.\nTwo.\n");
    }

    #[test]
    fn circles_come_to_an_end() {
        let part = "Part.\n\ninclude::b.adoc[]\n";
        let twice = "Part.\n\ninclude::b.adoc[]\n\ninclude::b.adoc[]\n";
        let fork = "Part.\n\ninclude::left.txt[]\n\ninclude::right.txt[]\n";
        let short = "Part.\n\nifndef::x[include::b.adoc[]]\n\nifndef::x[include::b.adoc[]]\n";
        // The document names the part.
        let by_tag = "Part.\n\n// tag::k[]\ninclude::b.adoc[tag={k}]\n\ninclude::b.adoc[tag={k}]\n// end::k[]\n";
        let by_line = "Part.\n\ninclude::b.adoc[lines={n}]\n\ninclude::b.adoc[lines={n}]\n";
        // Neither line starts a comment block: a space follows, or it isn't in effect.
        let no_comment = "Part.\n\n//// \ninclude::b.adoc[]\n\ninclude::b.adoc[]\n//// \n";
        let off_comment =
            "Part.\n\nifdef::x[]\n////\nendif::[]\n\ninclude::b.adoc[]\n\ninclude::b.adoc[]\n";
        let back = "Side.\n\ninclude::b.adoc[]\n";
        let cell = "Part.\n\n[cols=\"a\"]\n|===\n|include::b.adoc[]\n|===\n";
        // Not without end: the part that it takes from itself includes nothing.
        let own = "Part.\n\ninclude::b.adoc[tag=note]\n\n// tag::note[]\nNote.\n// end::note[]\n";
        for (others, documents, incomplete) in [
            (vec![("b.adoc", part)], vec!["b.adoc"], false),
            (vec![("b.adoc", twice)], vec!["b.adoc"], true),
            (
                vec![("b.adoc", fork), ("left.txt", back), ("right.txt", back)],
                vec!["b.adoc", "left.txt", "right.txt"],
                true,
            ),
            (vec![("b.adoc", short)], vec!["b.adoc"], true),
            (vec![("b.adoc", by_tag)], vec!["b.adoc"], true),
            (vec![("b.adoc", by_line)], vec!["b.adoc"], true),
            (vec![("b.adoc", no_comment)], vec!["b.adoc"], true),
            (vec![("b.adoc", off_comment)], vec!["b.adoc"], true),
            // Back to the document itself.
            (
                vec![("b.adoc", "Part.\n\ninclude::a.adoc[]\n")],
                vec!["b.adoc"],
                true,
            ),
            (vec![("b.adoc", cell)], vec!["b.adoc"], false),
            (vec![("b.adoc", own)], vec!["b.adoc"], false),
        ] {
            for start in ["= A\n", "= A\n:doctype: book\n:icons: font\n"] {
                let start =
                    format!("{start}:k: k\n:n: 1..-1\n\nStart.\n\ninclude::b.adoc[]\n\nEnd.\n");
                let mut files = vec![("a.adoc", start.as_str())];
                files.extend(&others);
                let page = drawn(&Folder::new(&files), "a.adoc", &Overrides::new());
                assert_eq!(page.documents[1..], documents);
                assert_eq!(page.incomplete, incomplete, "{others:?}");
                for text in ["Start.", "Part.", "End."] {
                    assert!(page.preview.html.contains(text), "{text} {others:?}");
                }
            }
        }
    }

    #[test]
    fn a_circle_through_table_cells_ends_too() {
        // The cells have a separator of their own.
        let cells =
            "Part.\n\n[separator=¦]\n|===\na¦include::b.adoc[]\na¦include::b.adoc[]\n|===\n";
        let draw = move || {
            let folder =
                Folder::new(&[("a.adoc", "include::b.adoc[]\n\nEnd.\n"), ("b.adoc", cells)]);
            let page = drawn(&folder, "a.adoc", &Overrides::new());
            assert!(page.incomplete);
            let shown = page.preview.html.matches("Part.").count();
            assert!((10..200).contains(&shown), "{shown}");
            assert!(page.preview.html.contains("End."));
        };
        // Each cell is a document in a document, too deep for the stack of a test.
        let thread = std::thread::Builder::new().stack_size(256 << 20);
        thread.spawn(draw).unwrap().join().unwrap();
    }

    #[test]
    fn files_that_take_parts_from_each_other_are_whole() {
        let start = "= All\n:doctype: book\n:icons: font\n:which: note\n\n";
        let part = |tag: &str, text: &str| format!("// tag::{tag}[]\n{text}\n// end::{tag}[]\n\n");
        let take = |file: &str, tag: &str| format!("include::{file}[tag={tag}]\n\n");
        let note = part("note", "Mind the gap.");
        // A part that takes a part itself, and an include that isn't in effect.
        let deep = part("deep", &format!("Deeper.\n\n{}", take("one.txt", "note")));
        let off = part(
            "off",
            "Without.\n\nifdef::never[]\ninclude::one.txt[]\ninclude::one.txt[tag=off,opts=optional]\nendif::[]",
        );
        // A part that only mentions how it is used.
        let hot = part(
            "hot",
            "Hot.\n\n// include::one.txt[tag=hot]\n\n\\include::one.txt[tag=hot]\n\nWrite include::one.txt[tag=hot] there.\n\n////\ninclude::one.txt[tag=hot]\n////",
        );
        let uses = 130;
        let mut wrong = Vec::new();
        for (name, all, one, two, count) in [
            (
                "used often",
                "include::one.txt[]\n\n".repeat(uses),
                take("one.txt", "note") + &note,
                String::new(),
                2 * uses,
            ),
            (
                "takes its own part often",
                "include::one.txt[]\n\n".into(),
                take("one.txt", "note").repeat(uses) + &note,
                String::new(),
                uses + 1,
            ),
            (
                "the document names the part",
                "include::one.txt[]\n\n".into(),
                take("one.txt", "{which}").repeat(uses) + &note,
                String::new(),
                uses + 1,
            ),
            (
                "the part mentions itself",
                "include::one.txt[]\n\n".into(),
                take("one.txt", "hot").repeat(uses) + &hot + &note,
                String::new(),
                1,
            ),
            (
                "each takes from the other",
                "include::one.txt[]\n\ninclude::two.asc[]\n\n".into(),
                take("two.asc", "note").repeat(uses) + &note,
                take("one.txt", "note").repeat(uses) + &note,
                2 * uses + 2,
            ),
            (
                "and that takes from the first",
                "include::one.txt[]\n\n".into(),
                take("two.asc", "deep").repeat(uses) + &note,
                deep,
                uses + 1,
            ),
            (
                "and some of it isn't in effect",
                "include::one.txt[]\n\n".into(),
                take("one.txt", "off").repeat(uses) + &off + &note,
                String::new(),
                1,
            ),
        ] {
            let folder = Folder::new(&[
                ("all.adoc", &(start.to_owned() + &all)),
                ("one.txt", &one),
                ("two.asc", &two),
            ]);
            let page = drawn(&folder, "all.adoc", &Overrides::new());
            let shown = page.preview.html.matches("Mind the gap.").count();
            if shown != count || page.incomplete {
                wrong.push(format!("{name}: {shown} of {count}"));
            }
        }
        assert_eq!(wrong, Vec::<String>::new());
    }

    #[test]
    fn a_circle_that_is_entered_again_ends_too() {
        let twice = "Part.\n\ninclude::b.adoc[]\n\ninclude::b.adoc[]\n";
        let all = "Start.\n\ninclude::b.adoc[]\n\ninclude::c.ad[]\n\n".repeat(5) + "End.\n";
        let folder = Folder::new(&[
            ("all.adoc", &all),
            ("b.adoc", twice),
            ("c.ad", "Other.\n\ninclude::b.adoc[]\n"),
        ]);
        let page = drawn(&folder, "all.adoc", &Overrides::new());
        let shown = page.preview.html.matches("Part.").count();
        assert!((10..200).contains(&shown), "{shown}");
        assert_eq!(page.preview.html.matches("Other.").count(), 5);
        assert!(page.incomplete && page.preview.html.contains("End."));
    }

    #[test]
    fn a_file_can_be_used_very_often() {
        // All in one paragraph, which is quick to draw.
        let uses = 1500;
        let start = "= All\n:doctype: book\n:icons: font\n\n";
        let all = start.to_owned() + &"include::parts/note.asciidoc[]\n".repeat(uses);
        let folder = Folder::new(&[
            ("all.adoc", &all),
            ("parts/note.asciidoc", "Mind the gap.\n"),
        ]);
        let page = drawn(&folder, "all.adoc", &Overrides::new());
        assert_eq!(page.preview.html.matches("Mind the gap.").count(), uses);
        assert!(!page.incomplete);
        assert_eq!(page.documents, ["all.adoc", "parts/note.asciidoc"]);
    }

    #[test]
    fn a_page_for_a_link_is_read_one_file_at_a_time() {
        let folder = Folder::new(&[
            ("a.adoc", "include::b.txt[]\n\ninclude::c.txt[]\n"),
            ("b.txt", "One.\n"),
            ("c.txt", "Two.\n"),
        ]);
        let resources = Resources::reading(Rc::new(folder.clone()));
        let page = Composition::new("a.adoc".into());
        let source = &folder.files["a.adoc"];
        let (preview, missing) = finish(page.linked_preview(&resources, source, || true)).unwrap();
        assert!(preview.html.contains("Two.") && !missing);
        assert_eq!(folder.most_open.get(), 1);
    }

    #[test]
    fn several_files_are_read_at_once_but_not_all() {
        let mut files = vec![("all.adoc".to_string(), String::new())];
        for number in 0..20 {
            files[0].1 += &format!("include::{number}.adoc[]\n\n");
            files.push((format!("{number}.adoc"), format!("Text {number}.\n")));
        }
        let folder = Folder {
            files: files.into_iter().collect(),
            ..Folder::default()
        };
        let page = drawn(&folder, "all.adoc", &Overrides::new());
        assert_eq!(page.documents.len(), 21);
        assert_eq!(folder.most_open.get(), 6);
    }

    #[test]
    fn a_page_nobody_waits_for_is_dropped() {
        let folder = Folder::new(&[
            ("a.adoc", "include::b.adoc[]\n"),
            ("b.adoc", "include::c.adoc[]\n"),
            ("c.adoc", "End.\n"),
        ]);
        let resources = Resources::reading(Rc::new(folder.clone()));
        let source = folder.files["a.adoc"].clone();
        let reads = folder.reads.clone();
        let current = || reads.borrow().is_empty();
        let page = finish(assemble(
            &resources,
            "a.adoc",
            source,
            &Overrides::new(),
            current,
        ));
        assert!(page.is_none());
        assert_eq!(*folder.reads.borrow(), ["b.adoc"]);
    }

    /// One version, `1`, with the files of a folder.
    struct Kept(Folder);

    impl Versions for Kept {
        fn status(&self) -> Reply<'_, Status> {
            unreachable!()
        }
        fn start<'a>(&'a self, _: &'a str, _: &'a Writer) -> Reply<'a, Status> {
            unreachable!()
        }
        fn adopt<'a>(&'a self, _: &'a Writer) -> Reply<'a, Status> {
            unreachable!()
        }
        fn go_back(&self) -> Reply<'_, Status> {
            unreachable!()
        }
        fn save<'a>(&'a self, _: &'a str, _: &'a [String], _: &'a str) -> Reply<'a, Version> {
            unreachable!()
        }
        fn made<'a>(&'a self, _: &'a str) -> Reply<'a, Option<Version>> {
            unreachable!()
        }
        fn list<'a>(&'a self, _: Option<&'a [String]>, _: Option<&'a str>) -> Reply<'a, Page> {
            unreachable!()
        }
        fn pictures<'a>(
            &'a self,
            version: Option<&'a str>,
            files: &'a [String],
        ) -> Reply<'a, BTreeMap<String, Option<String>>> {
            Box::pin(async move {
                if version != Some("1") {
                    return Err("no such version".into());
                }
                let content = |file: &String| self.0.files.get(file).cloned();
                Ok(files
                    .iter()
                    .map(|file| (file.clone(), content(file)))
                    .collect())
            })
        }
        fn names<'a>(&'a self, _: &'a str, _: &'a [String]) -> Reply<'a, BTreeMap<String, String>> {
            unreachable!()
        }
        fn uses<'a>(&'a self, _: &'a [String]) -> Reply<'a, BTreeMap<String, Uses>> {
            unreachable!()
        }
        fn titles<'a>(&'a self, _: &'a [String]) -> Reply<'a, BTreeMap<String, Option<String>>> {
            unreachable!()
        }
        fn restore<'a>(&'a self, _: &'a str, _: &'a [String], _: &'a str) -> Reply<'a, Restored> {
            unreachable!()
        }
        fn reader(&self, version: &str) -> Rc<dyn Reader> {
            if version == "1" {
                Rc::new(self.0.clone())
            } else {
                Rc::new(Folder::default())
            }
        }
        fn assets_root(&self, _: &str) -> String {
            unreachable!()
        }
    }

    fn version(id: &str) -> Side {
        Side::Version(Version {
            id: id.into(),
            note: "n".into(),
            kind: super::super::model::VersionKind::Saved,
            author: "Kim Berg".into(),
            time: "t".into(),
            files: 1,
            other_documents: 0,
        })
    }

    #[test]
    fn both_sides_of_a_document() {
        let kept = Kept(Folder::new(&[
            ("notes/log.txt", "= Log\r\n\r\ninclude::day.txt[]\r\n"),
            ("notes/day.txt", "Old day.\n"),
        ]));
        let folder = Folder::new(&[
            ("notes/log.txt", "= Log\n\nOn disk.\n"),
            ("notes/day.txt", "New day.\n"),
        ]);
        let resources = Resources::reading(Rc::new(folder));
        let typed = "= Log\n\nTyped.\n\ninclude::day.txt[]\n";
        let now = Now::new(&resources, "notes/log.txt".into(), typed.into(), None);
        let draw = |side: Side, now: &Now| {
            finish(assemble_side(&side, &kept, now, &Overrides::new(), || true)).unwrap()
        };
        let Outcome::Ready(page) = draw(Side::Now, &now) else {
            panic!("it wasn't drawn");
        };
        assert!(page.preview.html.contains("Typed.") && page.preview.html.contains("New day."));
        let Outcome::Ready(page) = draw(version("1"), &now) else {
            panic!("it wasn't drawn");
        };
        assert!(page.preview.html.contains("Old day."));
        assert_eq!(page.source, "= Log\n\ninclude::day.txt[]\n");
        assert!(matches!(draw(version("2"), &now), Outcome::Failed(why) if why == "missing"));

        let later = Now::new(&resources, "notes/later.txt".into(), "Text".into(), None);
        assert!(matches!(draw(version("1"), &later), Outcome::NotThere));
    }

    #[test]
    fn a_side_nobody_waits_for_is_dropped() {
        let folder = Folder::new(&[("log.txt", "Alone.\n")]);
        let reads = folder.reads.clone();
        let kept = Kept(folder);
        let resources = Resources::reading(Rc::new(Folder::default()));
        for name in ["log.txt", "later.txt"] {
            reads.borrow_mut().clear();
            let now = Now::new(&resources, name.into(), String::new(), None);
            let current = || reads.borrow().is_empty();
            let side = version("1");
            let none = Overrides::new();
            assert!(finish(assemble_side(&side, &kept, &now, &none, current)).is_none());
            assert_eq!(*reads.borrow(), [name]);
        }
    }

    #[test]
    fn unsaved_text_covers_the_files() {
        let folder = Folder::new(&[("a/b.adoc", "On disk.\n"), ("c.adoc", "Clean.\n")]);
        let reader = Unsaved {
            files: Rc::new(folder),
            texts: BTreeMap::from([("a/b.adoc".into(), "Typed.\n".into())]),
        };
        let read = |owner, target| finish(reader.read(owner, target)).unwrap();
        let file = read("a/top.adoc", "./b.adoc");
        assert_eq!((file.source.as_str(), file.revision), ("Typed.\n", None));
        let file = read("a/top.adoc", "../c.adoc");
        assert_eq!((file.source.as_str(), file.revision), ("Clean.\n", None));
    }
}
