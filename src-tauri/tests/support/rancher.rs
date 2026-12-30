//! A small Rancher: one cluster, with Deployments that take a new image at once.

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

pub const TOKEN: &str = "token-abcde:not-a-real-secret";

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
    let mut first = String::new();
    if stream.read_line(&mut first).await.unwrap_or(0) == 0 {
        return;
    }
    let (mut length, mut is_known) = (0, false);
    loop {
        let mut line = String::new();
        stream.read_line(&mut line).await.unwrap();
        let Some((name, value)) = line.trim().split_once(": ") else {
            break;
        };
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse().unwrap(),
            "authorization" => is_known = value == format!("Bearer {TOKEN}"),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.unwrap();
    let mut words = first.split(' ');
    let (method, path) = (words.next().unwrap(), words.next().unwrap());
    let (status, json) = {
        let mut world = world.lock().unwrap();
        if is_known {
            world.answer(method, path, &body)
        } else {
            world.strangers += 1;
            (401, json!({ "message": "must authenticate" }))
        }
    };
    let text = match json {
        Value::String(text) => text,
        json => json.to_string(),
    };
    let answer = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{text}",
        text.len()
    );
    stream.write_all(answer.as_bytes()).await.unwrap();
    let _ = stream.shutdown().await;
}

impl World {
    fn answer(&mut self, method: &str, path: &str, body: &[u8]) -> (u16, Value) {
        let path = path.split('?').next().unwrap();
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
