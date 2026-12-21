//! Local execution protocol for a registered external worker. The administrator
//! selects the application, workflow names, tools and filesystem boundaries.
use super::WorkflowExecution;
use anyhow::{Context, Result, bail, ensure};
use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Request, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use exoharness_identity::external::Grant;
use hyper_util::rt::TokioIo;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::{
    fs,
    net::{UnixListener, UnixStream},
    sync::{mpsc, watch},
    time::{Duration, timeout},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    pub namespace: String,
    pub client_id: String,
    pub user_id: String,
    pub assistant_id: String,
    pub skill: String,
    pub resources: BTreeMap<String, String>,
    pub workflows: BTreeMap<String, Entry>,
    socket_dir: PathBuf,
    callback: String,
    inputs: Vec<PathBuf>,
    outputs: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub title: String,
    pub tasks: Vec<String>,
    pub tools: Vec<String>,
}

impl Profile {
    fn validate(&self) -> Result<()> {
        let valid = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
        };
        ensure!(
            valid(&self.namespace) && !self.workflows.is_empty(),
            "invalid namespace"
        );
        ensure!(
            [
                &self.client_id,
                &self.user_id,
                &self.assistant_id,
                &self.skill
            ]
            .iter()
            .all(|v| !v.trim().is_empty()),
            "missing identity"
        );
        ensure!(
            self.callback.ends_with(".sock")
                && self.callback != "harness.sock"
                && !self.callback.contains('/'),
            "invalid socket"
        );
        ensure!(
            self.socket_dir.is_absolute()
                && self
                    .inputs
                    .iter()
                    .chain([&self.outputs])
                    .all(|p| p.is_absolute() && p.parent().is_some()),
            "invalid roots"
        );
        let mut tasks = HashSet::new();
        for (name, entry) in &self.workflows {
            ensure!(
                name.strip_prefix(&format!("{}.", self.namespace))
                    .is_some_and(valid)
                    && !entry.title.is_empty(),
                "invalid workflow"
            );
            ensure!(
                !entry.tasks.is_empty() && entry.tasks.iter().all(|v| valid(v) && tasks.insert(v)),
                "ambiguous tasks"
            );
            ensure!(
                !entry.tools.is_empty() && entry.tools.iter().all(|v| !v.trim().is_empty()),
                "missing tools"
            );
        }
        Ok(())
    }
    pub fn task(&self, task: &str) -> Result<(&String, &Entry)> {
        self.workflows
            .iter()
            .find(|(_, e)| e.tasks.iter().any(|v| v == task))
            .context("未登记的工作流任务")
    }
    pub fn accepts(&self, grant: &Grant, name: &str) -> bool {
        self.client_id == grant.client_id
            && self.assistant_id == grant.assistant_id
            && self.workflows.contains_key(name)
    }
}

#[derive(Clone)]
pub struct WorkflowApplication {
    pub(crate) profile: Arc<Profile>,
    pub(crate) workflows: WorkflowClient,
}
impl WorkflowApplication {
    pub async fn bind(path: &Path) -> Result<(Self, UnixListener)> {
        let profile: Profile = serde_json::from_slice(&fs::read(path).await?)?;
        profile.validate()?;
        let dir = &profile.socket_dir;
        let m = fs::symlink_metadata(dir).await?;
        ensure!(
            m.is_dir() && m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o077 == 0,
            "private directory required"
        );
        let socket = bind(&dir.join("harness.sock")).await?;
        let workflows = WorkflowClient(dir.join(&profile.callback));
        Ok((
            Self {
                profile: Arc::new(profile),
                workflows,
            },
            socket,
        ))
    }
}
async fn bind(path: &Path) -> Result<UnixListener> {
    if let Ok(m) = fs::symlink_metadata(path).await {
        ensure!(m.file_type().is_socket(), "invalid socket path");
        match UnixStream::connect(path).await {
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                fs::remove_file(path).await?
            }
            _ => bail!("socket already in use"),
        }
    }
    let listener = UnixListener::bind(path)?;
    fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).await?;
    Ok(listener)
}

async fn send(socket: &Path, mut request: Request) -> Result<Response> {
    let stream = UnixStream::connect(socket).await?;
    ensure!(
        stream.peer_cred()?.uid() == unsafe { libc::geteuid() },
        "socket owner mismatch"
    );
    let (mut sender, connection) =
        hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    request
        .headers_mut()
        .insert(header::HOST, "localhost".parse()?);
    let response = sender.send_request(request).await?;
    Ok(response.map(Body::new))
}

async fn post_json(socket: &Path, path: &str, data: impl Serialize) -> Result<Response> {
    let req = Request::post(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(serde_json::to_vec(&data)?))?;
    send(socket, req).await
}

#[derive(Clone)]
pub(crate) struct WorkflowClient(PathBuf);
impl WorkflowClient {
    async fn request(&self, body: Value) -> Result<(), StatusCode> {
        let response = timeout(
            Duration::from_secs(15),
            post_json(&self.0, "/workflow", body),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(response.status())
        }
    }
    pub async fn validate(&self, workflow: &str, input: &Value) -> Result<(), StatusCode> {
        self.request(json!({"Validate":{"workflow":workflow,"input":input}}))
            .await
    }
    pub async fn validate_plan(&self, plan: &Value) -> Result<(), StatusCode> {
        self.request(json!({"ValidatePlan":{"plan":plan}})).await
    }
    pub async fn enqueue(&self, run: &str, workflow: &str, input: Value) -> Result<(), StatusCode> {
        self.request(json!({"Enqueue":{"run":run,"workflow":workflow,"input":input}}))
            .await
    }
    pub async fn cancel(&self, run: &str) {
        if let Err(status) = self.request(json!({"Cancel":{"run":run}})).await {
            eprintln!("workflow cancellation projection: {status}");
        }
    }
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Progress {
    pub percent: f64,
    pub stage: String,
}

#[derive(Debug)]
pub struct PendingReceipt(pub String);

impl std::fmt::Display for PendingReceipt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("正在核对已提交的任务")
    }
}
impl std::error::Error for PendingReceipt {}

#[derive(Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ReceiptCheck {
    Waiting,
    Unconfirmed,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Serialize, Deserialize)]
enum Command {
    Start(String, Value),
    Progress(Value),
    Cancelled,
    Check(String),
    Call {
        step: String,
        tool: String,
        args: Value,
    },
    Publish(String, PathBuf),
    Copy(String, PathBuf, u64),
    Finish(Option<String>),
}
#[derive(Serialize, Deserialize)]
enum Message {
    Progress(Progress),
    Done(Value),
    Pending(String),
    Error(String),
}

fn allowed(profile: &Profile, path: &Path, write: bool, id: &str) -> Result<()> {
    if write {
        ensure!(
            id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid run"
        );
        let root = profile.outputs.canonicalize()?;
        let dir = root.join(id);
        let parent = path.parent().context("missing target")?.canonicalize()?;
        ensure!(
            !dir.is_symlink() && parent.starts_with(&dir) && path.file_name().is_some(),
            "invalid artifact destination"
        );
        for file in [path.to_owned(), path.with_extension("download")] {
            ensure!(!file.is_symlink(), "invalid link");
        }
    } else {
        let source = path.canonicalize()?;
        ensure!(
            source.is_file()
                && profile.inputs.iter().any(|dir| dir
                    .canonicalize()
                    .is_ok_and(|base| source.starts_with(base))),
            "invalid publication source"
        );
    }
    Ok(())
}

async fn perform(
    execution: &WorkflowExecution,
    id: &str,
    cmd: Command,
    tx: watch::Sender<Option<Progress>>,
) -> Result<Value> {
    Ok(match cmd {
        Command::Start(task, input) => execution.start(id, task, input).await?,
        Command::Progress(update) => {
            execution.progress(id, update).await?;
            Value::Null
        }
        Command::Cancelled => json!(execution.cancelled(id).await?),
        Command::Check(step) => json!(execution.check_receipt(id, &step).await?),
        Command::Call { step, tool, args } => execution.call(id, &step, &tool, args, tx).await?,
        Command::Publish(name, path) => {
            allowed(&execution.profile, &path, false, id)?;
            json!(execution.publish(id, &name, &path).await?)
        }
        Command::Copy(artifact, path, max) => {
            allowed(&execution.profile, &path, true, id)?;
            execution.copy_artifact(id, &artifact, &path, max).await?;
            Value::Null
        }
        Command::Finish(error) => {
            execution.finish(id, error.as_deref()).await?;
            Value::Null
        }
    })
}

fn line(message: Message) -> Result<Vec<u8>, std::io::Error> {
    let mut data = serde_json::to_vec(&message)?;
    data.push(b'\n');
    Ok(data)
}
async fn dispatch(
    State(exec): State<Arc<WorkflowExecution>>,
    Json((id, cmd)): Json<(String, Command)>,
) -> Response {
    let (out, rx) = mpsc::channel(8);
    // Complete an admitted call even if the browser or worker disconnects.
    tokio::spawn(async move {
        let (watch_tx, mut progress) = watch::channel(None);
        let call = perform(&*exec, &id, cmd, watch_tx);
        tokio::pin!(call);
        let outcome = loop {
            tokio::select! {
                result=&mut call=>break result,
                changed=progress.changed()=>{
                    if changed.is_err(){break call.await;}
                    if let Some(update)=progress.borrow_and_update().clone(){
                        let _=out.try_send(line(Message::Progress(update)));
                    }
                }
            }
        };
        let reply = match outcome {
            Ok(value) => Message::Done(value),
            Err(err) => match err.downcast_ref::<PendingReceipt>() {
                Some(receipt) => Message::Pending(receipt.0.clone()),
                None => Message::Error(err.to_string()),
            },
        };
        let _ = out.send(line(reply)).await;
    });
    Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx)).into_response()
}

impl WorkflowExecution {
    pub fn router(self: Arc<Self>) -> Router {
        async fn ready(State(e): State<Arc<WorkflowExecution>>) -> Json<bool> {
            Json(e.ready() && !e.stopped())
        }
        Router::new()
            .route(
                "/execute",
                post(dispatch).layer(DefaultBodyLimit::max(32 * 1024 * 1024)),
            )
            .route("/ready", get(ready))
            .with_state(self)
    }
}
#[cfg(test)]
#[path = "../../../tests/unit/workflow_transport.rs"]
mod tests;
