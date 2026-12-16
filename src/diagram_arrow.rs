//! Graphviz edge attributes exposed by the visual diagram form.

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ArrowStyle {
    pub(crate) ends: String,
    pub(crate) line: String,
    pub(crate) destination: Vec<String>,
    pub(crate) origin: Vec<String>,
    pub(crate) scale: String,
}

impl ArrowStyle {
    pub(crate) const ENDS: &[(&str, &str)] = &[
        ("", "Default"),
        ("forward", "Destination only"),
        ("back", "Origin only"),
        ("both", "Both ends"),
        ("none", "No arrowheads"),
    ];
    pub(crate) const LINES: &[(&str, &str)] = &[
        ("", "Default"),
        ("solid", "Solid"),
        ("dashed", "Dashed"),
        ("dotted", "Dotted"),
        ("bold", "Bold"),
        ("tapered", "Tapered"),
        ("invis", "Invisible"),
    ];
    pub(crate) const MAX_PARTS: usize = 4;

    pub(crate) fn shapes() -> impl Iterator<Item = (&'static str, &'static str)> {
        include_str!("../assets/graphviz-arrow-shapes.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
    }

    pub(crate) fn apply(&mut self, name: &str, value: &str) -> Option<()> {
        match name {
            "dir" if Self::ENDS.iter().any(|&(option, _)| option == value) => {
                self.ends = value.into();
            }
            "style" if Self::LINES.iter().any(|&(option, _)| option == value) => {
                self.line = value.into();
            }
            "arrowhead" => self.destination = parse_shapes(value)?,
            "arrowtail" => self.origin = parse_shapes(value)?,
            "arrowsize" if valid_scale(value) => self.scale = value.into(),
            _ => return None,
        }
        Some(())
    }

    pub(crate) fn attributes(&self) -> Result<Vec<String>, String> {
        let scale = self.scale.trim();
        if !scale.is_empty() && !valid_scale(scale) {
            return Err("Enter a nonnegative decimal for the arrowhead scale.".into());
        }
        let destination = self.destination.concat();
        let origin = self.origin.concat();
        for parts in [&self.destination, &self.origin] {
            if parts.len() > Self::MAX_PARTS
                || parts.len() > 1 && parts.last().is_some_and(|part| part == "none")
            {
                return Err("An arrowhead can have up to four shapes. Put a visible shape after an interior gap.".into());
            }
        }
        Ok([
            ("dir", self.ends.as_str()),
            ("style", self.line.as_str()),
            ("arrowhead", &destination),
            ("arrowtail", &origin),
            ("arrowsize", scale),
        ]
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(name, value)| format!("{name}={value}"))
        .collect())
    }
}

fn valid_scale(value: &str) -> bool {
    value
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b'.')
        && value
            .parse::<f64>()
            .is_ok_and(|scale| scale.is_finite() && scale >= 0.0)
}

fn parse_shapes(mut value: &str) -> Option<Vec<String>> {
    let mut parts = Vec::new();
    while !value.is_empty() && parts.len() < ArrowStyle::MAX_PARTS {
        let (part, _) = ArrowStyle::shapes()
            .filter(|(spelling, _)| value.starts_with(spelling))
            .max_by_key(|(spelling, _)| spelling.len())?;
        parts.push(part.into());
        value = &value[part.len()..];
    }
    (!parts.is_empty() && value.is_empty()).then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_components_and_only_accepts_supported_modifiers() {
        let mut style = ArrowStyle::default();
        assert_eq!(ArrowStyle::shapes().count(), 47);
        assert_eq!(style.apply("arrowhead", "lteeoldiamondnonedot"), Some(()));
        assert_eq!(style.destination, ["ltee", "oldiamond", "none", "dot"]);
        assert_eq!(
            style.attributes().unwrap(),
            ["arrowhead=lteeoldiamondnonedot"]
        );
        assert!(style.apply("arrowhead", "ldot").is_none());
        assert!(style.apply("arrowtail", "otree").is_none());
        assert!(
            style
                .apply("arrowtail", "normalnormalnormalnormalnormal")
                .is_none()
        );
        assert!(style.apply("arrowsize", ".5").is_some());
        assert!(style.apply("arrowsize", "inf").is_none());
    }
}
