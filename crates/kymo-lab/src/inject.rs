//! Flag delivery on the lab host: what a manifest declares (`inject`, `verifier`), and the plan
//! that turns the flags of one run into environment variables, files to write over SSH, and
//! flags to hold for the Verifier. Pure: nothing here touches the network or the disk.

use kymo_instances::{FlagDelivery, RunFlag};
use serde::{Deserialize, Serialize};

use crate::manifest::Refusal;
use crate::protocol::LabPlacement;

const MAX_NAME: usize = 32;
const MAX_PATH: usize = 200;
const MAX_COMMAND: usize = 500;
const MAX_COMMANDS: usize = 8;
const DEFAULT_SSH_PORT: u16 = 22;
const DEFAULT_WINRM_PORT: u16 = 5985;
const DEFAULT_WINRM_TLS_PORT: u16 = 5986;
const DEFAULT_VERIFIER_PORT: u16 = 8080;
const DEFAULT_VERIFIER_MEMORY_MB: u32 = 128;
const DEFAULT_VERIFIER_CPU_MILLIS: u32 = 250;

/// The port is chosen by the protocol unless the manifest sets one.
fn no_port() -> u16 {
    0
}

fn verifier_port() -> u16 {
    DEFAULT_VERIFIER_PORT
}

/// How the lab host reaches a virtual machine to put the flags in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// Linux: SSH, with a key or a password.
    #[default]
    Ssh,
    /// Windows: WinRM over HTTP, with the administrator's password.
    Winrm,
}

/// How the lab host puts a run's flags into an instance. Containers get a file written before
/// the service starts (or, for a service that reads one, an environment variable), virtual
/// machines get a file written over SSH or, for Windows, WinRM.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inject {
    /// A virtual machine's SSH or WinRM port. Left out, it is 22 for SSH and 5985 for WinRM.
    #[serde(default = "no_port")]
    pub port: u16,
    /// `ssh` (the default) or `winrm`.
    #[serde(default)]
    pub protocol: Protocol,
    /// The account the files are written as (a virtual machine).
    pub user: Option<String>,
    /// WinRM over HTTPS (port 5986), encrypted by TLS. The machine's certificate is accepted
    /// as it is, the way an SSH host key is.
    #[serde(default)]
    pub https: bool,
    /// WinRM: the account's password.
    pub password: Option<String>,
    /// WinRM: a file on the lab host holding the password, so it stays out of the manifest.
    pub password_file: Option<String>,
    /// WinRM: the account's NT hash instead of its password (32 hex digits, or `LM:NT`).
    pub nt_hash: Option<String>,
    /// WinRM: a file on the lab host holding the NT hash.
    pub nt_hash_file: Option<String>,
    /// Path to a private key. Preferred over the password when both are declared.
    pub ssh_key: Option<String>,
    pub ssh_password: Option<String>,
    /// Write through `sudo -n`.
    #[serde(default)]
    pub sudo: bool,
    /// Commands run on the machine before any flag is written, in order, for example to start
    /// a service. A virtual machine only.
    #[serde(default)]
    pub before: Vec<String>,
    /// Commands run after every flag is written, in order, for example to copy a flag file into
    /// a container inside the machine. A virtual machine only.
    #[serde(default)]
    pub after: Vec<String>,
    pub flags: Vec<FlagTarget>,
}

/// Where one named flag goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlagTarget {
    pub name: String,
    /// A container, instead of a path: the environment variable that carries it. The variable
    /// stays in the environment of the container's first process, so use it only for a service
    /// that reads its flag from the variable. A machine a player logs in to takes a path.
    pub env: Option<String>,
    /// The absolute path of the file, in a virtual machine or a container.
    pub path: Option<String>,
    /// A virtual machine, instead of a path: a command that receives the flag on its standard
    /// input, for example `docker exec -i web sh -c 'cat > /flag.txt'`. The flag never touches
    /// the machine's disk and never appears in a command line.
    pub command: Option<String>,
    /// With a path: delete the file once the `after` commands have run, whether or not they
    /// succeeded, so the flag does not stay on the machine's disk.
    #[serde(default)]
    pub remove: bool,
    /// `user` or `user:group`, applied after the file is written.
    pub owner: Option<String>,
    /// Octal permissions, for example `0640`. Defaults to `0600`.
    pub mode: Option<String>,
}

/// A Verifier the lab host starts next to each instance of this artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifierBlock {
    /// A directory name under the verifiers directory, holding `verifier.json` and the scripts.
    pub definition: String,
    #[serde(default = "verifier_port")]
    pub port: u16,
    pub memory_mb: Option<u32>,
    pub cpu_millis: Option<u32>,
}

impl VerifierBlock {
    pub fn memory_mb(&self) -> u32 {
        self.memory_mb.unwrap_or(DEFAULT_VERIFIER_MEMORY_MB)
    }

    pub fn cpu_millis(&self) -> u32 {
        self.cpu_millis.unwrap_or(DEFAULT_VERIFIER_CPU_MILLIS)
    }

    pub fn check(&self) -> Result<(), String> {
        let name_ok = !self.definition.is_empty()
            && self.definition.len() <= 64
            && !self.definition.starts_with('.')
            && self
                .definition
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c));
        if !name_ok {
            return Err(
                "verifier.definition is a directory name: lowercase letters, digits, . _ -".into(),
            );
        }
        if self.port == 0 {
            return Err("verifier.port must be between 1 and 65535".into());
        }
        if !(16..=2048).contains(&self.memory_mb()) {
            return Err("verifier.memory_mb is 16 to 2048".into());
        }
        if !(50..=4000).contains(&self.cpu_millis()) {
            return Err("verifier.cpu_millis is 50 to 4000".into());
        }
        Ok(())
    }
}

fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn env_name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// A path that is safe to hand to a shell as one quoted word and cannot climb out of where it
/// was meant to go.
fn path_ok(path: &str) -> bool {
    path_ok_for(path, Protocol::Ssh)
}

/// A Linux path starts with `/`; a Windows path with a drive letter, written with forward
/// slashes (`C:/Users/Public/user.txt`).
fn path_ok_for(path: &str, protocol: Protocol) -> bool {
    let start = match protocol {
        Protocol::Ssh => path.starts_with('/'),
        Protocol::Winrm => {
            let b = path.as_bytes();
            b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/'
        }
    };
    start
        && path.len() <= MAX_PATH
        && !path.ends_with('/')
        && path.split('/').all(|part| part != "." && part != "..")
        && path.chars().enumerate().all(|(i, c)| {
            c.is_ascii_alphanumeric()
                || "/._-".contains(c)
                || (protocol == Protocol::Winrm && i == 1 && c == ':')
        })
}

fn owner_ok(owner: &str) -> bool {
    let part_ok = |p: &str| {
        !p.is_empty()
            && p.len() <= 32
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    match owner.split_once(':') {
        Some((user, group)) => part_ok(user) && part_ok(group),
        None => part_ok(owner),
    }
}

/// A command for the machine's shell: one line of printable text. It comes from the manifest,
/// which only the lab host's administrator writes, so it may use the shell; it is still kept to a
/// sane size and to a single line.
fn command_ok(command: &str) -> bool {
    !command.trim().is_empty()
        && command.len() <= MAX_COMMAND
        && !command.chars().any(char::is_control)
}

fn mode_ok(mode: &str) -> bool {
    (3..=4).contains(&mode.len()) && mode.chars().all(|c| ('0'..='7').contains(&c))
}

impl Inject {
    /// The port the lab host connects to.
    pub fn port(&self) -> u16 {
        match (self.port, self.protocol) {
            (0, Protocol::Ssh) => DEFAULT_SSH_PORT,
            (0, Protocol::Winrm) if self.https => DEFAULT_WINRM_TLS_PORT,
            (0, Protocol::Winrm) => DEFAULT_WINRM_PORT,
            (port, _) => port,
        }
    }

    /// Checks the block for a container (`vm` false) or a virtual machine. `reserved` are the
    /// environment names the manifest already uses.
    pub fn check(&self, vm: bool, reserved: &[String]) -> Result<(), String> {
        if self.flags.is_empty() {
            return Err("inject lists no flags".into());
        }
        let mut names = std::collections::BTreeSet::new();
        for flag in &self.flags {
            if !name_ok(&flag.name) {
                return Err(format!(
                    "inject flag name {:?} is 1 to 32 characters: lowercase letters, digits, underscores",
                    flag.name
                ));
            }
            if !names.insert(flag.name.as_str()) {
                return Err(format!("inject names {} twice", flag.name));
            }
            if vm {
                if flag.env.is_some() {
                    return Err(format!(
                        "flag {}: a virtual machine takes a path or a command, not an env variable",
                        flag.name
                    ));
                }
                match (&flag.path, &flag.command) {
                    (Some(_), Some(_)) => {
                        return Err(format!(
                            "flag {}: give a path or a command, not both",
                            flag.name
                        ));
                    }
                    (None, None) => {
                        return Err(format!("flag {} needs a path or a command", flag.name));
                    }
                    (Some(path), None) => {
                        if !path_ok_for(path, self.protocol) {
                            return Err(match self.protocol {
                                Protocol::Ssh => format!(
                                    "flag {}: the path is absolute, without .. and with only letters, digits and / . _ -",
                                    flag.name
                                ),
                                Protocol::Winrm => format!(
                                    "flag {}: a Windows path starts with a drive and uses forward slashes, like C:/Users/Public/user.txt, with only letters, digits and / . _ -",
                                    flag.name
                                ),
                            });
                        }
                        if flag.owner.as_deref().is_some_and(|o| !owner_ok(o)) {
                            return Err(format!("flag {}: owner is user or user:group", flag.name));
                        }
                        if flag.mode.as_deref().is_some_and(|m| !mode_ok(m)) {
                            return Err(format!("flag {}: mode is octal, like 0640", flag.name));
                        }
                    }
                    (None, Some(command)) => {
                        if !command_ok(command) {
                            return Err(format!(
                                "flag {}: the command is one line, up to {MAX_COMMAND} characters",
                                flag.name
                            ));
                        }
                        if flag.owner.is_some() || flag.mode.is_some() || flag.remove {
                            return Err(format!(
                                "flag {}: owner, mode and remove belong to a path; a command writes the flag itself",
                                flag.name
                            ));
                        }
                    }
                }
            } else {
                if flag.command.is_some() || flag.remove {
                    return Err(format!(
                        "flag {}: a container takes a path or an env variable; command and remove are for virtual machines",
                        flag.name
                    ));
                }
                match (&flag.path, &flag.env) {
                    (Some(_), Some(_)) => {
                        return Err(format!(
                            "flag {}: give a path or an env variable, not both",
                            flag.name
                        ));
                    }
                    (None, None) => {
                        return Err(format!(
                            "flag {} needs a path or an env variable",
                            flag.name
                        ));
                    }
                    (Some(path), None) => {
                        if !path_ok(path) {
                            return Err(format!(
                                "flag {}: the path is absolute, without .. and with only letters, digits and / . _ -",
                                flag.name
                            ));
                        }
                        if flag.owner.as_deref().is_some_and(|o| !owner_ok(o)) {
                            return Err(format!("flag {}: owner is user or user:group", flag.name));
                        }
                        if flag.mode.as_deref().is_some_and(|m| !mode_ok(m)) {
                            return Err(format!("flag {}: mode is octal, like 0640", flag.name));
                        }
                    }
                    (None, Some(env)) => {
                        if flag.owner.is_some() || flag.mode.is_some() {
                            return Err(format!(
                                "flag {}: owner and mode belong to a path",
                                flag.name
                            ));
                        }
                        if !env_name_ok(env) {
                            return Err(format!(
                                "flag {}: {env} is not a valid variable name",
                                flag.name
                            ));
                        }
                        if reserved.contains(env) {
                            return Err(format!(
                                "flag {}: {env} is already set by the manifest",
                                flag.name
                            ));
                        }
                    }
                }
            }
        }
        for (label, list) in [("before", &self.before), ("after", &self.after)] {
            if !vm && !list.is_empty() {
                return Err(format!("inject.{label} is for virtual machines"));
            }
            if list.len() > MAX_COMMANDS {
                return Err(format!(
                    "inject.{label} lists at most {MAX_COMMANDS} commands"
                ));
            }
            if list.iter().any(|c| !command_ok(c)) {
                return Err(format!(
                    "inject.{label}: each command is one line, up to {MAX_COMMAND} characters"
                ));
            }
        }
        if vm {
            if self.user.as_deref().is_none_or(str::is_empty) {
                return Err("inject needs a user for a virtual machine".into());
            }
            match self.protocol {
                Protocol::Ssh => {
                    if self.https {
                        return Err("https is for protocol winrm".into());
                    }
                    if self.ssh_key.is_none() && self.ssh_password.is_none() {
                        return Err("inject needs ssh_key or ssh_password".into());
                    }
                    if self.password.is_some()
                        || self.password_file.is_some()
                        || self.nt_hash.is_some()
                        || self.nt_hash_file.is_some()
                    {
                        return Err(
                            "password, password_file, nt_hash and nt_hash_file are for protocol winrm; SSH uses ssh_password".into(),
                        );
                    }
                }
                Protocol::Winrm => {
                    let given = [
                        &self.password,
                        &self.password_file,
                        &self.nt_hash,
                        &self.nt_hash_file,
                    ]
                    .iter()
                    .filter(|v| v.as_deref().is_some_and(|t| !t.is_empty()))
                    .count();
                    if given != 1 {
                        return Err(
                            "a winrm inject needs exactly one of password, password_file, nt_hash, nt_hash_file".into(),
                        );
                    }
                    if self
                        .nt_hash
                        .as_deref()
                        .is_some_and(|h| crate::ntlm::parse_nt_hash(h).is_none())
                    {
                        return Err("inject.nt_hash is 32 hex digits, or LM:NT".into());
                    }
                    for file in [&self.password_file, &self.nt_hash_file]
                        .into_iter()
                        .flatten()
                    {
                        if !file.starts_with('/') {
                            return Err(
                                "password_file and nt_hash_file are absolute paths on the lab host"
                                    .into(),
                            );
                        }
                    }
                    if self.ssh_key.is_some() || self.ssh_password.is_some() || self.sudo {
                        return Err(
                            "ssh_key, ssh_password and sudo are for SSH; WinRM uses user and password".into(),
                        );
                    }
                    if self
                        .flags
                        .iter()
                        .any(|f| f.owner.as_deref().is_some_and(|o| o.contains(':')))
                    {
                        return Err(
                            "a Windows owner is just the account name, with no group".into()
                        );
                    }
                }
            }
        } else if self.user.is_some()
            || self.ssh_key.is_some()
            || self.ssh_password.is_some()
            || self.password.is_some()
            || self.password_file.is_some()
            || self.nt_hash.is_some()
            || self.nt_hash_file.is_some()
            || self.https
            || self.protocol != Protocol::Ssh
        {
            return Err("ssh and winrm settings in inject are for virtual machines".into());
        }
        Ok(())
    }
}

/// A file to write into a virtual machine. The value is a secret and stays out of `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct FileWrite {
    pub path: String,
    pub owner: Option<String>,
    pub mode: String,
    pub value: String,
    /// Delete the file after the `after` commands, success or not.
    pub remove: bool,
}

impl std::fmt::Debug for FileWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileWrite")
            .field("path", &self.path)
            .field("owner", &self.owner)
            .field("mode", &self.mode)
            .field("remove", &self.remove)
            .field("value", &"<hidden>")
            .finish()
    }
}

/// How much of a failed command's output goes into an error.
pub const OUTPUT_KEPT: usize = 300;

/// The last of a command's output with every flag value replaced, cut short, on one line. Shared
/// by the SSH and WinRM deliveries, so a flag never shows in an error.
pub fn scrub(output: &[u8], secrets: &[&str]) -> String {
    let mut text = String::from_utf8_lossy(output).into_owned();
    for secret in secrets.iter().filter(|s| !s.is_empty()) {
        text = text.replace(secret, "<flag>");
    }
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let skip = text.chars().count().saturating_sub(OUTPUT_KEPT);
    text.chars().skip(skip).collect()
}

/// A flag handed to a command on its standard input. The value is a secret and stays out of `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Pipe {
    pub command: String,
    pub value: String,
}

impl std::fmt::Debug for Pipe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipe")
            .field("command", &self.command)
            .field("value", &"<hidden>")
            .finish()
    }
}

/// Everything to do inside a virtual machine for one run, in order: `before` commands, the files
/// and piped flags, `after` commands, then the files marked for removal are deleted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GuestPlan {
    pub before: Vec<String>,
    pub files: Vec<FileWrite>,
    pub pipes: Vec<Pipe>,
    pub after: Vec<String>,
}

impl GuestPlan {
    /// Whether there is anything to do inside the machine.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.pipes.is_empty()
    }

    /// Every flag value in the plan, so output can be scrubbed before it is shown.
    pub fn secrets(&self) -> Vec<&str> {
        self.files
            .iter()
            .map(|f| f.value.as_str())
            .chain(self.pipes.iter().map(|p| p.value.as_str()))
            .collect()
    }
}

/// What to do with the flags of one run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlagPlan {
    /// Environment variables for a container.
    pub env: Vec<(String, String)>,
    /// Files for a container, written before it starts.
    pub container_files: Vec<FileWrite>,
    /// Files for a virtual machine.
    pub files: Vec<FileWrite>,
    /// Flags handed to a command inside a virtual machine.
    pub pipes: Vec<Pipe>,
    /// Commands run inside the machine before and after the flags are placed.
    pub before: Vec<String>,
    pub after: Vec<String>,
    /// Flags only the Verifier may release.
    pub held: Vec<RunFlag>,
    /// Whether a Verifier container starts with this run.
    pub verifier: bool,
}

fn refuse(message: impl Into<String>) -> Refusal {
    Refusal(message.into())
}

/// Turns the flags a run came with into a plan, refusing anything the manifest did not declare.
/// A request that names a flag the manifest has no place for is refused, so a typo cannot start
/// an instance without its flag. The Verifier and its address must agree on both sides.
pub fn plan_flags(
    flags: &[RunFlag],
    inject: Option<&Inject>,
    verifier: Option<&VerifierBlock>,
    vm: bool,
    lab: Option<&LabPlacement>,
) -> Result<FlagPlan, Refusal> {
    let wants_verifier = lab.is_some_and(|l| l.verifier_ip.is_some());
    if wants_verifier && verifier.is_none() {
        return Err(refuse("this image has no verifier in its manifest"));
    }
    if !wants_verifier && verifier.is_some() {
        return Err(refuse(
            "this image has a verifier, so the platform must give it an address",
        ));
    }
    let mut plan = FlagPlan {
        verifier: wants_verifier,
        ..FlagPlan::default()
    };
    for flag in flags {
        match flag.deliver {
            FlagDelivery::Hold => {
                if verifier.is_none() {
                    return Err(refuse("a held flag needs a verifier"));
                }
                plan.held.push(flag.clone());
            }
            FlagDelivery::Inject => {
                let target = inject
                    .and_then(|i| i.flags.iter().find(|t| t.name == flag.name))
                    .ok_or_else(|| {
                        refuse(format!(
                            "the manifest has no place for the flag named {}",
                            flag.name
                        ))
                    })?;
                if vm {
                    if let Some(command) = &target.command {
                        plan.pipes.push(Pipe {
                            command: command.clone(),
                            value: flag.value.clone(),
                        });
                    } else {
                        plan.files.push(FileWrite {
                            path: target
                                .path
                                .clone()
                                .ok_or_else(|| refuse("flag has no path or command"))?,
                            owner: target.owner.clone(),
                            mode: target.mode.clone().unwrap_or_else(|| "0600".into()),
                            value: flag.value.clone(),
                            remove: target.remove,
                        });
                    }
                } else if let Some(path) = &target.path {
                    plan.container_files.push(FileWrite {
                        path: path.clone(),
                        owner: target.owner.clone(),
                        mode: target.mode.clone().unwrap_or_else(|| "0600".into()),
                        value: flag.value.clone(),
                        remove: false,
                    });
                } else {
                    plan.env.push((
                        target
                            .env
                            .clone()
                            .ok_or_else(|| refuse("flag has no path or env"))?,
                        flag.value.clone(),
                    ));
                }
            }
        }
    }
    if vm && let Some(inject) = inject {
        plan.before = inject.before.clone();
        plan.after = inject.after.clone();
    }
    Ok(plan)
}

impl FlagPlan {
    /// What to do inside the machine, or none when nothing is injected into it.
    pub fn guest(&self) -> GuestPlan {
        GuestPlan {
            before: self.before.clone(),
            files: self.files.clone(),
            pipes: self.pipes.clone(),
            after: self.after.clone(),
        }
    }

    /// Whether a machine has to be reached over SSH before it counts as ready.
    pub fn has_guest_work(&self) -> bool {
        !self.files.is_empty() || !self.pipes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flag(name: &str, deliver: FlagDelivery) -> RunFlag {
        RunFlag {
            name: name.into(),
            value: format!("KYMO{{{name}}}"),
            deliver,
        }
    }

    fn container() -> Inject {
        serde_json::from_str(r#"{"flags":[{"name":"flag","env":"FLAG"}]}"#).unwrap()
    }

    fn machine() -> Inject {
        serde_json::from_str(
            r#"{"user":"root","ssh_key":"/etc/kymo-lab/keys/b2r.key","flags":[
                {"name":"user","path":"/home/ctf/user.txt","owner":"ctf:ctf","mode":"0640"},
                {"name":"root","path":"/root/root.txt"}]}"#,
        )
        .unwrap()
    }

    fn lab(verifier_ip: Option<&str>) -> LabPlacement {
        LabPlacement {
            network: "kymo-lab-1".into(),
            ip: "10.77.0.42".into(),
            bind: "10.77.0.33".into(),
            verifier_ip: verifier_ip.map(str::to_owned),
            route: None,
        }
    }

    fn nested() -> Inject {
        serde_json::from_str(
            r#"{"user":"ctf","ssh_password":"pw","sudo":true,
                "before":["docker start web"],
                "after":["docker cp /srv/flags/user.txt web:/home/ctf/user.txt"],
                "flags":[
                  {"name":"user","path":"/srv/flags/user.txt","remove":true},
                  {"name":"root","command":"docker exec -i web sh -c 'cat > /root/root.txt'"}]}"#,
        )
        .unwrap()
    }

    #[test]
    fn a_machine_can_run_commands_around_its_flags_and_pipe_one_into_a_container() {
        let i = nested();
        assert_eq!(i.check(true, &[]), Ok(()));
        let flags = [
            flag("user", FlagDelivery::Inject),
            flag("root", FlagDelivery::Inject),
        ];
        let plan = plan_flags(&flags, Some(&i), None, true, None).unwrap();
        assert_eq!(plan.before, vec!["docker start web"]);
        assert_eq!(
            plan.after,
            vec!["docker cp /srv/flags/user.txt web:/home/ctf/user.txt"]
        );
        assert_eq!(plan.files.len(), 1);
        assert!(plan.files[0].remove);
        assert_eq!(plan.pipes.len(), 1);
        assert_eq!(
            plan.pipes[0].command,
            "docker exec -i web sh -c 'cat > /root/root.txt'"
        );
        assert!(plan.has_guest_work());
        let guest = plan.guest();
        assert_eq!(guest.secrets(), vec!["KYMO{user}", "KYMO{root}"]);
        // The flag values never show in a debug print.
        assert!(!format!("{guest:?}").contains("KYMO{"), "{guest:?}");
        // Only commands and no flag in the machine: nothing to do inside it.
        let only_held = plan_flags(&[], Some(&i), None, true, None).unwrap();
        assert!(!only_held.has_guest_work());
    }

    #[test]
    fn a_flag_has_a_path_or_a_command_and_the_commands_are_checked() {
        let check =
            |json: &str, vm: bool| serde_json::from_str::<Inject>(json).unwrap().check(vm, &[]);
        let both =
            r#"{"user":"u","ssh_password":"p","flags":[{"name":"a","path":"/f","command":"x"}]}"#;
        assert!(check(both, true).unwrap_err().contains("not both"));
        let neither = r#"{"user":"u","ssh_password":"p","flags":[{"name":"a"}]}"#;
        assert!(
            check(neither, true)
                .unwrap_err()
                .contains("path or a command")
        );
        let owner_on_command =
            r#"{"user":"u","ssh_password":"p","flags":[{"name":"a","command":"x","mode":"0600"}]}"#;
        assert!(
            check(owner_on_command, true)
                .unwrap_err()
                .contains("belong to a path")
        );
        let remove_on_command =
            r#"{"user":"u","ssh_password":"p","flags":[{"name":"a","command":"x","remove":true}]}"#;
        assert!(check(remove_on_command, true).is_err());
        let two_lines =
            r#"{"user":"u","ssh_password":"p","flags":[{"name":"a","command":"x\ny"}]}"#;
        assert!(check(two_lines, true).unwrap_err().contains("one line"));
        let long = format!(
            r#"{{"user":"u","ssh_password":"p","flags":[{{"name":"a","command":"{}"}}]}}"#,
            "x".repeat(501)
        );
        assert!(check(&long, true).is_err());
        let many = format!(
            r#"{{"user":"u","ssh_password":"p","before":[{}],"flags":[{{"name":"a","path":"/f"}}]}}"#,
            ["\"true\""; 9].join(",")
        );
        assert!(check(&many, true).unwrap_err().contains("at most 8"));
        let empty =
            r#"{"user":"u","ssh_password":"p","after":["  "],"flags":[{"name":"a","path":"/f"}]}"#;
        assert!(check(empty, true).is_err());
    }

    #[test]
    fn a_windows_machine_logs_in_with_a_password_or_a_hash_and_uses_drive_paths() {
        let ok = |json: &str| {
            serde_json::from_str::<Inject>(json)
                .unwrap()
                .check(true, &[])
        };
        let flags = r#""flags":[{"name":"root","path":"C:/Users/Administrator/Desktop/root.txt","owner":"Administrator","mode":"0600"}]"#;
        for login in [
            r#""password":"pw""#,
            r#""password_file":"/etc/kymo-lab/keys/ad.pw""#,
            r#""nt_hash":"74e3ad5b3de0d7500114e727d4f073f9""#,
            r#""nt_hash":"aad3b435b51404eeaad3b435b51404ee:74e3ad5b3de0d7500114e727d4f073f9""#,
            r#""nt_hash_file":"/etc/kymo-lab/keys/ad.hash""#,
        ] {
            let json = format!(r#"{{"protocol":"winrm","user":"Administrator",{login},{flags}}}"#);
            assert!(ok(&json).is_ok(), "{json}: {:?}", ok(&json));
        }
        let base = |extra: &str| {
            format!(r#"{{"protocol":"winrm","user":"Administrator",{extra},{flags}}}"#)
        };
        assert!(ok(&base(r#""x":1"#)).is_err(), "no secret at all");
        assert!(
            ok(&base(
                r#""password":"a","nt_hash":"74e3ad5b3de0d7500114e727d4f073f9""#
            ))
            .is_err(),
            "only one secret"
        );
        assert!(ok(&base(r#""nt_hash":"zz""#)).is_err());
        assert!(ok(&base(r#""password":"a","ssh_key":"/k""#)).is_err());
        assert!(ok(&base(r#""password_file":"relative""#)).is_err());
        // An SSH machine takes neither a drive path nor a WinRM secret.
        let ssh = r#"{"user":"u","ssh_password":"p","flags":[{"name":"a","path":"C:/x/y.txt"}]}"#;
        assert!(
            serde_json::from_str::<Inject>(ssh)
                .unwrap()
                .check(true, &[])
                .is_err()
        );
        let mixed =
            r#"{"user":"u","ssh_password":"p","password":"x","flags":[{"name":"a","path":"/x"}]}"#;
        assert!(
            serde_json::from_str::<Inject>(mixed)
                .unwrap()
                .check(true, &[])
                .is_err()
        );
        let tls =
            r#"{"user":"u","ssh_password":"p","https":true,"flags":[{"name":"a","path":"/x"}]}"#;
        assert!(
            serde_json::from_str::<Inject>(tls)
                .unwrap()
                .check(true, &[])
                .is_err()
        );
        let https = format!(
            r#"{{"protocol":"winrm","https":true,"user":"Administrator","password":"a",{flags}}}"#
        );
        assert!(ok(&https).is_ok());
        // A Windows path needs a drive and no parent steps.
        let bad = base(r#""password":"a""#).replace("C:/Users", "/Users");
        assert!(ok(&bad).is_err());
    }

    #[test]
    fn the_port_follows_the_protocol_unless_the_manifest_sets_it() {
        let port = |json: &str| serde_json::from_str::<Inject>(json).unwrap().port();
        assert_eq!(port(r#"{"flags":[]}"#), 22);
        assert_eq!(port(r#"{"protocol":"winrm","flags":[]}"#), 5985);
        assert_eq!(
            port(r#"{"protocol":"winrm","port":15985,"flags":[]}"#),
            15985
        );
        assert_eq!(
            port(r#"{"protocol":"winrm","https":true,"flags":[]}"#),
            5986
        );
    }

    #[test]
    fn commands_paths_and_removal_are_for_machines_only() {
        for json in [
            r#"{"before":["true"],"flags":[{"name":"a","env":"FLAG"}]}"#,
            r#"{"after":["true"],"flags":[{"name":"a","env":"FLAG"}]}"#,
            r#"{"flags":[{"name":"a","env":"FLAG","command":"x"}]}"#,
            r#"{"flags":[{"name":"a","env":"FLAG","remove":true}]}"#,
        ] {
            let inject: Inject = serde_json::from_str(json).unwrap();
            assert!(inject.check(false, &[]).is_err(), "{json}");
        }
        // A machine still cannot use an environment variable.
        let env = r#"{"user":"u","ssh_password":"p","flags":[{"name":"a","env":"FLAG"}]}"#;
        assert!(
            serde_json::from_str::<Inject>(env)
                .unwrap()
                .check(true, &[])
                .is_err()
        );
    }

    #[test]
    fn a_container_flag_with_a_path_becomes_a_file_and_never_a_variable() {
        let inject: Inject = serde_json::from_str(
            r#"{"flags":[{"name":"user","path":"/home/ctf/user.txt","owner":"ctf","mode":"0640"},{"name":"root","path":"/root/root.txt"}]}"#,
        )
        .unwrap();
        let flags = [
            RunFlag {
                name: "user".into(),
                value: "KYMO{u}".into(),
                deliver: FlagDelivery::Inject,
            },
            RunFlag {
                name: "root".into(),
                value: "KYMO{r}".into(),
                deliver: FlagDelivery::Inject,
            },
        ];
        let plan = plan_flags(&flags, Some(&inject), None, false, None).unwrap();
        assert!(plan.env.is_empty());
        assert!(!plan.has_guest_work());
        assert_eq!(plan.container_files.len(), 2);
        assert_eq!(plan.container_files[0].owner.as_deref(), Some("ctf"));
        assert_eq!(plan.container_files[0].mode, "0640");
        assert_eq!(plan.container_files[1].mode, "0600");
        // The values stay out of Debug.
        assert!(!format!("{plan:?}").contains("KYMO{"));
    }

    #[test]
    fn a_container_flag_becomes_an_environment_variable() {
        let plan = plan_flags(
            &[flag("flag", FlagDelivery::Inject)],
            Some(&container()),
            None,
            false,
            None,
        )
        .unwrap();
        assert_eq!(plan.env, vec![("FLAG".to_owned(), "KYMO{flag}".to_owned())]);
        assert!(plan.files.is_empty() && plan.held.is_empty() && !plan.verifier);
    }

    #[test]
    fn a_machine_flag_becomes_a_file_with_the_declared_owner_and_mode() {
        let plan = plan_flags(
            &[
                flag("user", FlagDelivery::Inject),
                flag("root", FlagDelivery::Inject),
            ],
            Some(&machine()),
            None,
            true,
            None,
        )
        .unwrap();
        assert_eq!(plan.files.len(), 2);
        assert_eq!(plan.files[0].path, "/home/ctf/user.txt");
        assert_eq!(plan.files[0].owner.as_deref(), Some("ctf:ctf"));
        assert_eq!(plan.files[0].mode, "0640");
        assert_eq!(plan.files[1].mode, "0600");
        assert!(!format!("{:?}", plan.files[0]).contains("KYMO{user}"));
    }

    #[test]
    fn a_flag_with_no_place_in_the_manifest_is_refused() {
        let err = plan_flags(
            &[flag("typo", FlagDelivery::Inject)],
            Some(&container()),
            None,
            false,
            None,
        )
        .unwrap_err();
        assert!(err.0.contains("typo"));
        assert!(
            plan_flags(
                &[flag("flag", FlagDelivery::Inject)],
                None,
                None,
                false,
                None
            )
            .is_err()
        );
    }

    #[test]
    fn a_held_flag_needs_a_verifier_and_the_two_sides_must_agree_on_it() {
        let block = VerifierBlock {
            definition: "ghost-files".into(),
            port: 8080,
            memory_mb: None,
            cpu_millis: None,
        };
        let held = [flag("flag", FlagDelivery::Hold)];
        // The platform sent an address and the manifest has a verifier: fine.
        let plan = plan_flags(
            &held,
            None,
            Some(&block),
            true,
            Some(&lab(Some("10.77.0.43"))),
        )
        .unwrap();
        assert!(plan.verifier);
        assert_eq!(plan.held.len(), 1);
        // The manifest has a verifier but the platform sent no address, and the other way round.
        assert!(plan_flags(&held, None, Some(&block), true, Some(&lab(None))).is_err());
        assert!(plan_flags(&held, None, None, true, Some(&lab(Some("10.77.0.43")))).is_err());
        // A held flag with no verifier at all.
        assert!(plan_flags(&held, None, None, true, Some(&lab(None))).is_err());
    }

    #[test]
    fn an_ordinary_instance_has_an_empty_plan() {
        let plan = plan_flags(&[], None, None, false, None).unwrap();
        assert_eq!(plan, FlagPlan::default());
    }

    #[test]
    fn inject_blocks_are_checked() {
        assert!(container().check(false, &[]).is_ok());
        assert!(machine().check(true, &[]).is_ok());
        // A machine with an env variable, a container with both or with a bad path, and mixed
        // settings.
        let bad = |json: &str, vm: bool| {
            serde_json::from_str::<Inject>(json)
                .unwrap()
                .check(vm, &["MODE".to_owned()])
        };
        assert!(bad(r#"{"flags":[{"name":"f","path":"/home/ctf/user.txt","owner":"ctf","mode":"0640"}]}"#, false).is_ok());
        assert!(
            bad(
                r#"{"flags":[{"name":"f","path":"/x","env":"FLAG"}]}"#,
                false
            )
            .is_err()
        );
        assert!(bad(r#"{"flags":[{"name":"f","path":"relative"}]}"#, false).is_err());
        assert!(
            bad(
                r#"{"flags":[{"name":"f","path":"/x","owner":"a b"}]}"#,
                false
            )
            .is_err()
        );
        assert!(
            bad(
                r#"{"flags":[{"name":"f","path":"/x","remove":true}]}"#,
                false
            )
            .is_err()
        );
        assert!(
            bad(
                r#"{"flags":[{"name":"f","env":"FLAG","mode":"0640"}]}"#,
                false
            )
            .is_err()
        );
        assert!(bad(r#"{"flags":[{"name":"f"}]}"#, false).is_err());
        assert!(
            bad(
                r#"{"flags":[{"name":"f","env":"FLAG"}],"user":"root"}"#,
                false
            )
            .is_err()
        );
        assert!(bad(r#"{"flags":[{"name":"f","env":"MODE"}]}"#, false).is_err());
        assert!(bad(r#"{"flags":[{"name":"f","env":"lower"}]}"#, false).is_err());
        assert!(bad(r#"{"flags":[]}"#, false).is_err());
        assert!(
            bad(
                r#"{"flags":[{"name":"f","env":"A"},{"name":"f","env":"B"}]}"#,
                false
            )
            .is_err()
        );
        let vm = |flag: &str, extra: &str| {
            let json = format!(r#"{{"user":"root","ssh_password":"x"{extra},"flags":[{flag}]}}"#);
            serde_json::from_str::<Inject>(&json)
                .unwrap()
                .check(true, &[])
        };
        assert!(vm(r#"{"name":"f","path":"/root/f.txt"}"#, "").is_ok());
        assert!(vm(r#"{"name":"f","path":"relative.txt"}"#, "").is_err());
        assert!(vm(r#"{"name":"f","path":"/a/../b"}"#, "").is_err());
        assert!(vm(r#"{"name":"f","path":"/a b"}"#, "").is_err());
        assert!(vm(r#"{"name":"f","path":"/a;rm"}"#, "").is_err());
        assert!(vm(r#"{"name":"f","path":"/a","mode":"9"}"#, "").is_err());
        assert!(vm(r#"{"name":"f","path":"/a","owner":"a b"}"#, "").is_err());
        assert!(vm(r#"{"name":"f","env":"X"}"#, "").is_err());
        // A machine needs a user and a credential.
        let no_cred: Inject =
            serde_json::from_str(r#"{"user":"root","flags":[{"name":"f","path":"/a"}]}"#).unwrap();
        assert!(no_cred.check(true, &[]).is_err());
        let no_user: Inject =
            serde_json::from_str(r#"{"ssh_password":"x","flags":[{"name":"f","path":"/a"}]}"#)
                .unwrap();
        assert!(no_user.check(true, &[]).is_err());
    }

    #[test]
    fn verifier_blocks_are_checked() {
        let ok: VerifierBlock = serde_json::from_str(r#"{"definition":"ghost-files"}"#).unwrap();
        assert_eq!(ok.port, 8080);
        assert!(ok.check().is_ok());
        for bad in [
            r#"{"definition":""}"#,
            r#"{"definition":"../x"}"#,
            r#"{"definition":".hidden"}"#,
            r#"{"definition":"a b"}"#,
            r#"{"definition":"x","port":0}"#,
            r#"{"definition":"x","memory_mb":4}"#,
            r#"{"definition":"x","cpu_millis":10}"#,
        ] {
            let block: VerifierBlock = serde_json::from_str(bad).unwrap();
            assert!(block.check().is_err(), "{bad}");
        }
    }
}
