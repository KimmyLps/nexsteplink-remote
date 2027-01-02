//! A small Rancher: one cluster, with Deployments that take a new image at once.

use futures_util::{SinkExt, StreamExt};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpListener,
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        ServerConfig,
        crypto::ring,
        pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer},
    },
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{Message, handshake::derive_accept_key, protocol::Role},
};

pub const TOKEN: &str = "token-abcde:not-a-real-secret";

#[allow(dead_code)]
pub enum ShellTrouble {
    /// Refused before there is a connection.
    Answer(u16, &'static str),
    /// Said over the connection, where Kubernetes reports what the container did.
    Status(&'static str),
}

#[derive(Default)]
pub struct World {
    /// Every image each Deployment has had, by `namespace/name`. The last one runs.
    pub deployments: BTreeMap<String, Vec<String>>,
    /// Images whose pods never stay up.
    pub broken: HashSet<String>,
    /// How often the pods of an image that is up have restarted.
    pub restarts: BTreeMap<String, u32>,
    /// Requests with another token, or with none.
    pub strangers: usize,
    pub is_read_only: bool,
    /// What every pod has written.
    pub log: String,
    /// What reading a path gives, before anything else is looked at.
    pub answers: BTreeMap<String, (u16, Value)>,
    /// What opening a shell meets instead of one.
    pub shell_trouble: Option<ShellTrouble>,
    /// The size each shell was given last, as Kubernetes receives it.
    pub shell_size: String,
    /// Every path a shell was asked for with.
    pub shell_paths: Vec<String>,
}

pub struct FakeRancher {
    pub address: String,
    pub world: Arc<Mutex<World>>,
}

impl FakeRancher {
    pub async fn start(deployments: &[(&str, &str)]) -> Self {
        let world = Arc::new(Mutex::new(World {
            deployments: deployments
                .iter()
                .map(|(name, image)| ((*name).to_owned(), vec![(*image).to_owned()]))
                .collect(),
            ..World::default()
        }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let tls = TlsAcceptor::from(Arc::new(certificates()));
        let shared = world.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (tls, world) = (tls.clone(), shared.clone());
                tokio::spawn(async move {
                    if let Ok(stream) = tls.accept(stream).await {
                        answer(stream, &world).await;
                    }
                });
            }
        });
        Self { address, world }
    }

    /// The pod is up again, but its program ended this many times before.
    pub fn fall(&self, image: &str, times: u32) {
        let mut world = self.world.lock().unwrap();
        world.restarts.insert(image.to_owned(), times);
    }

    pub fn running(&self, deployment: &str) -> String {
        let world = self.world.lock().unwrap();
        world.deployments[deployment].last().unwrap().clone()
    }

    pub fn set(&self, deployment: &str, image: &str) {
        let mut world = self.world.lock().unwrap();
        let images = world.deployments.get_mut(deployment).unwrap();
        images.push(image.to_owned());
    }
}

/// Like the one a new Rancher makes for itself: signed by an issuer that nobody knows.
fn certificates() -> ServerConfig {
    let mut issuer = CertificateParams::new(Vec::new()).unwrap();
    issuer.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    let issuer = CertifiedIssuer::self_signed(issuer, KeyPair::generate().unwrap()).unwrap();
    let key = KeyPair::generate().unwrap();
    let own = CertificateParams::new(vec!["127.0.0.1".to_owned()])
        .unwrap()
        .signed_by(&key, &issuer)
        .unwrap();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    #[allow(deprecated)]
    let provider = Arc::new(ring::default_provider());
    ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![own.der().clone(), issuer.der().clone()], key)
        .unwrap()
}

async fn answer(stream: impl AsyncRead + AsyncWrite + Unpin, world: &Mutex<World>) {
    let mut stream = BufReader::new(stream);
    while let Some(next) = answer_one(stream, world).await {
        stream = next;
    }
}

/// Gives the connection back for the next request.
async fn answer_one<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: BufReader<S>,
    world: &Mutex<World>,
) -> Option<BufReader<S>> {
    let mut first = String::new();
    if stream.read_line(&mut first).await.unwrap_or(0) == 0 {
        return None;
    }
    let (mut length, mut is_known, mut key) = (0, false, None);
    loop {
        let mut line = String::new();
        stream.read_line(&mut line).await.unwrap();
        let Some((name, value)) = line.trim().split_once(": ") else {
            break;
        };
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse().unwrap(),
            "authorization" => is_known = value == format!("Bearer {TOKEN}"),
            "sec-websocket-key" => key = Some(value.to_owned()),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.unwrap();
    let mut words = first.split(' ');
    let (method, path) = (words.next().unwrap(), words.next().unwrap());
    if let Some(key) = key.filter(|_| is_known) {
        let path = path.to_owned();
        shell(stream, world, &key, path).await;
        return None;
    }
    let (status, json) = {
        let mut world = world.lock().unwrap();
        if is_known {
            world.answer(method, path, &body)
        } else {
            world.strangers += 1;
            (401, json!({ "message": "must authenticate" }))
        }
    };
    send(&mut stream, status, json).await;
    Some(stream)
}

async fn send(stream: &mut (impl AsyncWrite + Unpin), status: u16, json: Value) {
    let text = match json {
        Value::String(text) => text,
        json => json.to_string(),
    };
    let answer = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{text}",
        text.len()
    );
    let _ = stream.write_all(answer.as_bytes()).await;
    let _ = stream.flush().await;
}

/// A shell that repeats what it is told. `exit N` ends it.
async fn shell(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    world: &Mutex<World>,
    key: &str,
    path: String,
) {
    let trouble = {
        let mut world = world.lock().unwrap();
        world.shell_paths.push(path);
        world.shell_trouble.take()
    };
    let status = match trouble {
        Some(ShellTrouble::Answer(status, said)) => {
            return send(&mut stream, status, json!({ "message": said })).await;
        }
        Some(ShellTrouble::Status(said)) => Some(said),
        None => None,
    };
    let answer = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {}\r\nSec-WebSocket-Protocol: v4.channel.k8s.io\r\n\r\n",
        derive_accept_key(key.as_bytes())
    );
    stream.write_all(answer.as_bytes()).await.unwrap();
    stream.flush().await.unwrap();
    let mut socket = WebSocketStream::from_raw_socket(stream, Role::Server, None).await;
    let message = |channel: u8, data: &[u8]| {
        let mut all = vec![channel];
        all.extend_from_slice(data);
        Message::Binary(all.into())
    };
    for channel in 1..=3 {
        socket.send(message(channel, b"")).await.unwrap();
    }
    if let Some(said) = status {
        let status = json!({ "status": "Failure", "reason": "InternalError", "message": said });
        let _ = socket.send(message(3, status.to_string().as_bytes())).await;
        let _ = socket.close(None).await;
        // Leaving with something unread makes Windows drop what was sent, too.
        while let Some(Ok(_)) = socket.next().await {}
        return;
    }
    socket.send(message(1, b"/app $ ")).await.unwrap();
    while let Some(Ok(received)) = socket.next().await {
        let Message::Binary(data) = received else {
            continue;
        };
        let text = String::from_utf8_lossy(&data[1..]).into_owned();
        if data[0] == 4 {
            world.lock().unwrap().shell_size = text;
            continue;
        }
        if let Some(code) = text.strip_prefix("exit ") {
            let status = json!({
                "status": "Failure",
                "reason": "NonZeroExitCode",
                "details": { "causes": [{ "reason": "ExitCode", "message": code.trim() }] },
            });
            let _ = socket.send(message(3, status.to_string().as_bytes())).await;
            let _ = socket.close(None).await;
            return;
        }
        if socket
            .send(message(1, format!("heard {text}").as_bytes()))
            .await
            .is_err()
        {
            return;
        }
    }
}

impl World {
    fn answer(&mut self, method: &str, path: &str, body: &[u8]) -> (u16, Value) {
        let path = path.split('?').next().unwrap();
        if let Some(answer) = self.answers.get(path) {
            return answer.clone();
        }
        if let Some(rest) = path.strip_prefix("/v3/") {
            let json = match rest {
                "clusters" => {
                    json!({ "data": [{ "id": "local", "name": "main", "state": "active" }] })
                }
                "projects" => json!({ "data": [{ "id": "local:p-1", "name": "Booking" }] }),
                _ => json!({ "expiresAt": "2027-02-01T00:00:00Z" }),
            };
            return (200, json);
        }
        let path = path.strip_prefix("/k8s/clusters/local/").unwrap();
        match path.split('/').collect::<Vec<_>>()[..] {
            ["v1", "namespaces"] => {
                let names: HashSet<_> = self
                    .deployments
                    .keys()
                    .map(|name| name.split('/').next().unwrap())
                    .collect();
                let object = |name| json!({ "metadata": { "name": name, "annotations": null } });
                (
                    200,
                    json!({ "data": names.into_iter().map(object).collect::<Vec<_>>() }),
                )
            }
            ["v1", "apps.deployments"] => {
                let all: Vec<_> = self
                    .deployments
                    .keys()
                    .map(|name| self.object(name))
                    .collect();
                (200, json!({ "data": all }))
            }
            ["v1", "apps.deployments", namespace, name] => {
                (200, self.object(&format!("{namespace}/{name}")))
            }
            ["v1", _] => (200, json!({ "data": [] })),
            [
                "apis",
                "apps",
                "v1",
                "namespaces",
                namespace,
                "deployments",
                name,
            ] => {
                let key = format!("{namespace}/{name}");
                if method == "PATCH" {
                    return self.patch(&key, &serde_json::from_slice(body).unwrap());
                }
                (200, self.object(&key))
            }
            ["apis", "apps", "v1", "namespaces", namespace, "replicasets"] => {
                (200, json!({ "items": self.of(namespace, Self::versions) }))
            }
            ["api", "v1", "namespaces", namespace, "pods"] => {
                (200, json!({ "items": self.of(namespace, Self::pods) }))
            }
            ["api", "v1", "namespaces", _, "pods", _, "log"] => (200, json!(self.log)),
            ["api", "v1", "namespaces", _, "events"] => (403, json!({ "message": "forbidden" })),
            _ => (404, json!({ "message": "not found" })),
        }
    }

    fn patch(&mut self, key: &str, patch: &Value) -> (u16, Value) {
        if self.is_read_only {
            return (403, json!({ "message": "forbidden" }));
        }
        let images = self.deployments.get_mut(key).unwrap();
        // The second line of the patch makes sure that nobody changed it meanwhile.
        if patch[1]["value"] != json!(images.last()) {
            return (422, json!({ "message": "the server rejected our request" }));
        }
        images.push(patch[2]["value"].as_str().unwrap().to_owned());
        (200, self.object(key))
    }

    fn of(&self, namespace: &str, list: fn(&Self, &str) -> Vec<Value>) -> Vec<Value> {
        let start = format!("{namespace}/");
        let names = self
            .deployments
            .keys()
            .filter(|name| name.starts_with(&start));
        names.flat_map(|name| list(self, name)).collect()
    }

    fn object(&self, key: &str) -> Value {
        let (namespace, name) = key.split_once('/').unwrap();
        let images = &self.deployments[key];
        let image = images.last().unwrap();
        let is_up = !self.broken.contains(image);
        json!({
            "metadata": { "name": name, "namespace": namespace, "generation": images.len() },
            "spec": {
                "replicas": 1,
                "selector": { "matchLabels": { "app": name } },
                "template": { "spec": { "containers": [{ "name": "app", "image": image }] } },
            },
            "status": {
                "observedGeneration": images.len(),
                "replicas": if is_up { 1 } else { 2 },
                "readyReplicas": 1,
                "updatedReplicas": 1,
                "availableReplicas": 1,
            },
            "links": { "update": if self.is_read_only { "blocked" } else { "https://x" } },
        })
    }

    fn versions(&self, key: &str) -> Vec<Value> {
        let name = key.split_once('/').unwrap().1;
        let images = self.deployments[key].iter().enumerate();
        images
            .map(|(index, image)| {
                json!({
                    "metadata": {
                        "name": format!("{name}-{index}"),
                        "annotations": { "deployment.kubernetes.io/revision": index.to_string() },
                        "ownerReferences": [{ "kind": "Deployment", "name": name }],
                    },
                    "spec": { "template": { "spec": { "containers": [{ "name": "app", "image": image }] } } },
                })
            })
            .collect()
    }

    fn pods(&self, key: &str) -> Vec<Value> {
        let name = key.split_once('/').unwrap().1;
        let images = &self.deployments[key];
        let last = images.len() - 1;
        let pod = |index: usize, status: Value| {
            json!({
                "metadata": {
                    "name": format!("{name}-{index}-x"),
                    "labels": { "pod-template-hash": index.to_string() },
                    "ownerReferences": [{ "kind": "ReplicaSet", "name": format!("{name}-{index}") }],
                },
                "spec": { "containers": [{ "name": "app", "image": images[index] }] },
                "status": { "phase": "Running", "containerStatuses": [status] },
            })
        };
        let restarts = self.restarts.get(&images[last]).copied().unwrap_or(0);
        let mut up = json!({ "name": "app", "ready": true, "restartCount": restarts, "state": { "running": {} } });
        if restarts > 0 {
            up["lastState"] = json!({ "terminated": { "reason": "OOMKilled", "exitCode": 137 } });
        }
        if !self.broken.contains(&images[last]) {
            return vec![pod(last, up)];
        }
        let reason = json!({ "reason": "CrashLoopBackOff", "message": "back-off restarting" });
        let down = json!({ "ready": false, "restartCount": 3, "state": { "waiting": reason } });
        vec![pod(last - 1, up), pod(last, down)]
    }
}
