//! An explicit, publishing-verified conversion of underlined headings.

use std::borrow::Cow;

#[derive(Clone, Debug, Default)]
pub(crate) enum Check {
    #[default]
    Regular,
    Pending,
    Ready(Conversion),
    Blocked(String),
}

#[derive(Clone, Debug)]
pub(crate) struct Conversion {
    pub(crate) headings: Vec<Heading>,
}

#[derive(Clone, Debug)]
pub(crate) struct Heading {
    pub(crate) line: usize,
    pub(crate) level: usize,
    pub(crate) text: String,
    pub(crate) underline: String,
    pub(crate) document_title: bool,
    pub(crate) id: Option<String>,
}

/// A possible pair triggers a publisher check. It cannot authorize conversion.
pub(crate) fn needs_check(source: &str) -> bool {
    let mut lines = source.lines().map(str::trim_end);
    let mut comment = None;
    let mut continuation = false;
    let first = lines.by_ref().find(|line| {
        if let Some(delimiter) = comment {
            if *line == delimiter {
                comment = None;
            }
            return false;
        }
        if line.len() >= 4 && line.bytes().all(|byte| byte == b'/') {
            comment = Some(*line);
            return false;
        }
        if continuation || line.starts_with(':') {
            continuation = line.ends_with(" \\");
            return false;
        }
        !line.is_empty()
            && !line.starts_with("//")
            && !(line.starts_with('[') && line.ends_with(']'))
    });
    let candidate = first
        .zip(lines.next())
        .is_some_and(|(title, underline)| legacy_level(title, underline) == Some(0));
    candidate
        && asciidoc_html5::load_with(source, &crate::render::preview_options())
            .header()
            .title_source()
            .is_none()
}

/// The lexical hint skips fenced literal data. The Ruby AST supplies the
/// authoritative heading locations when a document actually contains any.
pub(crate) fn needs_section_check(source: &str) -> bool {
    possible_sections(source).next().is_some()
}

pub(crate) fn possible_sections(source: &str) -> impl Iterator<Item = usize> + '_ {
    let mut lines = source.lines().map(str::trim_end).enumerate().peekable();
    let mut fence = None;
    std::iter::from_fn(move || {
        while let Some((index, line)) = lines.next() {
            if let Some(delimiter) = fence {
                if line == delimiter {
                    fence = None;
                }
                continue;
            }
            if line.len() >= 4
                && let Some(byte) = line.bytes().next()
                && matches!(byte, b'-' | b'.' | b'+' | b'/')
                && line.bytes().all(|other| other == byte)
            {
                fence = Some(line);
                continue;
            }
            if !line.starts_with("//")
                && lines
                    .peek()
                    .is_some_and(|(_, underline)| legacy_level(line, underline).is_some())
            {
                lines.next();
                return Some(index + 1);
            }
        }
        None
    })
}

fn legacy_level(title: &str, underline: &str) -> Option<usize> {
    let marker = underline.bytes().next()?;
    if title.starts_with('.')
        || !title.chars().any(char::is_alphanumeric)
        || !underline.bytes().all(|byte| byte == marker)
        || title.chars().count().abs_diff(underline.len()) > 1
    {
        return None;
    }
    b"=-~^+".iter().position(|byte| *byte == marker)
}

impl Check {
    pub(crate) fn requires_title_conversion(&self, possible_title: bool) -> bool {
        match self {
            Self::Ready(conversion) => conversion.includes_title(),
            Self::Regular => false,
            _ => possible_title,
        }
    }
}

impl Conversion {
    pub(crate) fn includes_title(&self) -> bool {
        self.headings.iter().any(|heading| heading.document_title)
    }

    pub(crate) fn convert(&self, source: &str) -> Option<String> {
        if self.headings.is_empty()
            || self.headings.windows(2).any(|entries| {
                entries[0]
                    .line
                    .checked_add(1)
                    .is_none_or(|end| end >= entries[1].line)
            })
        {
            return None;
        }
        let mut lines: Vec<_> = source.split('\n').map(Cow::Borrowed).collect();
        for heading in self.headings.iter().rev() {
            let start = heading.line.checked_sub(1)?;
            let end = start.checked_add(2)?;
            let [title, underline] = lines.get(start..end)? else {
                return None;
            };
            if title.as_ref() != heading.text
                || underline.as_ref() != heading.underline
                || legacy_level(title.trim_end(), underline.trim_end()) != Some(heading.level)
                || heading.document_title && heading.level != 0
            {
                return None;
            }
            let marker = "=".repeat(heading.level + 1);
            let title = format!("{marker} {title}");
            lines.splice(start..end, [Cow::Owned(title)]);
        }
        Some(lines.join("\n"))
    }

    /// Keep each line slot while giving the canvas parser a heading it knows.
    pub(crate) fn project_sections(&self, source: &str) -> Option<String> {
        if self.headings.is_empty() || self.includes_title() {
            return None;
        }
        let mut lines: Vec<_> = source.split('\n').map(Cow::Borrowed).collect();
        for heading in &self.headings {
            let first = heading.line.checked_sub(1)?;
            let [title, underline] = lines.get_mut(first..first + 2)? else {
                return None;
            };
            if !heading.matches_pair(title, underline) {
                return None;
            }
            let marker = heading.projection_marker();
            if source.lines().any(|line| line.trim_end() == marker) {
                return None;
            }
            *title = Cow::Owned(format!("{} {title}", "=".repeat(heading.level + 1)));
            *underline = Cow::Owned(format!("{marker}{}", carriage_return(underline)));
        }
        Some(lines.join("\n"))
    }

    pub(crate) fn rename_section(
        &self,
        source: &str,
        line: usize,
        text: &str,
        anchor: &str,
    ) -> Option<(String, Self)> {
        let text = text.trim_end_matches([' ', '\t', '\u{a0}']);
        if text
            .chars()
            .any(|character| character.is_control() && character != '\t')
            || !text.chars().next().is_some_and(char::is_alphanumeric)
            || text.split_once("::").is_some_and(|(name, _)| {
                name.chars()
                    .all(|character| character.is_alphanumeric() || character == '-')
            })
        {
            return None;
        }
        let mut proof = self.clone();
        let heading = proof
            .headings
            .iter_mut()
            .find(|heading| heading.line == line)?;
        let mut lines: Vec<_> = source.split('\n').map(Cow::Borrowed).collect();
        let first = line.checked_sub(1)?;
        let [title, underline] = lines.get_mut(first..first + 2)? else {
            return None;
        };
        if !heading.matches_pair(title, underline) {
            return None;
        }
        let authored_title = heading.text.trim_end();
        if text
            == authored_title
                .strip_suffix(anchor)
                .unwrap_or(authored_title)
        {
            return Some((source.to_owned(), proof));
        }
        let authored_underline = heading.underline.trim_end();
        let renamed = format!("{text}{anchor}");
        let length = authored_underline
            .len()
            .checked_add(renamed.chars().count())?;
        let length = length.checked_sub(authored_title.chars().count())?;
        let marker = authored_underline.chars().next()?;
        let adjusted = marker.to_string().repeat(length);
        if legacy_level(&renamed, &adjusted) != Some(heading.level) {
            return None;
        }
        heading.text = format!("{renamed}{}", &heading.text[authored_title.len()..]);
        heading.underline = format!(
            "{adjusted}{}",
            &heading.underline[authored_underline.len()..]
        );
        *title = Cow::Owned(format!("{}{}", heading.text, carriage_return(title)));
        *underline = Cow::Owned(format!(
            "{}{}",
            heading.underline,
            carriage_return(underline)
        ));
        Some((lines.join("\n"), proof))
    }
}

impl Heading {
    pub(crate) fn projection_marker(&self) -> String {
        format!("// asciidoc-editor legacy underline at {}", self.line)
    }

    fn matches_pair(&self, title: &str, underline: &str) -> bool {
        !self.document_title
            && self.level > 0
            && self.text == title.trim_end_matches('\r')
            && self.underline == underline.trim_end_matches('\r')
            && legacy_level(title.trim_end(), underline.trim_end()) == Some(self.level)
    }
}

fn carriage_return(line: &str) -> &'static str {
    if line.ends_with('\r') { "\r" } else { "" }
}

pub(crate) struct PublishedHeading {
    pub(crate) line: usize,
    pub(crate) source: String,
    pub(crate) id: String,
}

/// Optional proof of the destinations generated by the publisher.
pub(crate) type TopicCheck = (Check, Vec<PublishedHeading>);
pub(crate) type CheckTopic = for<'a> fn(&'a str, &'a str) -> crate::project::Reply<'a, TopicCheck>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_and_renames_a_verified_legacy_section_without_migrating_the_source() {
        let source = "[[calibration]]\r\nCalibration check  \r\n------------------\t\r\n\r\nCheck the gauge.\r\n";
        let proof = Conversion {
            headings: vec![Heading {
                line: 2,
                level: 1,
                text: "Calibration check  ".into(),
                underline: "------------------\t".into(),
                document_title: false,
                id: Some("calibration".into()),
            }],
        };
        assert_eq!(
            proof.project_sections(source).as_deref(),
            Some(
                "[[calibration]]\r\n== Calibration check  \r\n// asciidoc-editor legacy underline at 2\r\n\r\nCheck the gauge.\r\n"
            )
        );
        let (updated, proof) = proof.rename_section(source, 2, "Valve check", "").unwrap();
        assert_eq!(
            updated,
            "[[calibration]]\r\nValve check  \r\n------------\t\r\n\r\nCheck the gauge.\r\n"
        );
        assert!(
            proof
                .project_sections(&updated)
                .unwrap()
                .contains("== Valve check  ")
        );
        assert!(proof.project_sections(source).is_none());
    }

    #[test]
    fn legacy_title_requires_identical_lines_at_a_certified_position() {
        let title = Conversion {
            headings: vec![Heading {
                line: 2,
                level: 0,
                text: "Workshop notes  ".into(),
                underline: "==============  ".into(),
                document_title: true,
                id: None,
            }],
        };
        let source = "// Comment\nWorkshop notes  \n==============  \nMorgan Example\nv1.0, 2026-12-04\n\nBody.\n";
        assert!(needs_check(source));
        let expected =
            "// Comment\n= Workshop notes  \nMorgan Example\nv1.0, 2026-12-04\n\nBody.\n";
        assert_eq!(title.convert(source).as_deref(), Some(expected));
        assert!(!needs_check(expected));
        assert!(
            title
                .convert(&source.replace("Workshop", "Elsewhere"))
                .is_none()
        );
        assert!(title.convert(&format!("\n{source}")).is_none());
        assert!(!needs_check(
            "An untitled opening.\n\nExample text\n============\n"
        ));
    }

    #[test]
    fn converts_sorted_sections_while_preserving_their_anchor_and_body() {
        let source = "= Guide\n\n[[panel]]\nPanel inspection\n----------------\n\nSignal flow\n~~~~~~~~~~~\n\n----\nInside the listing\n------------------\n----\n";
        let expected = "= Guide\n\n[[panel]]\n== Panel inspection\n\n=== Signal flow\n\n----\nInside the listing\n------------------\n----\n";
        assert!(needs_section_check(source));
        assert!(!needs_section_check(expected));
        let mut conversion = Conversion {
            headings: vec![
                Heading {
                    line: 4,
                    level: 1,
                    text: "Panel inspection".into(),
                    underline: "----------------".into(),
                    document_title: false,
                    id: Some("panel".into()),
                },
                Heading {
                    line: 7,
                    level: 2,
                    text: "Signal flow".into(),
                    underline: "~~~~~~~~~~~".into(),
                    document_title: false,
                    id: Some("_signal_flow".into()),
                },
            ],
        };
        assert_eq!(conversion.convert(source).as_deref(), Some(expected));
        assert!(!Check::Ready(conversion.clone()).requires_title_conversion(false));
        conversion.headings.reverse();
        assert!(conversion.convert(source).is_none());
    }
}
