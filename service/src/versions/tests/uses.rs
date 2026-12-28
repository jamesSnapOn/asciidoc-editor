use super::{super::uses::uses, model::Uses, write};
use std::{collections::BTreeMap, fs, path::Path};

/// The documents that use `file`, and whether there may be others.
fn of(root: &Path, main: &str, file: &str) -> (Vec<String>, bool) {
    let mut found = uses(root, main, &[file.to_owned()]);
    let uses = found.remove(file).unwrap();
    assert!(found.is_empty());
    (uses.documents, uses.possibly_more)
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in files {
        write(dir.path(), path, text);
    }
    dir
}

fn sure(documents: &[&str]) -> (Vec<String>, bool) {
    (documents.iter().map(|d| d.to_string()).collect(), false)
}

fn unsure(documents: &[&str]) -> (Vec<String>, bool) {
    (sure(documents).0, true)
}

#[test]
fn a_shared_file_names_every_document_that_reaches_it() {
    let dir = project(&[
        ("book/a.adoc", "= A\n\ninclude::../parts/x.adoc[]\n"),
        (
            "parts/x.adoc",
            "== X\r\n\r\ninclude::y.asc[leveloffset=+1]  \r\n",
        ),
        ("parts/y.asc", "Text.\n"),
        ("notes/b.txt", "= B\n\ninclude::../parts/y.asc[]\n"),
        ("alone.ad", "= Alone\n"),
    ]);
    let files = ["parts/y.asc", "parts/x.adoc", "alone.ad", "gone.adoc"].map(str::to_owned);
    let found = uses(dir.path(), "alone.ad", &files);
    let uses = |documents: &[&str]| Uses {
        documents: sure(documents).0,
        possibly_more: false,
    };
    assert_eq!(
        found,
        BTreeMap::from([
            ("parts/y.asc".into(), uses(&["book/a.adoc", "notes/b.txt"])),
            ("parts/x.adoc".into(), uses(&["book/a.adoc"])),
            ("alone.ad".into(), uses(&[])),
            ("gone.adoc".into(), uses(&[])),
        ])
    );
    // The main document is one, also when another includes it.
    assert_eq!(
        of(dir.path(), "parts/x.adoc", "parts/y.asc"),
        sure(&["book/a.adoc", "notes/b.txt", "parts/x.adoc"])
    );
    assert_eq!(
        of(dir.path(), "parts/x.adoc", "parts/x.adoc"),
        sure(&["book/a.adoc"])
    );
    // The answer is always about the folder as it is now.
    write(dir.path(), "notes/b.txt", "= B\n");
    assert_eq!(
        of(dir.path(), "alone.ad", "parts/y.asc"),
        sure(&["book/a.adoc"])
    );
}

#[test]
fn pictures_follow_the_images_folder() {
    let dir = project(&[
        (
            "docs/a.adoc",
            "= A\n:art: ../art\n:imagesdir: {art}\n\nimage::one.png[]\n\n\
             :art: elsewhere\n:imagesdir: more/\n\nText with image:two.png[Two, 20] in it.\n\n\
             include::parts/p.txt[]\n\n:!imagesdir:\n\nimage::four.png[]\n",
        ),
        (
            "docs/parts/p.txt",
            "image:three.png[] and image:my%20plan.svg[]\n",
        ),
        ("art/one.png", ""),
        ("docs/more/two.png", ""),
        ("docs/more/my plan.svg", ""),
    ]);
    for used in [
        "art/one.png",
        "docs/more/two.png",
        "docs/more/three.png",
        "docs/more/my plan.svg",
        "docs/four.png",
    ] {
        assert_eq!(
            of(dir.path(), "docs/a.adoc", used),
            sure(&["docs/a.adoc"]),
            "{used}"
        );
    }
    for other in [
        "docs/one.png",
        "docs/more/one.png",
        "docs/parts/three.png",
        "docs/parts/more/three.png",
        "docs/more/four.png",
        "art/two.png",
    ] {
        assert_eq!(of(dir.path(), "docs/a.adoc", other), sure(&[]), "{other}");
    }
}

#[test]
fn an_unknown_attribute_may_hide_more_uses() {
    let dir = project(&[
        (
            "a.adoc",
            "= A\n:Kapitel-1: delar\n\ninclude::{kapitel-1}/x.asc[]\n",
        ),
        ("delar/x.asc", "== X\n\ninclude::{below}/y.txt[]\n"),
        ("delar/y.txt", "Y\n"),
        ("b.txt", "= B\n:below: .\n\ninclude::delar/x.asc[]\n"),
    ]);
    let root = dir.path();
    assert_eq!(
        of(root, "a.adoc", "delar/x.asc"),
        unsure(&["a.adoc", "b.txt"])
    );
    assert_eq!(of(root, "a.adoc", "delar/y.txt"), unsure(&["b.txt"]));
    assert_eq!(of(root, "a.adoc", "other.png"), unsure(&[]));
    // A part alone doesn't have the settings of its documents.
    write(
        root,
        "a.adoc",
        "= A\n:below: ../delar\n\ninclude::delar/x.asc[]\n",
    );
    assert_eq!(
        of(root, "a.adoc", "delar/y.txt"),
        sure(&["a.adoc", "b.txt"])
    );
    // Where the document is, is known.
    write(
        root,
        "b.txt",
        "= B\n\nimage::{docdir}/art/{docname}.png[]\n",
    );
    assert_eq!(of(root, "a.adoc", "art/b.png"), sure(&["b.txt"]));
    // A picture with an unknown name counts too.
    write(root, "b.txt", "= B\n\nimage::{device}.png[]\n");
    assert_eq!(of(root, "a.adoc", "delar/y.txt"), unsure(&["a.adoc"]));
}

#[test]
fn an_include_circle_ends() {
    let dir = project(&[
        ("a.adoc", "= A\n\ninclude::b/b.adoc[]\n\nimage::a.png[]\n"),
        ("b/b.adoc", "include::../a.adoc[]\n\nimage::b.png[]\n"),
        ("self.txt", "include::self.txt[]\n\nimage::s.png[]\n"),
        ("c.ad", "include::d.ad[]\n\nimage::c.png[]\n"),
        ("d.ad", "include::c.ad[]\n"),
    ]);
    let root = dir.path();
    // Pictures are always relative to the document.
    assert_eq!(of(root, "a.adoc", "b.png"), sure(&["a.adoc"]));
    assert_eq!(of(root, "a.adoc", "a.png"), sure(&["a.adoc"]));
    assert_eq!(of(root, "a.adoc", "a.adoc"), sure(&[]));
    assert_eq!(of(root, "a.adoc", "s.png"), sure(&["self.txt"]));
    // Each includes the other, so one of them stands for both.
    assert_eq!(of(root, "a.adoc", "c.png"), sure(&["c.ad"]));
}

#[test]
fn every_variant_of_a_document_counts() {
    let dir = project(&[
        (
            "a.adoc",
            "= A\n:imagesdir: screen\nifdef::print[]\n:imagesdir: print\nendif::[]\n\
             ifdef::wide[:imagesdir: wide]\n\nimage::p.png[]\n\n\
             ifeval::[\"{x}\" == \"y\"]\ninclude::one.txt[]\nendif::[]\n\
             ifndef::short,brief[include::two.txt[]]\n\n\
             ifdef::print[]\n:!imagesdir:\nendif::print[]\n\nimage::q.png[]\n",
        ),
        ("one.txt", "1\n"),
        ("two.txt", "2\n"),
        (
            "tagged.adoc",
            "= T\n:part: one\n\ninclude::settings.txt[tag=x]\n\ninclude::{part}.txt[]\n",
        ),
        ("settings.txt", ":part: two\n"),
    ]);
    for used in [
        "screen/p.png",
        "print/p.png",
        "wide/p.png",
        "screen/q.png",
        "wide/q.png",
        "q.png",
    ] {
        assert_eq!(of(dir.path(), "a.adoc", used), sure(&["a.adoc"]), "{used}");
    }
    assert_eq!(of(dir.path(), "a.adoc", "p.png"), sure(&[]));
    // Only a part of the settings is included, so both values are possible.
    for used in ["one.txt", "two.txt"] {
        let both = sure(&["a.adoc", "tagged.adoc"]);
        assert_eq!(of(dir.path(), "a.adoc", used), both, "{used}");
    }
}

#[test]
fn only_real_references_count() {
    let text = "= A\n\n// include::comment.txt[]\n// image::comment.png[]\n\n\
        ////\ninclude::block.txt[]\n:imagesdir: wrong\n////\n\n\
        [comment]\ninclude::styled.txt[]\nimage:styled.png[]\n\n\
        [comment]\n--\ninclude::open.txt[]\n\ninclude::open.txt[]\n--\n\n\
        \\include::escaped.txt[]\n\\image::escaped.png[] and \\image:escaped.png[]\n\n\
        Text include::middle.txt[]\n include::indented.txt[]\n\n\
        include::https://example.org/remote.txt[]\nimage::https://example.org/remote.png[]\n\n\
        include::../../outside.txt[]\ninclude::.hidden/x.txt[]\n\n\
        ----\ninclude::listing.txt[]\n////\ninclude::code.rb[]\n----\n\n\
        Old heading\n-----------\n\ninclude::after.txt[]\n\nimage::after.png[]\n";
    let dir = project(&[
        ("in/a.adoc", text),
        ("in/code.rb", "include::never.txt[]\n"),
        ("in/listing.txt", "1\n"),
        ("in/after.txt", "2\n"),
    ]);
    for used in [
        "listing.txt",
        "code.rb",
        "after.txt",
        "after.png",
        "middle.txt",
        "indented.txt",
    ] {
        let file = format!("in/{used}");
        assert_eq!(
            of(dir.path(), "in/a.adoc", &file),
            sure(&["in/a.adoc"]),
            "{used}"
        );
    }
    for other in [
        "comment.txt",
        "comment.png",
        "block.txt",
        "styled.txt",
        "styled.png",
        "open.txt",
        "escaped.txt",
        "escaped.png",
        "remote.txt",
        "remote.png",
        "never.txt",
    ] {
        let file = format!("in/{other}");
        assert_eq!(of(dir.path(), "in/a.adoc", &file), sure(&[]), "{other}");
    }
    for bad in [
        "outside.txt",
        "../outside.txt",
        "",
        "/etc/hosts",
        ".hidden/x.txt",
    ] {
        assert_eq!(of(dir.path(), "in/a.adoc", bad), sure(&[]), "{bad}");
    }
}

#[test]
fn a_name_in_other_letters_is_the_same_file() {
    let accents = ("Cafe\u{301}/p.adoc", "Caf\u{e9}/p.adoc");
    let dir = project(&[
        (
            "a.adoc",
            "= A\n\ninclude::Parts/One.TXT[]\n\nimage::Gone.PNG[]\n",
        ),
        ("parts/one.txt", "1\n"),
        ("b.adoc", &format!("= B\n\ninclude::{}[]\n", accents.1)),
        (accents.0, "P\n"),
    ]);
    let root = dir.path();
    for file in ["parts/one.txt", "Parts/One.TXT", "gone.png"] {
        assert_eq!(of(root, "a.adoc", file), sure(&["a.adoc"]), "{file}");
    }
    if root.join(accents.1).exists() {
        for file in [accents.0, accents.1] {
            assert_eq!(of(root, "a.adoc", file), sure(&["b.adoc"]), "{file}");
        }
    }
}

#[cfg(unix)]
#[test]
fn links_are_not_followed() {
    let outside = project(&[("x.txt", "image::x.png[]\n")]);
    let dir = project(&[("a.adoc", "include::link.txt[]\n\ninclude::folder/x.txt[]\n")]);
    let root = dir.path();
    std::os::unix::fs::symlink(outside.path().join("x.txt"), root.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(outside.path(), root.join("folder")).unwrap();
    std::os::unix::fs::symlink("a.adoc", root.join("b.adoc")).unwrap();
    assert_eq!(of(root, "a.adoc", "x.png"), sure(&[]));
}

#[test]
fn what_cannot_be_read_may_hide_more_uses() {
    let dir = project(&[("a.adoc", "= A\n\nimage::p.png[]\n")]);
    fs::write(dir.path().join("b.asc"), b"= \xc5\n\nimage::p.png[]\n").unwrap();
    assert_eq!(
        of(dir.path(), "a.adoc", "p.png"),
        unsure(&["a.adoc", "b.asc"])
    );
    fs::remove_file(dir.path().join("b.asc")).unwrap();
    let long = fs::File::create(dir.path().join("c.ad")).unwrap();
    long.set_len(1 << 40).unwrap();
    assert_eq!(of(dir.path(), "a.adoc", "p.png"), unsure(&["a.adoc"]));
}

#[test]
fn a_hostile_project_ends_soon() {
    let started = std::time::Instant::now();
    let dir = project(&[("z.adoc", "= Z\n\nimage::z.png[]\n")]);
    let root = dir.path();
    // Each file includes the next one twice, and each value has the last one twice.
    for number in 0..60 {
        let next = format!("include::n{}.txt[]\n", number + 1);
        write(root, &format!("n{number}.txt"), &next.repeat(2));
    }
    let mut text = String::from(":v0: x\n:w0: a\nifdef::q[:w0: b]\n");
    for number in 1..60 {
        let last = number - 1;
        text += &format!(":v{number}: {{v{last}}}{{v{last}}}\n");
        text += &format!(":w{number}: {{w{last}}}{{w{last}}}\nifdef::q[:w{number}: {number}]\n");
    }
    text += ":s: {s}{s}\n\ninclude::{v59}.txt[]\ninclude::{w59}.txt[]\ninclude::{s}.txt[]\n";
    write(root, "values.adoc", &text);
    // A chain deeper than AsciiDoc follows.
    for number in 0..500 {
        let next = format!("include::d{}.txt[]\n", number + 1);
        write(root, &format!("d{number}.txt"), &next);
    }
    // A value that goes on for many lines.
    let long = ":long: x \\\n".to_owned() + &"y \\\n".repeat(1_200_000) + "z\n";
    write(root, "long.adoc", &long);
    // Documents with many settings that all have long values.
    let mut text = format!(":a: {}\n", "a".repeat(4000));
    for number in 0..30_000 {
        text += &format!(":s{number}: {{a}}\n");
    }
    for number in 0..4 {
        write(root, &format!("many{number}.asc"), &text);
    }
    // Tables with a long row, a long separator, and many that don't end.
    let row = "[format=tsv]\n|===\n".to_owned() + &"\t".repeat(390_000) + "x\n";
    write(root, "row.adoc", &row);
    let lines = "x|include::\n".repeat(20_000);
    let long = format!("[separator={}]\n|===\n{lines}", "a".repeat(100_000));
    write(root, "separator.adoc", &long);
    let open: String = (3..1000).map(|n| format!("!{}\n", "=".repeat(n))).collect();
    write(root, "tables.adoc", &format!("|===\n{open}{lines}"));
    write(root, "line.adoc", &"a|include::x.txt[] ".repeat(100_000));
    // The answer can leave out some, but then it says so.
    assert!(of(root, "n0.txt", "z.png").1);
    let (documents, _) = of(root, "n0.txt", "n60.txt");
    assert_eq!(documents, ["n0.txt"]);
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_opened_may_hide_more_uses() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "start.ad", "include::parts/x.txt[]\n");
    write(root, "parts/x.txt", "Text\n");
    write(root, "closed/other.adoc", "include::../parts/x.txt[]\n");
    let closed = root.join("closed");
    let mode = |mode| std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(mode));
    mode(0o000).unwrap();
    let readable = std::fs::read_dir(&closed).is_ok();
    let answers = uses(root, "start.ad", &["parts/x.txt".to_owned()]);
    mode(0o700).unwrap();
    if readable {
        eprintln!("Skipped: needs a user who can't open a closed folder");
        return;
    }
    let answer = &answers["parts/x.txt"];
    assert_eq!(answer.documents, ["start.ad"]);
    assert!(answer.possibly_more);
}

#[test]
fn a_circle_with_many_ways_round_has_a_full_answer() {
    let dir = project(&[
        ("a.asciidoc", "include::p/b.txt[]\n\ninclude::p/c.txt[]\n"),
        (
            "p/b.txt",
            "include::c.txt[]\n\ninclude::b.txt[]\n\ninclude::../a.asciidoc[]\n",
        ),
        (
            "p/c.txt",
            "include::b.txt[]\n\ninclude::c.txt[]\n\nimage::d.png[]\n",
        ),
        ("d.png", ""),
    ]);
    assert_eq!(of(dir.path(), "a.asciidoc", "d.png"), sure(&["a.asciidoc"]));
}

#[test]
fn a_project_with_too_much_to_keep_is_not_sure() {
    // One of these would do no harm alone, but a project can have thousands.
    let mut many = format!(":a: {}\n", "a".repeat(4000));
    for number in 0..10_000 {
        many += &format!(":s{number}: {{a}}\n");
    }
    let continued = ":long: x \\\n".to_owned() + &"y \\\n".repeat(5000) + "z\n";
    let single = format!(":long: {}\n", "x".repeat(5000));
    for text in [many, continued, single] {
        let dir = project(&[("a.adoc", &(text + "\nimage::p.png[]\n")), ("p.png", "")]);
        assert_eq!(of(dir.path(), "a.adoc", "p.png"), unsure(&["a.adoc"]));
    }
}

#[test]
fn includes_that_are_too_deep_may_hide_more_uses() {
    let chain = |length: usize| {
        let dir = project(&[("a.adoc", "include::d1.txt[]\n"), ("p.png", "")]);
        for number in 1..length {
            let next = format!("include::d{}.txt[]\n", number + 1);
            write(dir.path(), &format!("d{number}.txt"), &next);
        }
        write(dir.path(), &format!("d{length}.txt"), "image::p.png[]\n");
        of(dir.path(), "a.adoc", "p.png")
    };
    assert_eq!(chain(60), sure(&["a.adoc"]));
    assert!(chain(100).1);
}

#[test]
fn a_cell_of_a_table_can_start_with_an_include() {
    let table = "= A

[cols=2]
|===
a|include::psv.adoc[] |b
2+a| include::spaces.txt[tag=x] a|include::second.txt[]
|text in a cell with include::middle.txt[] in it
a|a \\|include::escaped.txt[]
a|
----
////
|include::code.txt[]

a|
[separator=:]
!===
a!include::not-nested.txt[] a:include::nested.txt[]
!===
|===

a|include::after.txt[]

[separator=¦]
|===
a¦include::custom.txt[] |include::not-custom.txt[]
|===

[%header,format=csv,cols=\"1,a\"]
|===
x,\"include::csv.txt[]\"
\"include::quoted.txt[]\",y
|===

:===
x:include::dsv.txt[]
:===

[format=tsv]
|===
x\tinclude::tsv.txt[]
|===

[separator=\\t]
|===
a\tinclude::tab.txt[]
|===

----
|===
a|include::listing.txt[]
|===
----
";
    let names = [
        "psv.adoc",
        "spaces.txt",
        "second.txt",
        "code.txt",
        "nested.txt",
        "custom.txt",
        "csv.txt",
        "quoted.txt",
        "dsv.txt",
        "tsv.txt",
        "tab.txt",
    ];
    // Too many are better than too few.
    let others = [
        "middle.txt",
        "not-nested.txt",
        "after.txt",
        "not-custom.txt",
        "listing.txt",
    ];
    let dir = project(&[("in/a.adoc", table)]);
    for name in names.iter().chain(&others).chain(&["escaped.txt"]) {
        write(dir.path(), &format!("in/{name}"), "Text\n");
    }
    for name in names.iter().chain(&others) {
        let users = of(dir.path(), "in/a.adoc", &format!("in/{name}"));
        assert_eq!(users, sure(&["in/a.adoc"]), "{name}");
    }
}

#[test]
fn an_include_anywhere_in_a_line_counts() {
    let text = "= A\n\nSee include::one.txt[] and include::two.txt[tag=x], but not \\include::no.txt[].\n\n\
        include::three.txt[] |include::four.txt[]\n\nEmpty include::[] include:: x[] include::five.txt\n\n\
        a|include::x|include::six.txt[]\n\n// include::no.txt[]\n\n\
        ////\nText include::no.txt[]\n////\n";
    let mut files = vec![("a.adoc", text)];
    let used = ["one.txt", "two.txt", "three.txt", "four.txt", "six.txt"];
    files.extend(
        used.iter()
            .chain(&["no.txt", "five.txt"])
            .map(|name| (*name, "Text\n")),
    );
    let dir = project(&files);
    for name in used {
        assert_eq!(of(dir.path(), "a.adoc", name), sure(&["a.adoc"]), "{name}");
    }
    for name in ["no.txt", "five.txt"] {
        assert_eq!(of(dir.path(), "a.adoc", name), sure(&[]), "{name}");
    }
    // Nobody knows which file this is.
    let dir = project(&[("a.adoc", "Text include::{what}.txt[]\n"), ("p.txt", "")]);
    assert_eq!(of(dir.path(), "a.adoc", "p.txt"), unsure(&[]));
}

#[test]
fn a_document_that_is_only_mentioned_stays_a_document() {
    let dir = project(&[
        (
            "readme.adoc",
            "Write `include::book.adoc[]` in your text.\n",
        ),
        (
            "book.adoc",
            "= Book\n\nimage::p.png[]\n\ninclude::part.txt[]\n",
        ),
        ("part.txt", "Part\n"),
    ]);
    for used in ["p.png", "part.txt"] {
        let both = sure(&["book.adoc", "readme.adoc"]);
        assert_eq!(of(dir.path(), "readme.adoc", used), both, "{used}");
    }
}

#[test]
fn a_setting_in_a_table_can_end_with_it() {
    // A cell is a document of its own, so its settings don't count after it.
    let text = "= A\n:dir: one\n\n|===\na|Text\n\n:dir: two\n\n////\n|Text\n|===\n\ninclude::{dir}.txt[]\n";
    let dir = project(&[("a.adoc", text), ("one.txt", ""), ("two.txt", "")]);
    for used in ["one.txt", "two.txt"] {
        assert_eq!(of(dir.path(), "a.adoc", used), sure(&["a.adoc"]), "{used}");
    }
    let text = "= A\n\n|===\na|:imagesdir: art\n\nimage::p.png[]\n|===\n";
    let dir = project(&[("a.adoc", text), ("art/p.png", "")]);
    assert!(of(dir.path(), "a.adoc", "art/p.png").1);
}

#[test]
fn a_table_that_does_not_end_may_hide_more_uses() {
    let files = [("a.ad", ""), ("p.txt", ""), ("q.txt", "")];
    let dir = project(&files);
    // Either line can be the one that isn't an edge.
    for (text, whole) in [
        ("= A\n\n|===\n|One\n|===\n\ninclude::p.txt[]\n", true),
        ("= A\n\n|===\n|One\n\ninclude::p.txt[]\n", false),
        (
            "= A\n\n|===\n|One\n|===\n\n|===\n\ninclude::p.txt[]\n",
            false,
        ),
        // In a comment there is no table.
        ("= A\n\n////\n|===\n////\n\ninclude::p.txt[]\n", true),
    ] {
        write(dir.path(), "a.ad", text);
        for (file, documents) in [("p.txt", &["a.ad"][..]), ("q.txt", &[])] {
            let users = of(dir.path(), "a.ad", file);
            assert_eq!(users, (sure(documents).0, !whole), "{text}");
        }
    }
}

#[test]
fn a_setting_inside_a_table_line_may_hide_more_uses() {
    let dir = project(&[("doc/a.asciidoc", ""), ("p.txt", "")]);
    for (cell, clear) in [
        ("a|:part: other", false),
        ("a|:!part: |b", false),
        ("a|:part!:", false),
        ("|One a|:part:|b", false),
        ("x,\":part-2: other\"", false),
        // These set nothing.
        ("|From 10:30:45 to 12:00", true),
        ("|link:https://example.com[Site]", true),
        ("|A: one, b: two", true),
        ("a|image::p.png[]", true),
        // At the start of a line, it is known what it sets.
        (":part: other", true),
    ] {
        let text = format!("= A\n\n|===\n{cell}\n|===\n");
        write(dir.path(), "doc/a.asciidoc", &text);
        let users = of(dir.path(), "doc/a.asciidoc", "p.txt");
        assert_eq!(users, (Vec::new(), !clear), "{cell}");
        // Outside a table, a line can only mention it.
        write(
            dir.path(),
            "doc/a.asciidoc",
            &format!("= A\n\nText\n{cell}\n"),
        );
        let users = of(dir.path(), "doc/a.asciidoc", "p.txt");
        assert_eq!(users, sure(&[]), "{cell}");
    }
}
