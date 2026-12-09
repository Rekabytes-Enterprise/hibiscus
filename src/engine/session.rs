use super::config::{self, Config, Model, Provider};
use crate::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

/// Which session an engine opens.
#[derive(Clone)]
pub(crate) enum SessionStart {
    New,
    Canvas,
    Latest,
    Selected(PathBuf),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionKind {
    #[default]
    Chat,
    Canvas,
}

pub(crate) fn kind_from_header(header: &Value, path: &Path) -> Result<SessionKind> {
    if let Some(kind) = header.get("kind") {
        return serde_json::from_value(kind.clone()).map_err(|_| "Invalid session type".into());
    }
    Ok(
        if crate::desktop::canvas_board(path).is_ok_and(|board| board.is_file()) {
            SessionKind::Canvas
        } else {
            SessionKind::Chat
        },
    )
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Block {
    #[serde(rename = "text")]
    Text { text: String },
    /// The model's reasoning for this turn. Kept for display and, where the
    /// provider needs it, passed back through the raw provider data.
    #[serde(rename = "thinking")]
    Thinking { text: String },
    #[serde(rename = "image", rename_all = "camelCase")]
    Image { mime_type: String, data: String },
    #[serde(rename = "toolCall")]
    ToolCall {
        id: String,
        name: String,
        arguments: Value,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "role")]
pub enum Message {
    #[serde(rename = "user")]
    User { content: Vec<Block> },
    #[serde(rename = "assistant")]
    Assistant {
        content: Vec<Block>,
        #[serde(rename = "stopReason")]
        stop_reason: String,
        #[serde(default)]
        provider_data: Option<Value>,
    },
    #[serde(rename = "toolResult", rename_all = "camelCase")]
    ToolResult {
        tool_call_id: String,
        tool_name: String,
        content: Vec<Block>,
        is_error: bool,
        details: Value,
    },
}
impl Message {
    pub fn text(&self) -> String {
        let blocks = match self {
            Self::User { content }
            | Self::Assistant { content, .. }
            | Self::ToolResult { content, .. } => content,
        };
        blocks
            .iter()
            .filter_map(|b| {
                if let Block::Text { text } = b {
                    Some(text.as_str())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
#[derive(Clone)]
pub struct Session {
    pub kind: SessionKind,
    pub id: String,
    pub(super) rooxcode_session: super::rooxcode::SessionId,
    pub path: PathBuf,
    pub cwd: PathBuf,
    pub(super) working_repository: Option<PathBuf>,
    pub model: Option<(String, String)>,
    pub thinking: String,
    pub messages: Vec<Message>,
    pub steps: Vec<Value>,
    pub usage: Value,
    pub context: Option<u64>,
    /// A name the user gave the session, shown in place of its first message.
    pub name: Option<String>,
    /// Set by compaction: where the visible conversation restarts, and how many
    /// earlier messages the summary replaced. The retained tail below the
    /// boundary stays in model context but is not shown as chat.
    pub compacted: Option<Compaction>,
}

/// The compaction boundary of a session.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Compaction {
    /// Index in `messages` where post-compaction turns begin. Everything from
    /// the summary up to this index is kept for the model but hidden in the UI.
    pub boundary: usize,
    /// How many earlier messages the summary replaced.
    pub summarized: usize,
    /// The chat's automatic title from before the first compaction. The first
    /// message is the summary afterwards, so the title can't come from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// A session name as stored: one trimmed line of at most 200 characters, or
/// `None` for an empty name, which restores the automatic title.
pub fn clean_name(name: &str) -> Option<String> {
    let line: String = name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line: String = line.trim().chars().take(200).collect();
    let line = line.trim_end();
    (!line.is_empty()).then(|| line.to_owned())
}

/// Where saved sessions live.
fn sessions_dir() -> Result<PathBuf> {
    Ok(crate::paths::home()?.join("sessions"))
}

/// Names a saved session that no engine has open, by rewriting its header.
/// An empty name restores the automatic title.
pub fn rename_saved(path: &Path, name: &str) -> Result<()> {
    rename_in(&sessions_dir()?, path, name)
}

/// Deletes a saved session file.
pub fn delete_saved(path: &Path) -> Result<()> {
    delete_in(&sessions_dir()?, path)
}

fn delete_in(dir: &Path, path: &Path) -> Result<()> {
    Ok(fs::remove_file(owned(dir, path)?)?)
}

/// `path`, resolved, if it is a session file directly inside `dir`.
fn owned(dir: &Path, path: &Path) -> Result<PathBuf> {
    let dir = dir.canonicalize()?;
    let file = path.canonicalize()?;
    if file.parent() != Some(dir.as_path())
        || file.extension().is_none_or(|ext| ext != "jsonl")
        || !file.is_file()
    {
        return Err("Not a saved Hibiscus session".into());
    }
    Ok(file)
}

fn rename_in(dir: &Path, path: &Path, name: &str) -> Result<()> {
    let file = owned(dir, path)?;
    let text = fs::read_to_string(&file)?;
    let (head, rest) = text.split_once('\n').unwrap_or((&text, ""));
    let mut head: Value = serde_json::from_str(head)?;
    if head["type"] != "session" || head["format"] != "hibiscus" {
        return Err("Only Hibiscus sessions can be renamed".into());
    }
    match clean_name(name) {
        Some(name) => head["name"] = name.into(),
        None => {
            if let Some(head) = head.as_object_mut() {
                head.remove("name");
            }
        }
    }
    let mut bytes = serde_json::to_vec(&head)?;
    bytes.push(b'\n');
    bytes.extend_from_slice(rest.as_bytes());
    config::atomic(&file, &bytes)
}

impl Session {
    /// Opens a session for `workspace`, the folder its tools work in.
    pub fn open(
        start: &SessionStart,
        workspace: &std::path::Path,
        config: &Config,
    ) -> Result<Self> {
        let cwd = workspace.canonicalize()?;
        crate::memory::Layout::new(&crate::paths::home()?, &cwd)
            .prepare(&cwd)
            .map_err(|e| format!("Could not prepare Hibiscus memory: {e}"))?;
        let path = match start {
            SessionStart::Selected(p) => Some(p.clone()),
            SessionStart::Latest => crate::chat::saved_sessions::list(&cwd)?
                .first()
                .map(|s| s.path.clone()),
            SessionStart::New | SessionStart::Canvas => None,
        };
        if let Some(path) = path {
            return Self::load(path, cwd);
        }
        let kind = if matches!(start, SessionStart::Canvas) {
            SessionKind::Canvas
        } else {
            SessionKind::Chat
        };
        let mut session = Self::empty(cwd, kind)?;
        session.model = config
            .model
            .as_deref()
            .map(|selection| {
                selection
                    .split_once('/')
                    .map(|(provider, model)| (provider.to_owned(), model.to_owned()))
                    .ok_or("model must be provider/model")
            })
            .transpose()?;
        if kind == SessionKind::Canvas {
            session.save()?;
        }
        Ok(session)
    }
    fn empty(cwd: PathBuf, kind: SessionKind) -> Result<Self> {
        let id = format!("{:x}", config::unique());
        let path = sessions_dir()?.join(format!("{id}.jsonl"));
        Ok(Self {
            kind,
            id,
            rooxcode_session: super::rooxcode::SessionId::new()?,
            path,
            cwd,
            working_repository: None,
            model: None,
            thinking: "off".into(),
            messages: vec![],
            steps: vec![],
            usage: json!({"input":0,"output":0,"cacheRead":0}),
            context: None,
            name: None,
            compacted: None,
        })
    }
    /// Reads an owned session without starting an engine or preparing memory.
    pub(crate) fn read_saved(path: &Path, workspace: &Path) -> Result<Self> {
        Self::load(owned(&sessions_dir()?, path)?, workspace.canonicalize()?)
    }

    fn load(path: PathBuf, cwd: PathBuf) -> Result<Self> {
        let file = fs::File::open(&path)?;
        if file.metadata()?.len() > 128 * 1024 * 1024 {
            return Err("Session exceeds 128 MiB".into());
        }
        let mut lines = BufReader::new(file).lines();
        let head: Value = serde_json::from_str(&lines.next().ok_or("Empty session")??)?;
        if head["format"] != "hibiscus"
            || head["version"] != 1
            || head["cwd"].as_str() != cwd.to_str()
        {
            return Err("Not a supported Hibiscus session for this workspace. Original sessions are never modified.".into());
        }
        // A saved conversation can be opened regardless of its model selection.
        // Keep the saved selection so no other provider is picked implicitly.
        let kind = kind_from_header(&head, &path)?;
        let mut session = Self::empty(cwd, kind)?;
        session.working_repository = serde_json::from_value(head["workingRepository"].clone())?;
        session.path = path;
        session.id = head["id"].as_str().ok_or("Invalid session ID")?.into();
        if let Some(value) = head.get("rooxcodeSession") {
            session.rooxcode_session = serde_json::from_value(value.clone())
                .map_err(|_| "Invalid Rooxcode conversation UUID in session")?;
        }
        session.model = serde_json::from_value(head["model"].clone())?;
        session.thinking = head["thinking"].as_str().unwrap_or("off").into();
        session.steps = serde_json::from_value(head["steps"].clone()).unwrap_or_default();
        session.usage = head["usage"].clone();
        session.context = head["context"].as_u64();
        session.compacted = head
            .get("compacted")
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|_| "Invalid compaction boundary in session")?;
        session.name = head["name"].as_str().and_then(clean_name);
        for line in lines {
            let value: Value = serde_json::from_str(&line?)?;
            if value["type"] == "message" {
                session
                    .messages
                    .push(serde_json::from_value(value["message"].clone())?);
            }
        }
        let mut pending = std::collections::BTreeMap::<String, String>::new();
        for message in &session.messages {
            match message {
                Message::Assistant { content, .. } => {
                    for block in content {
                        if let Block::ToolCall { id, name, .. } = block {
                            pending.insert(id.clone(), name.clone());
                        }
                    }
                }
                Message::ToolResult { tool_call_id, .. } => {
                    pending.remove(tool_call_id);
                }
                _ => {}
            }
        }
        for (id, name) in pending {
            session.messages.push(Message::ToolResult{tool_call_id:id,tool_name:name,content:vec![Block::Text{text:"Interrupted before a result was recorded. Tool outcome is unknown; inspect the workspace before retrying.".into()}],is_error:true,details:json!({})});
        }
        Ok(session)
    }
    pub(crate) fn working_dir(&self) -> &Path {
        self.working_repository.as_deref().unwrap_or(&self.cwd)
    }

    pub(super) fn check_working_dir(&self) -> Result<()> {
        if self.working_repository.as_ref().is_some_and(|repo| {
            repo == &self.cwd
                || repo.canonicalize().as_ref().ok() != Some(repo)
                || !repo.join(".git").exists()
        }) {
            return Err("The saved working repository moved or is unavailable. Choose a working repository in the composer.".into());
        }
        Ok(())
    }

    pub(super) fn set_working_repository(
        &mut self,
        path: Option<&Path>,
        user_selected: bool,
    ) -> Result<()> {
        let repo = path
            .map(|path| -> Result<PathBuf> {
                let requested = self.cwd.join(path);
                let resolved = requested.canonicalize()?;
                if !resolved.starts_with(&self.cwd) {
                    if !user_selected {
                        return Err("An external checkout needs approval. Ask the user to choose it from Working folder → Choose working repository in the composer.".into());
                    }
                    // A relative path or a link into a different folder must not
                    // turn the user's selection into approval of another checkout.
                    if !path.is_absolute() || requested.starts_with(&self.cwd)
                        || !plain_external_path(&requested)
                    {
                        return Err("Choose the external Git checkout directly, using its real path without symlinks or parent traversal.".into());
                    }
                }
                if resolved == self.cwd || !resolved.join(".git").exists() {
                    return Err("Choose the root of a Git checkout.".into());
                }
                let mut git = std::process::Command::new("git");
                crate::sys::own_group(&mut git);
                let output = git
                    .current_dir(&resolved)
                    .env_remove("GIT_DIR")
                    .env_remove("GIT_WORK_TREE")
                    .args(["rev-parse", "--show-prefix"])
                    .output()?;
                if !output.status.success() || !output.stdout.iter().all(u8::is_ascii_whitespace) {
                    return Err("Choose the root of a Git checkout.".into());
                }
                crate::memory::Layout::new(&crate::paths::home()?, &resolved).prepare(&resolved)?;
                Ok(resolved)
            })
            .transpose()?;
        let previous = std::mem::replace(&mut self.working_repository, repo);
        if let Err(error) = self.save() {
            self.working_repository = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        let mut head = json!({"type":"session","format":"hibiscus","version":1,"kind":self.kind,"id":self.id,"rooxcodeSession":self.rooxcode_session,"cwd":self.cwd,"model":self.model,"thinking":self.thinking,"steps":self.steps,"usage":self.usage,"context":self.context});
        if let Some(repo) = &self.working_repository {
            head["workingRepository"] = json!(repo);
        }
        if let Some(name) = &self.name {
            head["name"] = name.as_str().into();
        }
        if let Some(compacted) = &self.compacted {
            head["compacted"] = json!(compacted);
        }
        let mut bytes = serde_json::to_vec(&head)?;
        bytes.push(b'\n');
        for message in &self.messages {
            serde_json::to_writer(&mut bytes, &json!({"type":"message","message":message}))?;
            bytes.push(b'\n');
        }
        config::atomic(&self.path, &bytes)
    }
    pub fn selected<'a>(&self, config: &'a Config) -> Result<(&'a Provider, &'a Model)> {
        let (p, m) = self
            .model
            .as_ref()
            .ok_or("No active model. Use /login to sign in, then choose a model with /models.")?;
        if p == config::RETIRED_CODEX_ID {
            return Err("The legacy Codex provider was retired. Use Continue with ChatGPT in /login or Settings, then select a model.".into());
        }
        let provider = config
            .providers
            .iter()
            .find(|v| &v.id == p)
            .ok_or_else(|| {
                format!(
                    "Provider {p:?} is no longer configured. Choose another model with /models."
                )
            })?;
        let model = provider
            .models
            .iter()
            .find(|v| &v.id == m)
            .ok_or_else(|| if p == super::rooxcode::ID {
                "Rooxcode selected model is unavailable. Open /models to refresh and choose explicitly.".to_owned()
            } else if p == super::chatgpt::ID {
                "The selected ChatGPT model is unavailable. Sign in with ChatGPT or open /models to refresh and choose a model.".to_owned()
            } else if provider.discover_models {
                "The selected local model is unavailable. Check the local server or open /models to choose another model.".to_owned()
            } else if super::catalog::discovered(config, p) {
                "The selected model is not in the provider's model list. Use /login to add its API key, or open /models to choose another.".to_owned()
            } else {
                format!("Model {m:?} from {p:?} is no longer configured. Choose another model with /models.")
            })?;
        Ok((provider, model))
    }
    pub fn state(&self, config: &Config) -> Value {
        let selected = self.selected(config).ok();
        let model_selection_unavailable = self.model.is_some() && selected.is_none();
        let model = selected
            .filter(|(p, _)| config::access(p).is_ok())
            .map(|(p, m)| json!({"provider":p.id,"id":m.id,"contextWindow":m.context_window}));
        let has_credentials = config.providers.iter().any(|p| match p.authentication {
            config::Authentication::Rooxcode | config::Authentication::Local => false,
            _ => config::access(p).is_ok(),
        });
        let has_access = config
            .providers
            .iter()
            .any(|p| !p.models.is_empty() && config::access(p).is_ok());
        let thinking = if self.thinking == "off"
            && self
                .model
                .as_ref()
                .is_some_and(|(p, _)| p == super::rooxcode::ID)
        {
            "default"
        } else {
            &self.thinking
        };
        json!({"sessionFile":if self.path.exists(){Some(&self.path)}else{None},"sessionId":self.id,"sessionKind":self.kind,"workingDirectory":self.working_dir(),"model":model,"modelSelectionUnavailable":model_selection_unavailable,"thinkingLevel":thinking,"hasCredentials":has_credentials,"hasAccess":has_access})
    }
    /// Call only after authoritative discovery or an explicit model change.
    pub fn reconcile_rooxcode_thinking(&mut self, config: &Config) -> bool {
        if self.thinking != "off"
            && self
                .model
                .as_ref()
                .is_some_and(|(p, _)| p == super::rooxcode::ID)
            && !self.selected(config).is_ok_and(|(p, m)| {
                super::thinking::Policy::for_model(p, m).supports_stored(&self.thinking)
            })
        {
            self.thinking = "off".into();
            true
        } else {
            false
        }
    }
    pub fn stats(&self, config: &Config, estimated: Option<u64>) -> Value {
        let window = self
            .selected(config)
            .ok()
            .and_then(|(_, m)| m.context_window);
        let tokens = self.context.or(estimated);
        json!({
            "tokens":self.usage,
            "cost":null,
            "contextUsage":{
                "tokens":tokens,
                "contextWindow":window,
                "estimated":self.context.is_none() && estimated.is_some_and(|count| count > 0),
                "percent":tokens.zip(window).map(|(n,w)|100.0*n as f64/w as f64)
            }
        })
    }
}

fn plain_external_path(path: &Path) -> bool {
    if path
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir))
    {
        return false;
    }
    path.ancestors().all(|ancestor| {
        #[cfg(target_os = "macos")]
        if [Path::new("/tmp"), Path::new("/var")].contains(&ancestor)
            && ancestor.canonicalize().ok().as_deref()
                == Some(
                    Path::new("/private")
                        .join(ancestor.file_name().unwrap())
                        .as_path(),
                )
        {
            return true; // Standard macOS aliases for temporary folders.
        }
        fs::symlink_metadata(ancestor).is_ok_and(|metadata| {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const REPARSE_POINT: u32 = 0x400;
                if metadata.file_attributes() & REPARSE_POINT != 0 {
                    return false;
                }
            }
            !metadata.file_type().is_symlink()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("hibiscus-{name}-{:x}", config::unique()));
        fs::create_dir(&root).unwrap();
        root.canonicalize().unwrap()
    }

    #[test]
    fn rename_names_a_session_and_an_empty_name_restores_its_title() {
        let root = temp("rename");
        let file = root.join("a.jsonl");
        let message = json!({"type":"message","message":{"role":"user","content":"first"}});
        fs::write(
            &file,
            format!(
                "{}\n{message}\n",
                json!({"type":"session","format":"hibiscus","version":1,"id":"a","cwd":root})
            ),
        )
        .unwrap();
        let head = |file: &Path| -> Value {
            serde_json::from_str(fs::read_to_string(file).unwrap().lines().next().unwrap()).unwrap()
        };
        rename_in(&root, &file, "  My\nsession  ").unwrap();
        assert_eq!(head(&file)["name"], "My session");
        assert!(fs::read_to_string(&file)
            .unwrap()
            .ends_with(&format!("\n{message}\n")));
        rename_in(&root, &file, "   ").unwrap();
        assert!(head(&file).get("name").is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn rename_and_delete_refuse_files_outside_the_sessions_directory() {
        let root = temp("owned");
        let sessions = root.join("sessions");
        fs::create_dir(&sessions).unwrap();
        let outside = root.join("a.jsonl");
        let header = json!({"type":"session","format":"hibiscus","version":1,"id":"a","cwd":root});
        fs::write(&outside, format!("{header}\n")).unwrap();
        let text = sessions.join("notes.txt");
        fs::write(&text, "keep").unwrap();
        let escape = sessions.join("..").join("a.jsonl");
        for path in [&outside, &text, &escape] {
            assert!(rename_in(&sessions, path, "x").is_err());
            assert!(delete_in(&sessions, path).is_err());
        }
        assert!(outside.exists() && text.exists());
        let inside = sessions.join("b.jsonl");
        fs::write(&inside, format!("{header}\n")).unwrap();
        delete_in(&sessions, &inside).unwrap();
        assert!(!inside.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn clean_name_keeps_one_short_line() {
        assert_eq!(clean_name("  a\nb  ").as_deref(), Some("a b"));
        assert_eq!(clean_name(" \t "), None);
        assert_eq!(clean_name(&"x".repeat(300)).unwrap().len(), 200);
    }

    #[test]
    fn a_saved_name_survives_save_and_load() {
        let root = std::env::temp_dir().join(format!("hibiscus-name-{:x}", config::unique()));
        fs::create_dir(&root).unwrap();
        let cwd = root.canonicalize().unwrap();
        let config: Config = serde_json::from_value(json!({"providers":[]})).unwrap();
        let mut session = Session::open(&SessionStart::New, &cwd, &config).unwrap();
        session.path = cwd.join("s.jsonl");
        session.name = Some("Named".into());
        session.save().unwrap();
        let loaded =
            Session::open(&SessionStart::Selected(session.path.clone()), &cwd, &config).unwrap();
        assert_eq!(loaded.name.as_deref(), Some("Named"));
        loaded.save().unwrap();
        assert!(fs::read_to_string(&session.path)
            .unwrap()
            .contains("\"name\":\"Named\""));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn compaction_hides_the_summary_and_tail_and_survives_a_reload() {
        let root = temp("compaction");
        let mut session = Session::empty(root.clone(), SessionKind::Chat).unwrap();
        let text = |value: &str| Message::User {
            content: vec![Block::Text { text: value.into() }],
        };
        session.messages = vec![
            text(
                "Previous conversation summary:\nConversation summary for continuation. kept gist",
            ),
            text("tail question"),
            text("tail answer"),
            text("new question"),
        ];
        let (boundary, info) = crate::desktop::compaction_view(&session);
        assert_eq!((boundary, info.is_some()), (0, false), "no compaction yet");

        session.compacted = Some(Compaction {
            boundary: 3,
            summarized: 7,
            title: Some("Original question".into()),
        });
        let (boundary, info) = crate::desktop::compaction_view(&session);
        assert_eq!(boundary, 3, "the tail stays out of the visible chat");
        let info = info.unwrap();
        assert_eq!(info.summary, "kept gist");
        assert_eq!(info.summarized, 7);

        session.path = root.join("a.jsonl");
        session.save().unwrap();
        let reloaded = Session::load(session.path.clone(), root.clone()).unwrap();
        let compacted = reloaded.compacted.clone().unwrap();
        assert_eq!(compacted.boundary, 3);
        assert_eq!(compacted.summarized, 7);
        assert_eq!(compacted.title.as_deref(), Some("Original question"));
        assert_eq!(crate::desktop::compaction_view(&reloaded).0, 3);
        fs::remove_dir_all(root).unwrap();
    }
}
