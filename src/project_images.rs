//! Paths for linked images chosen from a managed document's project.

use crate::{include_edit::compose::Composition, preview_variant, render, source};

/// Returns the macro target relative to the images directory in effect at the
/// actual authored image. The temporary source is never shown or saved.
pub(crate) fn target(
    probe: &str,
    probe_target: &str,
    owner: &str,
    selected_file: &str,
    composition: Option<&Composition>,
    overrides: &preview_variant::Overrides,
) -> Result<String, String> {
    let directory = images_directory(probe, probe_target, composition, overrides)?;
    relative_target(owner, &directory, selected_file)
}

/// The project folder to offer for a new image: the images directory in
/// effect there, or an `images` folder beside the document without one. The
/// writer can change it. `None` when the directory is outside the project.
pub(crate) fn new_image_folder(owner: &str, directory: &str) -> Option<String> {
    if directory.starts_with('/') || directory.contains([':', '\\', '{', '}']) {
        return None;
    }
    let directory = if directory.trim().is_empty() {
        "images"
    } else {
        directory
    };
    let owner = owner.rsplit_once('/').map_or("", |(parent, _)| parent);
    Some(normalize(owner.split('/').chain(directory.split('/')))?.join("/"))
}

/// The images directory in effect at the probe image.
pub(crate) fn images_directory(
    probe: &str,
    probe_target: &str,
    composition: Option<&Composition>,
    overrides: &preview_variant::Overrides,
) -> Result<String, String> {
    let mut options = preview_variant::configure(render::preview_options(), overrides);
    if let Some(composition) = composition {
        options = composition.options(options, probe);
    }
    let document = asciidoc_html5::load_with(probe, &options.catalog_assets(true));
    let mut images = document
        .catalog()
        .images()
        .iter()
        .filter(|asset| asset.target == probe_target);
    let image = images
        .next()
        .filter(|_| images.next().is_none())
        .ok_or("Choose a position where the linked asset can appear in the current preview.")?;
    Ok(image.imagesdir.clone().unwrap_or_default().to_string())
}

pub(crate) fn probe_name(current: &str) -> String {
    (1..)
        .map(|number| format!("asciidoc-editor-image-position-{number}.png"))
        .find(|candidate| !current.contains(candidate))
        .expect("A finite document cannot contain every image name")
}

pub(crate) fn insertion_point(current: &str, position: Option<usize>) -> (usize, usize) {
    position
        .and_then(|end| {
            // Skip a blank separator and stay before the next block.
            let next = current.lines().nth(end)?;
            Some((end + 1 + usize::from(next.trim().is_empty()), end + 2))
        })
        .unwrap_or_else(|| (usize::MAX, source::end_line(current)))
}

fn relative_target(owner: &str, directory: &str, selected_file: &str) -> Result<String, String> {
    let to_project = || "Choose a project image from a local document image folder.".to_owned();
    let owner = owner.rsplit_once('/').map_or("", |(parent, _)| parent);
    let mut base = normalize(owner.split('/')).ok_or_else(to_project)?;
    let asset = normalize(base.iter().copied().chain(selected_file.split('/')))
        .filter(|path| !path.is_empty())
        .ok_or_else(to_project)?;
    if directory.starts_with('/') || directory.contains([':', '\\', '{', '}']) {
        return Err(to_project());
    }
    base = normalize(base.iter().copied().chain(directory.split('/'))).ok_or_else(to_project)?;
    let target = relative_between(&base, &asset);
    if target.starts_with(char::is_whitespace) {
        return Ok(format!("./{target}"));
    }
    (!target.is_empty())
        .then_some(target)
        .ok_or_else(to_project)
}

pub(crate) fn folder_target(owner: &str, folder: &str) -> Option<String> {
    let parent = owner.rsplit_once('/').map_or("", |(parent, _)| parent);
    let base = normalize(parent.split('/'))?;
    let folder = normalize(folder.split('/'))?;
    Some(relative_between(&base, &folder))
}

/// The project file that `address` shows on the page of the document `owner`.
/// `None` for an address outside the project.
pub(crate) fn file_at(owner: &str, address: &str) -> Option<String> {
    let path = address.split(['?', '#']).next()?;
    let path = decoded(path);
    if path.starts_with('/') || path.contains([':', '\\']) {
        return None;
    }
    let parent = owner.rsplit_once('/').map_or("", |(parent, _)| parent);
    let path = normalize(parent.split('/').chain(path.split('/')))?.join("/");
    crate::project::valid_path(&path).then_some(path)
}

/// An address writes a space as `%20`, and other characters likewise.
fn decoded(address: &str) -> String {
    let mut bytes = Vec::with_capacity(address.len());
    let mut rest = address.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let hex = |digit: u8| (digit as char).to_digit(16);
        if first == b'%'
            && let [high, low, after @ ..] = after
            && let (Some(high), Some(low)) = (hex(*high), hex(*low))
        {
            bytes.push((high * 16 + low) as u8);
            rest = after;
        } else {
            bytes.push(first);
            rest = after;
        }
    }
    String::from_utf8(bytes).unwrap_or_else(|_| address.to_owned())
}

fn relative_between(base: &[&str], target: &[&str]) -> String {
    let common = base.iter().zip(target).take_while(|(a, b)| a == b).count();
    std::iter::repeat_n("..", base.len() - common)
        .chain(target[common..].iter().copied())
        .collect::<Vec<_>>()
        .join("/")
}

fn normalize<'a>(parts: impl Iterator<Item = &'a str>) -> Option<Vec<&'a str>> {
    let mut path = Vec::new();
    for part in parts {
        match part {
            "" | "." => {}
            ".." => {
                path.pop()?;
            }
            part => path.push(part),
        }
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_an_asset_with_spaces_from_the_effective_image_directory() {
        let src = "= Manual\r\n:art: ../art\r\n:imagesdir: {art}\r\n\r\nimage::position.png[]";
        assert_eq!(
            target(
                src,
                "position.png",
                "chapters/manual.adoc",
                "../art/Panel close.png",
                None,
                &Default::default()
            ),
            Ok("Panel close.png".to_owned())
        );
        assert_eq!(
            relative_target("chapters/manual.adoc", "../art", "../shared/cover.SVG"),
            Ok("../shared/cover.SVG".to_owned())
        );
        assert_eq!(
            relative_target("manual.adoc", ".", "art/cover.svg"),
            Ok("art/cover.svg".to_owned())
        );
    }

    #[test]
    fn offers_a_folder_for_new_images() {
        for (owner, directory, folder) in [
            ("handbook.adoc", "", Some("images")),
            ("parts/one.adoc", "", Some("parts/images")),
            ("parts/one.adoc", "../art", Some("art")),
            ("parts/one.adoc", ".", Some("parts")),
            ("handbook.adoc", ".", Some("")),
            ("handbook.adoc", "../elsewhere", None),
            ("handbook.adoc", "https://example.org/art", None),
            ("handbook.adoc", "/art", None),
        ] {
            assert_eq!(
                new_image_folder(owner, directory).as_deref(),
                folder,
                "{owner} {directory}"
            );
        }
    }

    #[test]
    fn finds_the_file_behind_an_address() {
        for (owner, address, file) in [
            ("handbook.adoc", "art/pump.png", Some("art/pump.png")),
            ("parts/one.ad", "../art/pump.png", Some("art/pump.png")),
            (
                "parts/one.ad",
                "Panel%20close.png",
                Some("parts/Panel close.png"),
            ),
            ("one.ad", "sk%C3%A4rm.svg?v=2#layer", Some("skärm.svg")),
            ("one.ad", "100%.png", Some("100%.png")),
            ("one.ad", "../elsewhere.png", None),
            ("one.ad", "https://example.org/art.png", None),
            ("one.ad", "//example.org/art.png", None),
            ("one.ad", "/art.png", None),
            ("one.ad", "data:image/png;base64,AA==", None),
            ("one.ad", "", None),
        ] {
            assert_eq!(
                file_at(owner, address).as_deref(),
                file,
                "{owner} {address}"
            );
        }
    }

    #[test]
    fn refuses_opaque_or_out_of_project_directories_and_an_unproven_image_site() {
        for directory in [
            "../../outside",
            "https://example.org/images",
            "/outside",
            "{asset-dir}",
        ] {
            assert!(
                relative_target("chapters/manual.adoc", directory, "../art/close.png").is_err()
            );
        }
        assert!(
            target(
                "----\nimage::position.png[]\n----",
                "position.png",
                "manual.adoc",
                "art/close.png",
                None,
                &Default::default()
            )
            .is_err()
        );
    }

    #[test]
    fn computes_project_image_folders_from_the_document_directory() {
        assert_eq!(folder_target("manual.adoc", ""), Some(String::new()));
        assert_eq!(folder_target("chapters/manual.adoc", ""), Some("..".into()));
        assert_eq!(
            folder_target("chapters/manual.adoc", "chapters"),
            Some(String::new())
        );
        assert_eq!(
            folder_target("chapters/manual.adoc", "media/Project art"),
            Some("../media/Project art".into())
        );
    }
}
