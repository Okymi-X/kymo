//! Docker runtime. Each instance gets its own bridge network, so two instances (even of one
//! team) cannot reach each other, and a container with no capabilities, no privilege
//! escalation, capped memory, CPU and processes. Everything is labelled so the reaper can
//! find containers a crashed server left behind.
//!
//! Not exercised against a live daemon in this repository's tests; the lifecycle rules it
//! serves are covered through `FakeRuntime`.

use std::collections::HashMap;

use async_trait::async_trait;
use bollard::Docker;
use bollard::models::{
    ContainerCreateBody, EndpointIpamConfig, EndpointSettings, HostConfig, Ipam, IpamConfig,
    NetworkCreateRequest, NetworkingConfig, PortBinding,
};
use bollard::query_parameters::{
    CreateContainerOptionsBuilder, DownloadFromContainerOptionsBuilder,
    KillContainerOptionsBuilder, ListContainersOptionsBuilder, RemoveContainerOptionsBuilder,
    UploadToContainerOptionsBuilder,
};
use futures_util::StreamExt;

use crate::error::RuntimeError;
use crate::hardening::{ALLOWED_CAPS, Hardening};
use crate::runtime::{
    ContainerFile, InstanceRuntime, LabRoute, Managed, Placement, RuntimeStatus, StartRequest,
    Started, VerifierSpec,
};
use crate::spec::InstanceSpec;

const LABEL_MANAGED: &str = "kymo.managed";
const LABEL_INSTANCE: &str = "kymo.instance";
/// Marks a Verifier container. It deliberately has no `kymo.managed` label, so the lab host does
/// not mistake it for an instance to adopt; it is found by this one.
const LABEL_VERIFIER: &str = "kymo.verifier";

pub struct DockerRuntime {
    docker: Docker,
    /// Address published ports bind to; 0.0.0.0 makes them reachable by players.
    bind_ip: String,
    podman: tokio::sync::OnceCell<bool>,
    /// What the `kymo.managed` label says. The platform's own runtime uses `1`; a lab host uses
    /// `lab`. Two Kymo components on one Docker daemon then never list, reap or name-clash with
    /// each other's containers and networks.
    scope: String,
    /// Per image: what the lab host's manifest relaxes. Empty on a platform's own runtime.
    hardening: std::sync::RwLock<HashMap<String, Hardening>>,
    /// An OCI runtime for coding submissions, for example `runsc` (gVisor) or a Kata runtime,
    /// so untrusted code does not share the host kernel. `None` uses the daemon's default.
    judge_runtime: std::sync::RwLock<Option<String>>,
    /// An image with the `ip` command (the VPN gateway's). A machine that must reach its player
    /// gets its route from a short helper container of this image, so the lab host needs no
    /// rights of its own over the machine's network. `None` adds no routes.
    route_helper: std::sync::RwLock<Option<String>>,
}

/// Docker's default seccomp profile without `ptrace`, `process_vm_readv`, `process_vm_writev`
/// and the odd `personality` values: a submission has no use for them.
const JUDGE_SECCOMP: &str = include_str!("profiles/judge-seccomp.json");

impl DockerRuntime {
    /// Runs coding submissions under another OCI runtime (gVisor `runsc`, Kata). The name must
    /// be one the Docker daemon knows; letters, digits, dots, dashes and underscores only.
    pub fn set_judge_runtime(&self, runtime: Option<String>) -> Result<(), RuntimeError> {
        if let Some(r) = &runtime
            && (r.is_empty()
                || r.len() > 64
                || !r
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')))
        {
            return Err(RuntimeError::Failed(
                "the judge runtime name is not valid".into(),
            ));
        }
        *self
            .judge_runtime
            .write()
            .unwrap_or_else(|e| e.into_inner()) = runtime;
        Ok(())
    }

    pub fn connect(bind_ip: impl Into<String>) -> Result<Self, RuntimeError> {
        Self::connect_scoped(bind_ip, "1")
    }

    /// Like `connect`, with its own label scope (letters, digits and dashes). A lab host uses
    /// `lab` so it can share a machine with a platform without either touching the other's
    /// containers.
    pub fn connect_scoped(bind_ip: impl Into<String>, scope: &str) -> Result<Self, RuntimeError> {
        if scope.is_empty() || !scope.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(RuntimeError::Failed("the scope is not valid".into()));
        }
        let docker = Docker::connect_with_local_defaults()
            .map_err(|e| RuntimeError::Unavailable(e.to_string()))?;
        Ok(Self {
            docker,
            bind_ip: bind_ip.into(),
            podman: tokio::sync::OnceCell::new(),
            scope: scope.to_owned(),
            hardening: std::sync::RwLock::new(HashMap::new()),
            judge_runtime: std::sync::RwLock::new(None),
            route_helper: std::sync::RwLock::new(None),
        })
    }

    /// Sets the image that adds a lab machine's route to its player (see `LabRoute`). It needs the
    /// `ip` command and nothing else, and it must already be on this machine: the VPN gateway's
    /// image is.
    pub fn set_route_helper(&self, image: Option<String>) -> Result<(), RuntimeError> {
        if let Some(i) = &image
            && (i.is_empty()
                || i.len() > 200
                || !i.chars().all(|c| {
                    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '/' | ':' | '@')
                }))
        {
            return Err(RuntimeError::Failed(
                "the route helper image name is not valid".into(),
            ));
        }
        *self.route_helper.write().unwrap_or_else(|e| e.into_inner()) = image;
        Ok(())
    }

    /// Sets what each image may relax, by image reference. Called once by the lab host from its
    /// manifests. An entry that fails `Hardening::check` is ignored, so a bad value can only make
    /// a container stricter, never looser.
    pub fn set_hardening(&self, per_image: HashMap<String, Hardening>) {
        let valid = per_image
            .into_iter()
            .filter(|(_, h)| h.check().is_ok())
            .collect();
        *self.hardening.write().unwrap_or_else(|e| e.into_inner()) = valid;
    }

    fn hardening_for(&self, image: &str) -> Hardening {
        self.hardening
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(image)
            .cloned()
            .unwrap_or_default()
    }

    /// Podman needs `isolate` to keep its bridge networks apart; Docker keeps them apart by
    /// itself and may refuse an option it does not know.
    async fn is_podman(&self) -> bool {
        *self
            .podman
            .get_or_init(|| async {
                self.docker.version().await.is_ok_and(|v| {
                    v.components
                        .unwrap_or_default()
                        .iter()
                        .any(|c| c.name.to_lowercase().contains("podman"))
                })
            })
            .await
    }

    fn network_name(&self, instance_id: &str) -> String {
        if self.scope == "1" {
            format!("kymo-{instance_id}")
        } else {
            // Not `kymo-lab-N`: that is what the VPN calls its lab networks.
            format!("kymo-s-{}-{instance_id}", self.scope)
        }
    }

    fn labels(&self, instance_id: &str) -> HashMap<String, String> {
        HashMap::from([
            (LABEL_MANAGED.to_owned(), self.scope.clone()),
            (LABEL_INSTANCE.to_owned(), instance_id.to_owned()),
        ])
    }

    /// Labels for a request: the managed marker, the platform id, the platform's name for the
    /// instance and its ownership metadata, so what a host runs can be read from the host.
    fn request_labels(&self, request: &StartRequest) -> HashMap<String, String> {
        let mut labels = self.labels(&request.instance_id);
        if let Some(name) = &request.name {
            labels.insert("kymo.name".to_owned(), name.clone());
        }
        for (key, value) in &request.meta {
            if key.chars().all(|c| c.is_ascii_lowercase() || c == '_') && key.len() <= 32 {
                labels.insert(
                    format!("kymo.meta.{key}"),
                    value.chars().take(120).collect(),
                );
            }
        }
        labels
    }

    /// The container's name: the platform's, when it gave one and it is safe, else derived.
    fn container_name(&self, request: &StartRequest) -> String {
        match &request.name {
            Some(name) if valid_network_name(name) => name.clone(),
            _ => self.network_name(&request.instance_id),
        }
    }
}

/// Limits and hardening shared by every placement.
fn base_host_config(spec: &InstanceSpec, hardening: &Hardening) -> HostConfig {
    // Whatever was asked, only the allowed capabilities are ever added back.
    let add: Vec<String> = hardening
        .cap_add
        .iter()
        .filter(|c| ALLOWED_CAPS.contains(&c.as_str()))
        .cloned()
        .collect();
    HostConfig {
        memory: Some(i64::from(spec.memory_mb) * 1024 * 1024),
        memory_swap: Some(i64::from(spec.memory_mb) * 1024 * 1024),
        nano_cpus: Some(i64::from(spec.cpu_millis) * 1_000_000),
        pids_limit: Some(i64::from(spec.pids)),
        cap_drop: Some(vec!["ALL".into()]),
        cap_add: (!add.is_empty()).then_some(add),
        security_opt: hardening
            .no_new_privileges
            .then(|| vec!["no-new-privileges".to_owned()]),
        readonly_rootfs: Some(spec.read_only),
        privileged: Some(false),
        auto_remove: Some(false),
        ..Default::default()
    }
}

/// Names that end up in API paths and filters stay simple.
/// One regular file as a tar archive, ready for the daemon's archive upload.
fn tar_file(name: &str, content: &[u8], mode: u32, uid: u32, gid: u32) -> Vec<u8> {
    let mut header = [0u8; 512];
    let put = |header: &mut [u8; 512], at: usize, text: &str| {
        header[at..at + text.len()].copy_from_slice(text.as_bytes());
    };
    put(&mut header, 0, name);
    put(&mut header, 100, &format!("{:07o}\0", mode & 0o7777));
    put(&mut header, 108, &format!("{uid:07o}\0"));
    put(&mut header, 116, &format!("{gid:07o}\0"));
    put(&mut header, 124, &format!("{:011o}\0", content.len()));
    put(&mut header, 136, "00000000000\0");
    header[148..156].copy_from_slice(b"        ");
    header[156] = b'0';
    put(&mut header, 257, "ustar\0");
    put(&mut header, 263, "00");
    let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
    put(&mut header, 148, &format!("{sum:06o}\0 "));
    let mut tar = header.to_vec();
    tar.extend_from_slice(content);
    tar.resize(512 + content.len().div_ceil(512) * 512, 0);
    tar.extend_from_slice(&[0u8; 1024]);
    tar
}

/// The first file of a tar archive: its owner, permissions and content.
#[derive(Debug, PartialEq, Eq)]
struct TarEntry {
    uid: u32,
    gid: u32,
    mode: u32,
    content: Vec<u8>,
}

fn tar_octal(field: &[u8]) -> Option<u32> {
    let text = std::str::from_utf8(field).ok()?;
    u32::from_str_radix(text.trim_matches(|c: char| c == '\0' || c == ' '), 8).ok()
}

fn tar_first_entry(tar: &[u8]) -> Option<TarEntry> {
    let header = tar.get(..512)?;
    let size = tar_octal(&header[124..136])? as usize;
    Some(TarEntry {
        mode: tar_octal(&header[100..108])? & 0o7777,
        uid: tar_octal(&header[108..116])?,
        gid: tar_octal(&header[116..124])?,
        content: tar.get(512..512 + size)?.to_vec(),
    })
}

/// The id of an account in `/etc/passwd` (field 3) or `/etc/group` (field 3 as well), by name or
/// as a number. For a user it also gives the primary group.
fn account_id(table: &str, name: &str) -> Option<(u32, u32)> {
    if let Ok(id) = name.parse::<u32>() {
        return Some((id, id));
    }
    table.lines().find_map(|line| {
        let mut parts = line.split(':');
        (parts.next()? == name).then_some(())?;
        parts.next()?;
        let id = parts.next()?.parse().ok()?;
        let gid = parts.next().and_then(|g| g.parse().ok()).unwrap_or(id);
        Some((id, gid))
    })
}

/// Resolves `user` or `user:group` against the image's own account files.
fn resolve_owner(owner: &str, passwd: &str, group: &str) -> Option<(u32, u32)> {
    let (user, group_name) = match owner.split_once(':') {
        Some((u, g)) => (u, Some(g)),
        None => (owner, None),
    };
    let (uid, primary) = account_id(passwd, user)?;
    let gid = match group_name {
        Some(g) => account_id(group, g)?.0,
        None => primary,
    };
    Some((uid, gid))
}

fn not_placed(path: &str) -> RuntimeError {
    RuntimeError::Failed(format!(
        "the flag file {path} could not be placed in the container"
    ))
}

/// A flag file that is not in the container as written, with what differs (never its content).
fn not_as_written(path: &str, why: &str) -> RuntimeError {
    RuntimeError::Failed(format!(
        "the flag file {path} is not in the container as written: {why}"
    ))
}

fn valid_network_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn route_failed(why: &str) -> RuntimeError {
    RuntimeError::Failed(format!(
        "could not give the machine its route to the player: {why}"
    ))
}

fn failed(e: bollard::errors::Error) -> RuntimeError {
    RuntimeError::Failed(e.to_string())
}

fn is_missing(e: &bollard::errors::Error) -> bool {
    matches!(
        e,
        bollard::errors::Error::DockerResponseServerError {
            status_code: 404,
            ..
        }
    )
}

/// The `ip` arguments that give a machine its route to the VPN clients. A route that is not a
/// plain network and gateway address, or that would cover almost everything (a default route
/// among them), is refused.
fn route_command(route: &LabRoute) -> Option<Vec<String>> {
    let (addr, prefix) = route.to.split_once('/')?;
    let addr: std::net::Ipv4Addr = addr.parse().ok()?;
    let prefix: u8 = prefix.parse().ok()?;
    let via: std::net::Ipv4Addr = route.via.parse().ok()?;
    if !(8..=30).contains(&prefix) {
        return None;
    }
    Some(vec![
        "route".into(),
        "replace".into(),
        format!("{addr}/{prefix}"),
        "via".into(),
        via.to_string(),
    ])
}

impl DockerRuntime {
    /// Adds the route inside a started machine's network. A helper container joins the machine's
    /// network (`container:<id>`), runs `ip route replace` with the one capability that needs, and
    /// is removed. The machine's own capabilities stay as they are, and a player with root in it
    /// can delete the route again, which only costs that player their way back.
    async fn add_route(&self, target: &str, route: &LabRoute) -> Result<(), RuntimeError> {
        let image = self
            .route_helper
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let Some(image) = image else {
            return Ok(());
        };
        let cmd = route_command(route)
            .ok_or_else(|| RuntimeError::Failed("the lab route is not valid".into()))?;
        let body = ContainerCreateBody {
            image: Some(image),
            entrypoint: Some(vec!["ip".into()]),
            cmd: Some(cmd),
            labels: Some(HashMap::from([(
                "kymo.route-helper".to_owned(),
                self.scope.clone(),
            )])),
            host_config: Some(HostConfig {
                network_mode: Some(format!("container:{target}")),
                cap_drop: Some(vec!["ALL".into()]),
                cap_add: Some(vec!["NET_ADMIN".into()]),
                security_opt: Some(vec!["no-new-privileges".into()]),
                readonly_rootfs: Some(true),
                memory: Some(32 * 1024 * 1024),
                pids_limit: Some(16),
                ..Default::default()
            }),
            ..Default::default()
        };
        let created = self
            .docker
            .create_container(
                None::<bollard::query_parameters::CreateContainerOptions>,
                body,
            )
            .await
            .map_err(|e| route_failed(&e.to_string()))?;
        let outcome = self.run_route_helper(&created.id).await;
        let options = RemoveContainerOptionsBuilder::new()
            .force(true)
            .v(true)
            .build();
        let _ = self
            .docker
            .remove_container(&created.id, Some(options))
            .await;
        outcome
    }

    async fn run_route_helper(&self, id: &str) -> Result<(), RuntimeError> {
        self.docker
            .start_container(id, None::<bollard::query_parameters::StartContainerOptions>)
            .await
            .map_err(|e| route_failed(&e.to_string()))?;
        // The command takes a moment at most; wait for it to finish.
        for _ in 0..50 {
            let info = self
                .docker
                .inspect_container(
                    id,
                    None::<bollard::query_parameters::InspectContainerOptions>,
                )
                .await
                .map_err(|e| route_failed(&e.to_string()))?;
            if let Some(state) = info.state
                && state.running != Some(true)
            {
                return match state.exit_code {
                    Some(0) => Ok(()),
                    code => Err(route_failed(&format!("ip exited with {code:?}"))),
                };
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        Err(route_failed("ip took too long"))
    }

    /// The content of one file of a container, through the daemon's archive download (which
    /// works on a container that has not started and needs nothing inside the image).
    async fn read_tar(&self, id: &str, path: &str) -> Result<Vec<u8>, RuntimeError> {
        let options = DownloadFromContainerOptionsBuilder::new()
            .path(path)
            .build();
        let mut stream = self.docker.download_from_container(id, Some(options));
        let mut tar = Vec::new();
        while let Some(chunk) = stream.next().await {
            tar.extend_from_slice(&chunk.map_err(failed)?);
        }
        Ok(tar)
    }

    /// The image's `/etc/passwd` and `/etc/group`, when a file names an owner; empty otherwise.
    async fn accounts(
        &self,
        id: &str,
        files: &[ContainerFile],
    ) -> Result<(String, String), RuntimeError> {
        if !files.iter().any(|f| f.owner.is_some()) {
            return Ok((String::new(), String::new()));
        }
        let mut tables = Vec::new();
        for path in ["/etc/passwd", "/etc/group"] {
            let tar = self.read_tar(id, path).await?;
            tables.push(
                tar_first_entry(&tar)
                    .map(|e| String::from_utf8_lossy(&e.content).into_owned())
                    .unwrap_or_default(),
            );
        }
        let group = tables.pop().unwrap_or_default();
        let passwd = tables.pop().unwrap_or_default();
        Ok((passwd, group))
    }

    /// Writes the flag files into a created container, before its service runs, owned by the
    /// accounts the image defines.
    async fn put_files(&self, id: &str, files: &[ContainerFile]) -> Result<(), RuntimeError> {
        if files.is_empty() {
            return Ok(());
        }
        let (passwd, group) = self.accounts(id, files).await?;
        for file in files {
            let Some((dir, name)) = file.path.rsplit_once('/') else {
                return Err(not_placed(&file.path));
            };
            let mode = u32::from_str_radix(&file.mode, 8).map_err(|_| not_placed(&file.path))?;
            let (uid, gid) = match &file.owner {
                Some(owner) => resolve_owner(owner, &passwd, &group).ok_or_else(|| {
                    RuntimeError::Failed(format!(
                        "the owner {owner} of {} is not an account of the image",
                        file.path
                    ))
                })?,
                None => (0, 0),
            };
            let dir = if dir.is_empty() { "/" } else { dir };
            let archive = tar_file(name, file.content.as_bytes(), mode, uid, gid);
            let options = UploadToContainerOptionsBuilder::new().path(dir).build();
            self.docker
                .upload_to_container(id, Some(options), bollard::body_full(archive.into()))
                .await
                .map_err(|e| {
                    RuntimeError::Failed(format!(
                        "the flag file {} could not be written into the container ({e})",
                        file.path
                    ))
                })?;
        }
        Ok(())
    }

    /// Once the container runs: reads every flag file back and checks it holds exactly the flag,
    /// with the owner and permissions the manifest asked for. A start whose flag is not in place
    /// must not reach a player.
    async fn settle_files(&self, id: &str, files: &[ContainerFile]) -> Result<(), RuntimeError> {
        if files.is_empty() {
            return Ok(());
        }
        let (passwd, group) = self.accounts(id, files).await?;
        for file in files {
            let found = self
                .read_tar(id, &file.path)
                .await
                .map_err(|e| not_as_written(&file.path, &format!("it cannot be read ({e})")))?;
            let entry = tar_first_entry(&found)
                .ok_or_else(|| not_as_written(&file.path, "it is not a regular file"))?;
            let want_mode = u32::from_str_radix(&file.mode, 8).unwrap_or(0);
            let want_owner = match &file.owner {
                Some(owner) => resolve_owner(owner, &passwd, &group),
                None => Some((0, 0)),
            };
            if entry.content != file.content.as_bytes() {
                return Err(not_as_written(&file.path, "the content differs"));
            }
            if entry.mode != want_mode {
                return Err(not_as_written(&file.path, "the permissions differ"));
            }
            if Some((entry.uid, entry.gid)) != want_owner {
                return Err(not_as_written(&file.path, "the owner differs"));
            }
        }
        Ok(())
    }

    async fn start_lab(
        &self,
        request: &StartRequest,
        network: &str,
        ip: &str,
    ) -> Result<Started, RuntimeError> {
        if !valid_network_name(network) || ip.parse::<std::net::Ipv4Addr>().is_err() {
            return Err(RuntimeError::Failed(
                "the lab network or address is not valid".into(),
            ));
        }
        let spec = &request.spec;
        let hardening = self.hardening_for(&spec.image);
        let mut host_config = base_host_config(spec, &hardening);
        host_config.network_mode = Some(network.to_owned());
        let mut labels = self.request_labels(request);
        labels.insert("kymo.lab".to_owned(), network.to_owned());
        let body = ContainerCreateBody {
            image: Some(spec.image.clone()),
            hostname: hardening.hostname.clone(),
            env: Some(spec.env.iter().map(|(k, v)| format!("{k}={v}")).collect()),
            labels: Some(labels),
            host_config: Some(host_config),
            networking_config: Some(NetworkingConfig {
                endpoints_config: Some(HashMap::from([(
                    network.to_owned(),
                    EndpointSettings {
                        ipam_config: Some(EndpointIpamConfig {
                            ipv4_address: Some(ip.to_owned()),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                )])),
            }),
            ..Default::default()
        };
        let name = self.container_name(request);
        let options = CreateContainerOptionsBuilder::new().name(&name).build();
        let created = self
            .docker
            .create_container(Some(options), body)
            .await
            .map_err(failed)?;
        if let Err(e) = self.put_files(&created.id, &request.files).await {
            let _ = self.stop(&created.id).await;
            return Err(e);
        }
        if let Err(e) = self
            .docker
            .start_container(
                &created.id,
                None::<bollard::query_parameters::StartContainerOptions>,
            )
            .await
        {
            let _ = self.stop(&created.id).await;
            return Err(failed(e));
        }
        if let Err(e) = self.settle_files(&created.id, &request.files).await {
            let _ = self.stop(&created.id).await;
            return Err(e);
        }
        Ok(Started::new(created.id, spec.port, Some(ip.to_owned())))
    }

    /// A Verifier next to an instance: no capabilities, read-only root, a small scratch space,
    /// the organizer's definition mounted read-only, and nothing but the lab network. The run
    /// description is handed over in the environment, which only the host's root can read.
    async fn start_verifier_container(&self, spec: &VerifierSpec) -> Result<String, RuntimeError> {
        if !valid_network_name(&spec.network)
            || !valid_network_name(&spec.name)
            || spec.ip.parse::<std::net::Ipv4Addr>().is_err()
        {
            return Err(RuntimeError::Failed(
                "the Verifier's network, name or address is not valid".into(),
            ));
        }
        let host_config = HostConfig {
            memory: Some(i64::from(spec.memory_mb) * 1024 * 1024),
            memory_swap: Some(i64::from(spec.memory_mb) * 1024 * 1024),
            nano_cpus: Some(i64::from(spec.cpu_millis) * 1_000_000),
            pids_limit: Some(128),
            cap_drop: Some(vec!["ALL".into()]),
            security_opt: Some(vec!["no-new-privileges".into()]),
            readonly_rootfs: Some(true),
            privileged: Some(false),
            auto_remove: Some(false),
            network_mode: Some(spec.network.clone()),
            binds: Some(vec![format!("{}:/verifier:ro", spec.definition_dir)]),
            // Nothing a check writes is ever run from here, and the container shares no IPC.
            ipc_mode: Some("private".into()),
            shm_size: Some(16 * 1024 * 1024),
            tmpfs: Some(HashMap::from([(
                "/tmp".to_owned(),
                "rw,noexec,nosuid,nodev,size=64m".to_owned(),
            )])),
            ..Default::default()
        };
        let labels = HashMap::from([
            (LABEL_VERIFIER.to_owned(), self.scope.clone()),
            (
                LABEL_INSTANCE.to_owned(),
                format!("{}-verifier", spec.instance_id),
            ),
            ("kymo.verifier-of".to_owned(), spec.instance_id.clone()),
        ]);
        let body = ContainerCreateBody {
            image: Some(spec.image.clone()),
            env: Some(vec![
                format!("KYMO_VERIFIER_ADDR=0.0.0.0:{}", spec.port),
                format!("KYMO_VERIFIER_RUN_JSON={}", spec.run_json),
            ]),
            labels: Some(labels),
            host_config: Some(host_config),
            networking_config: Some(NetworkingConfig {
                endpoints_config: Some(HashMap::from([(
                    spec.network.clone(),
                    EndpointSettings {
                        ipam_config: Some(EndpointIpamConfig {
                            ipv4_address: Some(spec.ip.clone()),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                )])),
            }),
            ..Default::default()
        };
        let options = CreateContainerOptionsBuilder::new()
            .name(&spec.name)
            .build();
        let created = self
            .docker
            .create_container(Some(options), body)
            .await
            .map_err(failed)?;
        if let Err(e) = self
            .docker
            .start_container(
                &created.id,
                None::<bollard::query_parameters::StartContainerOptions>,
            )
            .await
        {
            let _ = self.stop(&created.id).await;
            return Err(failed(e));
        }
        Ok(created.id)
    }

    async fn start_published(&self, request: &StartRequest) -> Result<Started, RuntimeError> {
        let spec = &request.spec;
        let id = &request.instance_id;
        let network = self.network_name(id);
        self.docker
            .create_network(NetworkCreateRequest {
                name: network.clone(),
                driver: Some("bridge".into()),
                labels: Some(self.labels(id)),
                ..Default::default()
            })
            .await
            .map_err(failed)?;

        let port_key = format!("{}/tcp", spec.port);
        let hardening = self.hardening_for(&spec.image);
        let mut host_config = base_host_config(spec, &hardening);
        host_config.network_mode = Some(network.clone());
        host_config.port_bindings = Some(HashMap::from([(
            port_key.clone(),
            Some(vec![PortBinding {
                host_ip: Some(self.bind_ip.clone()),
                host_port: Some(String::new()),
            }]),
        )]));
        let body = ContainerCreateBody {
            image: Some(spec.image.clone()),
            hostname: hardening.hostname.clone(),
            env: Some(spec.env.iter().map(|(k, v)| format!("{k}={v}")).collect()),
            exposed_ports: Some(HashMap::from([(port_key.clone(), HashMap::new())])),
            labels: Some(self.request_labels(request)),
            host_config: Some(host_config),
            ..Default::default()
        };
        let name = self.container_name(request);
        let options = CreateContainerOptionsBuilder::new().name(&name).build();
        let created = match self.docker.create_container(Some(options), body).await {
            Ok(created) => created,
            Err(e) => {
                let _ = self.docker.remove_network(&network).await;
                return Err(failed(e));
            }
        };
        if let Err(e) = self.put_files(&created.id, &request.files).await {
            let _ = self.stop(&created.id).await;
            return Err(e);
        }
        if let Err(e) = self
            .docker
            .start_container(
                &created.id,
                None::<bollard::query_parameters::StartContainerOptions>,
            )
            .await
        {
            let _ = self.stop(&created.id).await;
            return Err(failed(e));
        }
        if let Err(e) = self.settle_files(&created.id, &request.files).await {
            let _ = self.stop(&created.id).await;
            return Err(e);
        }
        let inspected = self
            .docker
            .inspect_container(
                &created.id,
                None::<bollard::query_parameters::InspectContainerOptions>,
            )
            .await
            .map_err(failed)?;
        let host_port = inspected
            .network_settings
            .and_then(|n| n.ports)
            .and_then(|mut ports| ports.remove(&port_key))
            .flatten()
            .and_then(|bindings| bindings.into_iter().next())
            .and_then(|b| b.host_port)
            .and_then(|p| p.parse::<u16>().ok());
        match host_port {
            Some(host_port) => Ok(Started::new(created.id, host_port, None)),
            None => {
                let _ = self.stop(&created.id).await;
                Err(RuntimeError::Failed("no published port".into()))
            }
        }
    }
}

#[async_trait]
impl InstanceRuntime for DockerRuntime {
    async fn start(&self, request: &StartRequest) -> Result<Started, RuntimeError> {
        match &request.placement {
            Placement::Published => self.start_published(request).await,
            Placement::Lab {
                network, ip, route, ..
            } => {
                let started = self.start_lab(request, network, ip).await?;
                if let Some(route) = route
                    && let Err(e) = self.add_route(&started.handle, route).await
                {
                    let _ = self.stop(&started.handle).await;
                    return Err(e);
                }
                Ok(started)
            }
        }
    }

    async fn start_verifier(&self, spec: &VerifierSpec) -> Result<String, RuntimeError> {
        self.start_verifier_container(spec).await
    }

    async fn list_verifiers(&self) -> Result<Vec<Managed>, RuntimeError> {
        let filters = HashMap::from([(
            "label".to_owned(),
            vec![format!("{LABEL_VERIFIER}={}", self.scope)],
        )]);
        let options = ListContainersOptionsBuilder::new()
            .all(true)
            .filters(&filters)
            .build();
        let list = self
            .docker
            .list_containers(Some(options))
            .await
            .map_err(failed)?;
        Ok(list
            .into_iter()
            .filter_map(|c| {
                let id = c.id?;
                let of = c.labels?.get("kymo.verifier-of").cloned()?;
                Some(Managed {
                    handle: id,
                    instance_id: of,
                })
            })
            .collect())
    }

    async fn stop(&self, handle: &str) -> Result<(), RuntimeError> {
        // Read the instance id before the container is gone: it names the network.
        let network = match self
            .docker
            .inspect_container(
                handle,
                None::<bollard::query_parameters::InspectContainerOptions>,
            )
            .await
        {
            Ok(info) => info
                .config
                .and_then(|c| c.labels)
                .and_then(|l| l.get(LABEL_INSTANCE).cloned())
                .map(|id| self.network_name(&id)),
            Err(e) if is_missing(&e) => None,
            Err(e) => return Err(failed(e)),
        };
        // Instances are disposable, so skip the stop grace period: a service running as
        // PID 1 often ignores SIGTERM and would make every Stop wait ten seconds.
        let _ = self
            .docker
            .kill_container(
                handle,
                Some(KillContainerOptionsBuilder::new().signal("SIGKILL").build()),
            )
            .await;
        let options = RemoveContainerOptionsBuilder::new()
            .force(true)
            .v(true)
            .build();
        match self.docker.remove_container(handle, Some(options)).await {
            Ok(()) => {}
            Err(e) if is_missing(&e) => {}
            Err(e) => return Err(failed(e)),
        }
        if let Some(network) = network {
            match self.docker.remove_network(&network).await {
                Ok(()) => {}
                Err(e) if is_missing(&e) => {}
                Err(e) => return Err(failed(e)),
            }
        }
        Ok(())
    }

    async fn status(&self, handle: &str) -> Result<RuntimeStatus, RuntimeError> {
        match self
            .docker
            .inspect_container(
                handle,
                None::<bollard::query_parameters::InspectContainerOptions>,
            )
            .await
        {
            Ok(info) => Ok(if info.state.and_then(|s| s.running).unwrap_or(false) {
                RuntimeStatus::Running
            } else {
                RuntimeStatus::Exited
            }),
            Err(e) if is_missing(&e) => Ok(RuntimeStatus::Missing),
            Err(e) => Err(failed(e)),
        }
    }

    async fn list_managed(&self) -> Result<Vec<Managed>, RuntimeError> {
        let filters = HashMap::from([(
            "label".to_owned(),
            vec![format!("{LABEL_MANAGED}={}", self.scope)],
        )]);
        let options = ListContainersOptionsBuilder::new()
            .all(true)
            .filters(&filters)
            .build();
        let list = self
            .docker
            .list_containers(Some(options))
            .await
            .map_err(failed)?;
        Ok(list
            .into_iter()
            .filter_map(|c| {
                let id = c.id?;
                let instance = c.labels?.get(LABEL_INSTANCE).cloned()?;
                Some(Managed {
                    handle: id,
                    instance_id: instance,
                })
            })
            .collect())
    }

    async fn ensure_lab(&self, network: &str, subnet: &str) -> Result<(), RuntimeError> {
        if !valid_network_name(network)
            || !subnet
                .chars()
                .all(|c| c.is_ascii_digit() || c == '.' || c == '/')
        {
            return Err(RuntimeError::Failed(
                "the lab network or subnet is not valid".into(),
            ));
        }
        let mut options = HashMap::new();
        if self.is_podman().await {
            options.insert("isolate".to_owned(), "true".to_owned());
        }
        let labels = HashMap::from([
            (LABEL_MANAGED.to_owned(), self.scope.clone()),
            ("kymo.lab".to_owned(), network.to_owned()),
        ]);
        let created = self
            .docker
            .create_network(NetworkCreateRequest {
                name: network.to_owned(),
                driver: Some("bridge".into()),
                // No route out of the lab, and Docker or Podman add no outside NAT for it.
                internal: Some(true),
                ipam: Some(Ipam {
                    config: Some(vec![IpamConfig {
                        subnet: Some(subnet.to_owned()),
                        ..Default::default()
                    }]),
                    ..Default::default()
                }),
                options: Some(options),
                labels: Some(labels),
                ..Default::default()
            })
            .await;
        match created {
            Ok(_) => Ok(()),
            Err(e)
                if matches!(
                    &e,
                    bollard::errors::Error::DockerResponseServerError {
                        status_code: 409,
                        ..
                    }
                ) || e.to_string().contains("already exists") =>
            {
                Ok(())
            }
            Err(e) => Err(failed(e)),
        }
    }

    async fn remove_lab(&self, network: &str) -> Result<(), RuntimeError> {
        if !valid_network_name(network) {
            return Err(RuntimeError::Failed("the lab network is not valid".into()));
        }
        match self.docker.remove_network(network).await {
            Ok(()) => Ok(()),
            Err(e) if is_missing(&e) => Ok(()),
            Err(e) => Err(failed(e)),
        }
    }

    async fn reachable(&self, host_port: u16) -> bool {
        // Connect the way a player would: to the address the port is published on. A wildcard
        // address means any local address works, so use loopback.
        let ip = match self.bind_ip.as_str() {
            "0.0.0.0" | "" | "::" => "127.0.0.1",
            other => other,
        };
        let connect = tokio::net::TcpStream::connect((ip, host_port));
        matches!(
            tokio::time::timeout(std::time::Duration::from_secs(2), connect).await,
            Ok(Ok(_))
        )
    }
}

// ---------- one-off jobs ----------

const LABEL_JOB: &str = "kymo.job";
/// Time given on top of a job's own limit for the container to be created and started.
const JOB_START_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

impl DockerRuntime {
    /// Whether an image is on this machine. A manifest that names an image nobody built is the
    /// commonest lab host mistake, and Docker only says so when the first player starts it.
    pub async fn image_present(&self, image: &str) -> Result<bool, RuntimeError> {
        match self.docker.inspect_image(image).await {
            Ok(_) => Ok(true),
            Err(e) if is_missing(&e) => Ok(false),
            Err(e) => Err(failed(e)),
        }
    }

    /// Removes job containers a crashed process left behind. Returns how many.
    pub async fn reap_jobs(&self) -> Result<usize, RuntimeError> {
        let filters = HashMap::from([(
            "label".to_owned(),
            vec![format!("{LABEL_JOB}={}", self.scope)],
        )]);
        let options = ListContainersOptionsBuilder::new()
            .all(true)
            .filters(&filters)
            .build();
        let found = self
            .docker
            .list_containers(Some(options))
            .await
            .map_err(failed)?;
        let mut removed = 0;
        for c in found {
            if let Some(id) = c.id {
                let options = RemoveContainerOptionsBuilder::new()
                    .force(true)
                    .v(true)
                    .build();
                if self
                    .docker
                    .remove_container(&id, Some(options))
                    .await
                    .is_ok()
                {
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }
}

#[async_trait]
impl crate::oneshot::JobRunner for DockerRuntime {
    async fn run_job(
        &self,
        job: &crate::oneshot::Job,
    ) -> Result<crate::oneshot::JobOutcome, RuntimeError> {
        use bollard::container::LogOutput;
        use bollard::models::ResourcesUlimits;
        use bollard::query_parameters::AttachContainerOptionsBuilder;
        use futures_util::StreamExt;
        use tokio::io::AsyncWriteExt;

        let mode = if job.writable { "rw" } else { "ro" };
        let mb = i64::from(job.memory_mb) * 1024 * 1024;
        let fsize = i64::from(job.file_size_mb) * 1024 * 1024;
        let host_config = HostConfig {
            memory: Some(mb),
            memory_swap: Some(mb),
            nano_cpus: Some(i64::from(job.cpu_millis) * 1_000_000),
            pids_limit: Some(i64::from(job.pids)),
            cap_drop: Some(vec!["ALL".into()]),
            security_opt: Some(vec![
                "no-new-privileges".into(),
                format!("seccomp={JUDGE_SECCOMP}"),
            ]),
            runtime: self
                .judge_runtime
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            readonly_rootfs: Some(true),
            privileged: Some(false),
            auto_remove: Some(false),
            network_mode: Some("none".into()),
            binds: Some(vec![format!("{}:/work:{mode}", job.dir.display())]),
            tmpfs: Some(HashMap::from([(
                "/tmp".to_owned(),
                "rw,noexec,nosuid,nodev,size=64m".to_owned(),
            )])),
            // No shared memory with anything else, and a small private one.
            ipc_mode: Some("none".into()),
            shm_size: Some(8 * 1024 * 1024),
            ulimits: Some(vec![
                ResourcesUlimits {
                    name: Some("nofile".into()),
                    soft: Some(256),
                    hard: Some(256),
                },
                ResourcesUlimits {
                    name: Some("fsize".into()),
                    soft: Some(fsize),
                    hard: Some(fsize),
                },
                ResourcesUlimits {
                    name: Some("core".into()),
                    soft: Some(0),
                    hard: Some(0),
                },
            ]),
            ..Default::default()
        };
        let body = ContainerCreateBody {
            image: Some(job.image.clone()),
            cmd: Some(job.cmd.clone()),
            user: Some("65534:65534".into()),
            working_dir: Some("/work".into()),
            open_stdin: Some(true),
            stdin_once: Some(true),
            attach_stdin: Some(true),
            attach_stdout: Some(true),
            attach_stderr: Some(true),
            network_disabled: Some(true),
            labels: Some(HashMap::from([(LABEL_JOB.to_owned(), self.scope.clone())])),
            host_config: Some(host_config),
            ..Default::default()
        };
        let created = self
            .docker
            .create_container(
                None::<bollard::query_parameters::CreateContainerOptions>,
                body,
            )
            .await
            .map_err(failed)?;
        let id = created.id;
        let result = async {
            let mut attached = self
                .docker
                .attach_container(
                    &id,
                    Some(
                        AttachContainerOptionsBuilder::new()
                            .stdin(true)
                            .stdout(true)
                            .stderr(true)
                            .stream(true)
                            .build(),
                    ),
                )
                .await
                .map_err(failed)?;
            let started = std::time::Instant::now();
            self.docker
                .start_container(
                    &id,
                    None::<bollard::query_parameters::StartContainerOptions>,
                )
                .await
                .map_err(failed)?;
            let deadline = started + job.timeout + JOB_START_GRACE;
            // The input is written and closed in the background, so a program that never reads it
            // cannot stall the job; the deadline below still ends it.
            let input = job.stdin.clone();
            tokio::spawn(async move {
                let _ = attached.input.write_all(&input).await;
                let _ = attached.input.shutdown().await;
            });
            let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
            let (mut timed_out, mut exceeded) = (false, false);
            let mut output = attached.output;
            loop {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                match tokio::time::timeout(left, output.next()).await {
                    Err(_) => {
                        timed_out = true;
                        break;
                    }
                    Ok(None) => break,
                    Ok(Some(Err(_))) => break,
                    Ok(Some(Ok(chunk))) => {
                        let (target, bytes) = match chunk {
                            LogOutput::StdErr { message } => (&mut stderr, message),
                            LogOutput::StdOut { message } | LogOutput::Console { message } => {
                                (&mut stdout, message)
                            }
                            LogOutput::StdIn { .. } => continue,
                        };
                        if target.len() + bytes.len() > job.output_limit {
                            let room = job.output_limit.saturating_sub(target.len());
                            target.extend_from_slice(&bytes[..room.min(bytes.len())]);
                            exceeded = true;
                            break;
                        }
                        target.extend_from_slice(&bytes);
                    }
                }
            }
            // Close the stream now. The daemon waits for an attached stream to drain before it
            // finishes a container, so a stream left open (after an output flood) stalls every
            // later call, the kill and the removal included.
            drop(output);
            // Output has ended; the program may still be running (closed its streams). Wait for it
            // within what is left of the deadline, then end it.
            let mut state = None;
            while !timed_out && !exceeded {
                let inspected = self
                    .docker
                    .inspect_container(
                        &id,
                        None::<bollard::query_parameters::InspectContainerOptions>,
                    )
                    .await
                    .map_err(failed)?;
                let s = inspected.state.unwrap_or_default();
                if s.running != Some(true) {
                    state = Some(s);
                    break;
                }
                if std::time::Instant::now() >= deadline {
                    timed_out = true;
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            let wall_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            if timed_out || exceeded {
                let _ = self
                    .docker
                    .kill_container(
                        &id,
                        Some(KillContainerOptionsBuilder::new().signal("KILL").build()),
                    )
                    .await;
            }
            let state = match state {
                Some(s) => s,
                None => self
                    .docker
                    .inspect_container(
                        &id,
                        None::<bollard::query_parameters::InspectContainerOptions>,
                    )
                    .await
                    .map_err(failed)?
                    .state
                    .unwrap_or_default(),
            };
            Ok(crate::oneshot::JobOutcome {
                exit_code: if timed_out || exceeded {
                    None
                } else {
                    state.exit_code
                },
                stdout,
                stderr,
                timed_out,
                oom: state.oom_killed == Some(true),
                output_exceeded: exceeded,
                wall_ms,
            })
        }
        .await;
        // Whatever happened, the container goes.
        let options = RemoveContainerOptionsBuilder::new()
            .force(true)
            .v(true)
            .build();
        let _ = self.docker.remove_container(&id, Some(options)).await;
        result
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_judge_seccomp_profile_is_valid_and_drops_what_a_submission_never_needs() {
        let v: serde_json::Value = serde_json::from_str(JUDGE_SECCOMP).unwrap();
        assert_eq!(v["defaultAction"], "SCMP_ACT_ERRNO");
        let allowed: Vec<&str> = v["syscalls"]
            .as_array()
            .unwrap()
            .iter()
            // Entries that name a capability only apply to containers holding it; the judge has none.
            .filter(|s| s["action"] == "SCMP_ACT_ALLOW" && s["includes"]["caps"].is_null())
            .flat_map(|s| {
                s["names"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|n| n.as_str())
            })
            .collect();
        for gone in ["ptrace", "process_vm_readv", "process_vm_writev"] {
            assert!(!allowed.contains(&gone), "{gone} must not be allowed");
        }
        assert!(allowed.contains(&"read") && allowed.contains(&"execve"));
        assert!(!allowed.contains(&"mount") && !allowed.contains(&"unshare"));
    }

    #[test]
    fn the_judge_runtime_name_is_checked() {
        let d = DockerRuntime::connect("127.0.0.1").unwrap();
        assert!(d.set_judge_runtime(Some("runsc".into())).is_ok());
        assert!(d.set_judge_runtime(Some("a b".into())).is_err());
        assert!(d.set_judge_runtime(Some(String::new())).is_err());
        assert!(d.set_judge_runtime(None).is_ok());
    }

    use super::*;

    fn spec() -> InstanceSpec {
        InstanceSpec {
            image: "lab/box:1".into(),
            port: 22,
            cpu_millis: 500,
            memory_mb: 256,
            pids: 128,
            ttl_secs: 600,
            env: vec![],
            read_only: true,
        }
    }

    #[test]
    fn a_flag_file_is_a_valid_tar_entry() {
        let tar = tar_file("user.txt", b"KYMO{x}\n", 0o640, 1000, 1001);
        assert_eq!(tar.len(), 512 + 512 + 1024);
        assert_eq!(&tar[0..8], b"user.txt");
        assert_eq!(&tar[100..107], b"0000640");
        assert_eq!(&tar[124..135], b"00000000010");
        assert_eq!(&tar[257..262], b"ustar");
        let sum: u32 = tar[..512]
            .iter()
            .enumerate()
            .map(|(i, b)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    u32::from(*b)
                }
            })
            .sum();
        assert_eq!(&tar[148..154], format!("{sum:06o}").as_bytes());
        assert_eq!(&tar[512..520], b"KYMO{x}\n");
        let entry = tar_first_entry(&tar).unwrap();
        assert_eq!((entry.uid, entry.gid, entry.mode), (1000, 1001, 0o640));
        assert_eq!(entry.content, b"KYMO{x}\n");
    }

    #[test]
    fn an_owner_is_resolved_from_the_images_accounts() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\nctf:x:1000:1000::/home/ctf:/bin/bash\n";
        let group = "root:x:0:\nctf:x:1000:\nops:x:2000:\n";
        assert_eq!(resolve_owner("ctf", passwd, group), Some((1000, 1000)));
        assert_eq!(resolve_owner("ctf:ops", passwd, group), Some((1000, 2000)));
        assert_eq!(resolve_owner("root:root", passwd, group), Some((0, 0)));
        assert_eq!(resolve_owner("501:502", passwd, group), Some((501, 502)));
        assert_eq!(resolve_owner("nobody", passwd, group), None);
        assert_eq!(resolve_owner("ctf:nogroup", passwd, group), None);
    }

    #[test]
    fn the_default_drops_every_capability_and_blocks_new_privileges() {
        let host = base_host_config(&spec(), &Hardening::default());
        assert_eq!(host.cap_drop, Some(vec!["ALL".to_owned()]));
        assert_eq!(host.cap_add, None);
        assert_eq!(
            host.security_opt,
            Some(vec!["no-new-privileges".to_owned()])
        );
        assert_eq!(host.privileged, Some(false));
        assert_eq!(host.readonly_rootfs, Some(true));
    }

    #[test]
    fn a_manifest_can_add_allowed_capabilities_back_and_allow_setuid() {
        let relaxed = Hardening {
            cap_add: vec!["SETUID".into(), "SETGID".into(), "SYS_CHROOT".into()],
            no_new_privileges: false,
            hostname: None,
        };
        assert!(relaxed.check().is_ok());
        assert!(relaxed.is_relaxed());
        let host = base_host_config(&spec(), &relaxed);
        // Everything is still dropped first; the allowed few are added back.
        assert_eq!(host.cap_drop, Some(vec!["ALL".to_owned()]));
        assert_eq!(host.cap_add.as_ref().map(Vec::len), Some(3));
        assert_eq!(host.security_opt, None);
        // Limits, the read-only root and the unprivileged flag are untouched.
        assert_eq!(host.pids_limit, Some(128));
        assert_eq!(host.privileged, Some(false));
        assert_eq!(host.readonly_rootfs, Some(true));
    }

    #[test]
    fn dangerous_capabilities_are_refused_and_never_reach_the_container() {
        for cap in [
            "SYS_ADMIN",
            "NET_ADMIN",
            "SYS_PTRACE",
            "SYS_MODULE",
            "DAC_READ_SEARCH",
            "SYS_RAWIO",
            "SYS_TIME",
            "ALL",
            "CAP_CHOWN",
            "chown",
        ] {
            let h = Hardening {
                cap_add: vec![cap.into()],
                no_new_privileges: true,
                hostname: None,
            };
            assert!(h.check().is_err(), "{cap} must be refused");
            // Even if a bad value got this far, the container would not get it.
            assert_eq!(base_host_config(&spec(), &h).cap_add, None, "{cap}");
        }
    }

    #[test]
    fn the_allowlist_is_dockers_default_set_and_holds_nothing_that_reads_the_host() {
        for cap in ALLOWED_CAPS {
            assert!(
                !cap.starts_with("SYS_ADMIN") && *cap != "SYS_PTRACE" && *cap != "DAC_READ_SEARCH"
            );
        }
        assert!(ALLOWED_CAPS.contains(&"SETUID") && ALLOWED_CAPS.contains(&"SYS_CHROOT"));
    }

    #[test]
    fn a_lab_route_is_a_plain_network_through_a_plain_address() {
        let ok = LabRoute {
            to: "10.8.0.0/16".into(),
            via: "10.77.0.2".into(),
        };
        assert_eq!(
            route_command(&ok),
            Some(
                ["route", "replace", "10.8.0.0/16", "via", "10.77.0.2"]
                    .map(String::from)
                    .to_vec()
            )
        );
        for (to, via) in [
            ("0.0.0.0/0", "10.77.0.2"),
            ("10.8.0.0/4", "10.77.0.2"),
            ("10.8.0.0/31", "10.77.0.2"),
            ("10.8.0.0", "10.77.0.2"),
            ("10.8.0.0/16; reboot", "10.77.0.2"),
            ("10.8.0.0/16", "gw"),
        ] {
            let bad = LabRoute {
                to: to.into(),
                via: via.into(),
            };
            assert_eq!(route_command(&bad), None, "{to} via {via}");
        }
    }
}
