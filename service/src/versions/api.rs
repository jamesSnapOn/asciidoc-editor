//! The addresses for versions. Everything that the project service lets a page
//! do with them goes through here.
use super::{
    history::about,
    model::{Restored, Status, Version, VersionKind},
    record::check_writer,
    uses::uses,
    *,
};
use crate::{
    files,
    http::{self, Error, Request, Result, Turn, bad, forbidden, json_response, missing},
};
use hyper::{Method, header::HeaderValue};
use percent_encoding::percent_decode_str;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::{collections::VecDeque, sync::OnceLock};

const VERSIONS: &str = "/api/versions";
/// Pictures, video and sound as they were in a version, whose id comes next.
const MEDIA: &str = "/_ade-version/";
/// The largest request body, and the most files that one request can name. The
/// editor doesn't list more files than this in a project either.
pub(crate) const LARGEST_REQUEST: usize = 16 << 20;
const MOST_FILES: usize = 50_000;
/// How many versions an editor can still ask for by their mark. It asks as soon
/// as an answer is lost, so only what several windows do at once counts.
const REMEMBERED: usize = 50;
const LONGEST_MARK: usize = 100;

impl From<Problem> for Error {
    fn from(Problem(status, message): Problem) -> Self {
        Self(status, message)
    }
}

#[derive(Default)]
pub(crate) struct Api {
    /// Looking for Git takes a moment, so opening a project doesn't wait for it.
    versions: OnceLock<Versions>,
    /// Who saves versions, when the settings file can't keep it.
    writer: Mutex<Option<Writer>>,
    /// The latest versions, by the mark that came with the request for them.
    made: Mutex<VecDeque<(String, Version)>>,
}

impl Api {
    /// True for an address that is answered here.
    pub fn has(path: &str) -> bool {
        path.starts_with(MEDIA)
            || path
                .strip_prefix(VERSIONS)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    /// True for an address here that changes the project. The caller holds
    /// `writes` for all of such a request, so that a document is never saved
    /// halfway through a version. `/made` changes nothing, but it has to wait
    /// for a version that is still being made.
    pub fn changes(path: &str) -> bool {
        let name = path.strip_prefix(VERSIONS).unwrap_or_default();
        matches!(
            name,
            "/start" | "/use" | "/return" | "/save" | "/made" | "/restore"
        )
    }

    /// Answers an admitted request.
    pub fn answer(
        &self,
        cfg: &Config,
        writes: &Turn,
        req: &Request,
        path: &str,
        args: &str,
    ) -> Result {
        let project = Session {
            api: self,
            versions: self.versions.get_or_init(|| Versions::new(cfg)),
            cfg,
            writes,
        };
        let get = matches!(*req.method(), Method::GET | Method::HEAD);
        if let Some(rest) = path.strip_prefix(MEDIA) {
            return if get {
                project.media(req, rest)
            } else {
                Err(missing(()))
            };
        }
        let name = path.strip_prefix(VERSIONS).unwrap_or_default();
        match (get, name) {
            (true, "") => project.look(),
            (true, "/file") => project.file(args),
            (false, _) if req.method() != Method::POST => Err(missing(())),
            (false, "/start") => project.start(req),
            (false, "/use") => project.adopt(req),
            (false, "/return") => project.go_back(req),
            (false, "/save") => project.save(req),
            (false, "/made") => project.made(req),
            (false, "/list") => project.list(req),
            (false, "/pictures") => project.pictures(req),
            (false, "/names") => project.names(req),
            (false, "/uses") => project.uses(req),
            (false, "/titles") => project.titles(req),
            (false, "/restore") => project.restore(req),
            _ => Err(missing(())),
        }
    }
}

struct Session<'a> {
    api: &'a Api,
    versions: &'a Versions,
    cfg: &'a Config,
    writes: &'a Turn,
}

impl Session<'_> {
    fn look(&self) -> Result {
        let (status, left) = self.versions.status()?;
        // It never waits for a change. The next look can still do this.
        if left
            && !self.cfg.read_only
            && let Ok(_turn) = self.writes.try_lock()
        {
            self.versions.repair();
        }
        self.known(200, status)
    }

    fn start(&self, req: &Request) -> Result {
        self.check_editing()?;
        let mut data = http::fields(req, &["projectName", "name", "email"])?;
        let name: String = take(&mut data, "projectName")?;
        let writer = writer(&mut data)?;
        self.versions.start(&name, &self.cfg.document, &writer)?;
        self.keep(writer);
        self.status(201)
    }

    /// Uses the history that the project already has. When versions are on
    /// already, this only changes who saves them.
    fn adopt(&self, req: &Request) -> Result {
        self.check_editing()?;
        let writer = writer(&mut http::fields(req, &["name", "email"])?)?;
        check_writer(&writer)?;
        self.versions.adopt(&self.cfg.document)?;
        self.keep(writer);
        self.status(200)
    }

    fn go_back(&self, req: &Request) -> Result {
        self.check_editing()?;
        http::fields(req, &[])?;
        self.versions.go_back()?;
        self.status(200)
    }

    fn save(&self, req: &Request) -> Result {
        self.check_editing()?;
        let mut data = http::fields(req, &["note", "files", "mark"])?;
        let note: String = take(&mut data, "note")?;
        let files = names(take(&mut data, "files")?)?;
        let mark = mark(&mut data)?;
        // A request that comes twice is still one press.
        if let Some(version) = mark.as_deref().and_then(|mark| self.marked(mark)) {
            return answer(201, version);
        }
        let line = self.versions.line()?;
        let kind = VersionKind::Saved;
        let version = self
            .versions
            .save(&line, &self.writer()?, &note, &files, kind)?;
        self.remember(mark, &version);
        answer(201, version)
    }

    /// The version that a request to save or restore has made, for an editor
    /// that never got the answer. `null` when there is none.
    fn made(&self, req: &Request) -> Result {
        let mark = short(take(&mut http::fields(req, &["mark"])?, "mark")?)?;
        answer(200, self.marked(&mark))
    }

    fn marked(&self, mark: &str) -> Option<Version> {
        let made = self.api.made.lock().unwrap();
        let found = made.iter().find(|(known, _)| known == mark);
        found.map(|(_, version)| version.clone())
    }

    fn remember(&self, mark: Option<String>, version: &Version) {
        if let Some(mark) = mark {
            let mut made = self.api.made.lock().unwrap();
            made.truncate(REMEMBERED - 1);
            made.push_front((mark, version.clone()));
        }
    }

    fn restore(&self, req: &Request) -> Result {
        self.check_editing()?;
        let mut data = http::fields(req, &["version", "files", "mark"])?;
        let id: String = take(&mut data, "version")?;
        let files = names(take(&mut data, "files")?)?;
        let mark = mark(&mut data)?;
        // One press never writes over what the writer did after it. What the
        // files got then isn't known any more.
        if let Some(version) = mark.as_deref().and_then(|mark| self.marked(mark)) {
            let files = Vec::new();
            return answer(200, Restored { version, files });
        }
        let line = self.versions.line()?;
        let restored = self.versions.restore(&line, &self.writer()?, &id, &files)?;
        self.remember(mark, &restored.version);
        answer(200, restored)
    }

    fn list(&self, req: &Request) -> Result {
        let mut data = http::fields(req, &["files", "before"])?;
        let files = take::<Option<_>>(&mut data, "files")?.map(names);
        let files = files.transpose()?;
        let before: Option<String> = take(&mut data, "before")?;
        let line = self.versions.reading_line()?;
        let page = self
            .versions
            .list(&line, files.as_deref(), before.as_deref())?;
        answer(200, page)
    }

    fn pictures(&self, req: &Request) -> Result {
        let mut data = http::fields(req, &["version", "files"])?;
        let id: Option<String> = take(&mut data, "version")?;
        let files = names(take(&mut data, "files")?)?;
        answer(200, self.versions.pictures(id.as_deref(), &files)?)
    }

    /// What a version calls the files.
    fn names(&self, req: &Request) -> Result {
        let mut data = http::fields(req, &["version", "files"])?;
        let id: String = take(&mut data, "version")?;
        let files = names(take(&mut data, "files")?)?;
        answer(200, self.versions.names(&id, &files)?)
    }

    fn uses(&self, req: &Request) -> Result {
        let mut data = http::fields(req, &["files"])?;
        let files = names(take(&mut data, "files")?)?;
        let (root, main) = (&self.cfg.project_root, &self.cfg.document);
        answer(200, uses(root, main, &files))
    }

    /// What the documents and their parts are called now.
    fn titles(&self, req: &Request) -> Result {
        let files = names(take(&mut http::fields(req, &["files"])?, "files")?)?;
        answer(200, self.versions.titles(&files))
    }

    /// A text as it was in a version. `include` is what an include in the
    /// document `from` says. Without `from`, it starts at the project folder.
    fn file(&self, args: &str) -> Result {
        let mut params = http::query(args)?;
        let from = params.remove("from").unwrap_or_default();
        let (Some(id), Some(include), true) = (
            params.remove("version"),
            params.remove("include"),
            params.is_empty(),
        ) else {
            return Err(unexpected());
        };
        let unreadable = |name: &str| Error::from(about(404, NOT_READABLE, name));
        if !from.is_empty() && !is_document(&from) {
            return Err(unreadable(&from));
        }
        let name = files::resolve_from(&self.cfg.project_root, &from, &include)
            .map_err(|_| unreadable(&include))?;
        if files::mime(&name).is_some() {
            return Err(unreadable(&name));
        }
        let found = self.versions.read(&id, &name)?;
        let (document, bytes) = found.ok_or_else(|| about(404, NOT_IN_VERSION, &name))?;
        let source = if is_document(&document) {
            std::str::from_utf8(&bytes).map_err(|_| "The source file must be UTF-8 AsciiDoc.")
        } else {
            files::text(&bytes).map_err(|_| "The included resource must be UTF-8 text.")
        };
        let source = source.map_err(|message| Error(422, message.into()))?;
        Ok(json_response(
            200,
            json!({"document": document, "source": source}),
        ))
    }

    fn media(&self, req: &Request, rest: &str) -> Result {
        let (id, path) = rest.split_once('/').ok_or_else(|| missing(()))?;
        let path = percent_decode_str(path).decode_utf8().map_err(missing)?;
        let mime = files::mime(&path).ok_or_else(|| missing(()))?;
        let content = self.versions.media(id, &path)?;
        let content = content.ok_or_else(|| about(404, NOT_IN_VERSION, &path))?;
        let mut response = http::media(req, mime, content);
        // The id fixes the content, so the browser never needs to ask again.
        response.headers_mut().insert(
            "cache-control",
            HeaderValue::from_static("private, max-age=31536000, immutable"),
        );
        Ok(response)
    }

    fn status(&self, code: u16) -> Result {
        self.known(code, self.versions.status()?.0)
    }

    fn known(&self, code: u16, status: Status) -> Result {
        let writer = self.writer().ok();
        answer(code, Status { writer, ..status })
    }

    fn check_editing(&self) -> Result<()> {
        if self.cfg.read_only {
            return Err(forbidden());
        }
        Ok(())
    }

    /// Who saves versions. A name in the settings file that no version could
    /// carry counts as none, so that the editor asks for another one.
    fn writer(&self) -> std::result::Result<Writer, Problem> {
        let kept = self.api.writer.lock().unwrap().clone();
        let saved = || {
            http::read_settings(self.cfg.settings.as_deref()?)
                .ok()?
                .writer
        };
        kept.or_else(saved)
            .filter(|writer| check_writer(writer).is_ok())
            .ok_or_else(|| Problem::new(UNKNOWN_WRITER))
    }

    /// Remembers who saves versions. Without a settings file, or with one that
    /// can't be changed, only until the service stops.
    fn keep(&self, writer: Writer) {
        let saved = self.cfg.settings.as_deref().is_some_and(|file| {
            let same = http::read_settings(file)
                .is_ok_and(|settings| settings.writer.as_ref() == Some(&writer));
            let set = |settings: &mut crate::user_settings::UserSettings| {
                settings.writer = Some(writer.clone());
            };
            same || match http::change_settings(file, set) {
                Ok(_) => true,
                Err(Error(_, message)) => {
                    eprintln!("Versions: the name wasn't saved: {message}");
                    false
                }
            }
        });
        *self.api.writer.lock().unwrap() = (!saved).then_some(writer);
    }
}

pub(super) fn is_document(path: &str) -> bool {
    files::draft(path.rsplit('/').next().unwrap_or_default())
}

fn answer(code: u16, data: impl Serialize) -> Result {
    let data = serde_json::to_value(data).map_err(|error| {
        eprintln!("Versions: the answer can't be sent: {error}");
        Problem::failed()
    })?;
    Ok(json_response(code, data))
}

fn unexpected() -> Error {
    bad("Unexpected request fields")
}

fn take<T: DeserializeOwned>(data: &mut Map<String, Value>, field: &str) -> Result<T> {
    let value = data.remove(field).unwrap_or_default();
    serde_json::from_value(value).map_err(|_| unexpected())
}

fn mark(data: &mut Map<String, Value>) -> Result<Option<String>> {
    take::<Option<_>>(data, "mark")?.map(short).transpose()
}

fn short(mark: String) -> Result<String> {
    if mark.len() > LONGEST_MARK {
        return Err(unexpected());
    }
    Ok(mark)
}

fn writer(data: &mut Map<String, Value>) -> Result<Writer> {
    let (name, email): (String, String) = (take(data, "name")?, take(data, "email")?);
    Ok(Writer {
        name: name.trim().into(),
        email: email.trim().into(),
    })
}

fn names(files: Vec<String>) -> Result<Vec<String>> {
    if files.len() > MOST_FILES {
        return Err(Error(413, TOO_MANY_NAMES.into()));
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_that_cannot_be_sent_is_a_failure() {
        assert!(answer(201, json!({"a": 1})).is_ok_and(|answer| answer.status() == 201));
        // An answer has only names that are texts.
        let wrong = std::collections::BTreeMap::from([(vec![1], 1)]);
        let Err(Error(code, message)) = answer(201, wrong) else {
            panic!("it was sent");
        };
        assert_eq!((code, message.as_str()), (500, git::FAILED));
    }
}
