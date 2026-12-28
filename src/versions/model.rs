//! What the editor and the project service tell each other about versions.
//!
//! Pure model: only std, serde and the writer from the user settings, so the
//! service crate can share it.

use crate::user_settings::Writer;
use serde::{Deserialize, Serialize};

/// Whether this project keeps versions, and if not, why.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Availability {
    /// The computer lacks what keeping versions needs.
    NoGit {
        message: String,
    },
    /// Versions can be turned on.
    Off {
        project_name: String,
    },
    /// The folder already has a history that the writer has not chosen to use.
    Found {
        connection: Option<String>,
    },
    On,
    /// Versions are on but nothing can be saved now.
    Paused {
        message: String,
        can_return: bool,
    },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub availability: Availability,
    pub writer: Option<Writer>,
    /// What differs from the last version.
    pub changes: Vec<Change>,
    /// The id of the last version. The writer never sees it.
    pub last: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum FileKind {
    Text,
    Picture,
    Other,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum What {
    Added,
    Changed,
    Removed,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    /// Relative to the project folder.
    pub path: String,
    pub kind: FileKind,
    pub what: What,
    /// The title of a document.
    pub title: Option<String>,
    /// The titles of the sections that changed.
    pub sections: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum VersionKind {
    Saved,
    First,
    BeforeRestoring,
    Restored,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    /// Names the version to the service. The writer never sees it.
    pub id: String,
    pub note: String,
    pub kind: VersionKind,
    pub author: String,
    pub time: String,
    /// How many files the version changed.
    pub files: usize,
    /// How many other documents it changed than the one asked about.
    pub other_documents: usize,
}

/// A stretch of the timeline, newest first.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub versions: Vec<Version>,
    pub more: bool,
}

/// The documents that use a file.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Uses {
    pub documents: Vec<String>,
    /// Some could not be checked, so there may be others.
    pub possibly_more: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RestoredFile {
    pub path: String,
    /// The revision the file had before, if it existed.
    pub previous: Option<String>,
    /// The revision it has now.
    pub revision: String,
    /// The restored text, unless it is a picture or no text at all.
    pub source: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Restored {
    /// The version that records the restoring.
    pub version: Version,
    pub files: Vec<RestoredFile>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_wire_names_are_camel_case() {
        let off = Availability::Off {
            project_name: "Field guide".into(),
        };
        assert_eq!(
            serde_json::to_value(&off).unwrap(),
            json!({"state": "off", "projectName": "Field guide"})
        );
        let paused = json!({"state": "paused", "message": "m", "canReturn": true});
        assert_eq!(
            serde_json::from_value::<Availability>(paused).unwrap(),
            Availability::Paused {
                message: "m".into(),
                can_return: true
            }
        );
        let no_git = Availability::NoGit {
            message: "m".into(),
        };
        assert_eq!(serde_json::to_value(&no_git).unwrap()["state"], "noGit");
        assert_eq!(
            serde_json::to_value(VersionKind::BeforeRestoring).unwrap(),
            "beforeRestoring"
        );
        let version = Version {
            id: "1".into(),
            note: "n".into(),
            kind: VersionKind::Saved,
            author: "Kim Berg".into(),
            time: "t".into(),
            files: 1,
            other_documents: 2,
        };
        assert_eq!(serde_json::to_value(&version).unwrap()["otherDocuments"], 2);
    }
}
