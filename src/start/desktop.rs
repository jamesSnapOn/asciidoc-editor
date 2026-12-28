//! The desktop adapter: the launcher's workspace API over loopback HTTP.
//! The launcher names the API's base in `meta[name="asciidoc-launcher"]`.

use wasm_bindgen::JsValue;
use web_sys::{Headers, RequestInit};

use super::port::{Outcome, Workspace, WorkspaceState};
use crate::{
    http::{fetch, json, json_request, request},
    project::Reply,
    user_settings::Writer,
};

pub(crate) struct DesktopWorkspace {
    /// Such as `/api/workspace`, without a trailing slash.
    base: String,
}

impl DesktopWorkspace {
    pub(crate) fn new(base: &str) -> DesktopWorkspace {
        DesktopWorkspace {
            base: base.trim_end_matches('/').to_string(),
        }
    }

    async fn answer(&self, path: &str, init: &RequestInit) -> Result<JsValue, String> {
        let response = fetch(&format!("{}{path}", self.base), init).await?;
        json(&response)
            .await
            .map_err(|_| super::port::UNREADABLE.to_string())
    }

    async fn outcome(&self, path: &str, init: &RequestInit) -> Result<Outcome, String> {
        Outcome::from_json(&self.answer(path, init).await?)
    }
}

fn post() -> RequestInit {
    let init = request();
    init.set_method("POST");
    init
}

/// `{"token","document","save"}`: the shared helper sends only strings.
fn configure_request(token: &str, document: &str, save: bool) -> Result<RequestInit, String> {
    let failure = |_| "Could not prepare the project service request.".to_string();
    let body = configure_body(token, document, save);
    let headers = Headers::new().map_err(failure)?;
    headers
        .set("Content-Type", "application/json")
        .map_err(failure)?;
    let init = post();
    init.set_headers(headers.as_ref());
    init.set_body(&JsValue::from_str(&body));
    Ok(init)
}

fn configure_body(token: &str, document: &str, save: bool) -> String {
    serde_json::json!({ "token": token, "document": document, "save": save }).to_string()
}

/// The launcher takes a title, or a title with both fields of a writer.
fn create_fields<'a>(title: &'a str, writer: Option<&'a Writer>) -> Vec<(&'a str, &'a str)> {
    let mut fields = vec![("title", title)];
    if let Some(writer) = writer {
        fields.extend([("name", writer.name.as_str()), ("email", &writer.email)]);
    }
    fields
}

/// The path of one listed project's route, with its id percent-encoded.
fn project_path(id: &str, action: Option<&str>) -> String {
    let mut path = format!("/projects/{}", encode(id));
    if let Some(action) = action {
        path.push('/');
        path.push_str(action);
    }
    path
}

/// Percent-encodes everything but RFC 3986's unreserved characters.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

impl Workspace for DesktopWorkspace {
    fn load(&self) -> Reply<'_, WorkspaceState> {
        Box::pin(async move { WorkspaceState::from_json(&self.answer("", &request()).await?) })
    }

    fn save_preferences<'a>(&'a self, language: &'a str, appearance: &'a str) -> Reply<'a, ()> {
        Box::pin(async move {
            let init = json_request("PUT", &[("language", language), ("appearance", appearance)])?;
            WorkspaceState::from_json(&self.answer("/settings", &init).await?).map(|_| ())
        })
    }

    fn open_project<'a>(&'a self, id: &'a str) -> Reply<'a, Outcome> {
        Box::pin(async move { self.outcome(&project_path(id, Some("open")), &post()).await })
    }

    fn open_folder(&self) -> Reply<'_, Outcome> {
        Box::pin(async move { self.outcome("/open-folder", &post()).await })
    }

    fn configure<'a>(
        &'a self,
        token: &'a str,
        document: &'a str,
        save: bool,
    ) -> Reply<'a, Outcome> {
        Box::pin(async move {
            let init = configure_request(token, document, save)?;
            self.outcome("/configure", &init).await
        })
    }

    fn create_project<'a>(
        &'a self,
        title: &'a str,
        writer: Option<&'a Writer>,
    ) -> Reply<'a, Outcome> {
        Box::pin(async move {
            let init = json_request("POST", &create_fields(title, writer))?;
            self.outcome("/create", &init).await
        })
    }

    fn open_file(&self) -> Reply<'_, Outcome> {
        Box::pin(async move { self.outcome("/open-file", &post()).await })
    }

    fn locate<'a>(&'a self, id: &'a str) -> Reply<'a, Outcome> {
        Box::pin(async move {
            self.outcome(&project_path(id, Some("locate")), &post())
                .await
        })
    }

    fn remove<'a>(&'a self, id: &'a str) -> Reply<'a, ()> {
        Box::pin(async move {
            let init = request();
            init.set_method("DELETE");
            WorkspaceState::from_json(&self.answer(&project_path(id, None), &init).await?)
                .map(|_| ())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_ids_are_percent_encoded() {
        assert_eq!(
            project_path("0123abcd", Some("open")),
            "/projects/0123abcd/open"
        );
        assert_eq!(
            project_path("a b/c?d%é", Some("locate")),
            "/projects/a%20b%2Fc%3Fd%25%C3%A9/locate"
        );
        assert_eq!(project_path("../x", None), "/projects/..%2Fx");
    }

    #[test]
    fn configure_sends_exactly_three_fields() {
        let body: serde_json::Value =
            serde_json::from_str(&configure_body("t\"1", "dir/a.adoc", false)).unwrap();
        assert_eq!(
            body,
            serde_json::json!({"token": "t\"1", "document": "dir/a.adoc", "save": false})
        );
    }

    #[test]
    fn create_sends_a_writer_only_when_there_is_one() {
        assert_eq!(create_fields("Guide", None), [("title", "Guide")]);
        let writer = Writer {
            name: "Kim Berg".into(),
            email: String::new(),
        };
        assert_eq!(
            create_fields("Guide", Some(&writer)),
            [("title", "Guide"), ("name", "Kim Berg"), ("email", "")]
        );
    }

    #[test]
    fn the_base_loses_a_trailing_slash() {
        assert_eq!(
            DesktopWorkspace::new("/api/workspace/").base,
            "/api/workspace"
        );
    }
}
