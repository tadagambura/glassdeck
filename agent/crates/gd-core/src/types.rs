//! Shared types between gd-core and modules (docs/PROTOCOL.md §3).

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

/// How much harm a method can do. Drives confirmation and auditing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Reads state.
    Read,
    /// Changes something harmless and easily undone (volume, play/pause).
    Benign,
    /// Changes something that matters (ends a process, restarts a service). Audited.
    Consequential,
    /// Loses work or availability (shutdown, reboot, delete). Audited and needs a fresh confirmation.
    Destructive,
}

impl Risk {
    pub fn audited(self) -> bool {
        self >= Risk::Consequential
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapStatus {
    Available,
    Degraded,
    NeedsSetup,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Privilege {
    User,
    Helper,
    Admin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Consent {
    None,
    DeckConfirm,
    HostPromptFirstUse,
    HostPromptEachTime,
}

/// One thing this host can (or can't) do, with an honest status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Capability {
    pub id: String,
    pub version: u32,
    pub status: CapStatus,
    #[serde(default)]
    pub requires: Vec<String>,
    pub privilege: Privilege,
    pub consent: Consent,
    #[serde(default)]
    pub operations: Vec<String>,
    #[serde(default)]
    pub limits: Value,
    /// Plain-language reason when not `Available`.
    #[serde(default)]
    pub note: Option<String>,
}

impl Capability {
    /// An available, user-level capability with no consent prompt.
    pub fn available(id: impl Into<String>, version: u32, operations: &[&str]) -> Self {
        Self {
            id: id.into(),
            version,
            status: CapStatus::Available,
            requires: Vec::new(),
            privilege: Privilege::User,
            consent: Consent::None,
            operations: operations.iter().map(|s| s.to_string()).collect(),
            limits: Value::Null,
            note: None,
        }
    }

    pub fn with_status(mut self, status: CapStatus, note: impl Into<String>) -> Self {
        self.status = status;
        self.note = Some(note.into());
        self
    }
}

/// A method a module serves. `name` is unqualified: "set_volume" in module "audio"
/// is called as "audio.set_volume".
#[derive(Debug, Clone, Copy)]
pub struct MethodSpec {
    pub name: &'static str,
    pub scope: &'static str,
    pub risk: Risk,
    /// `$id` of the params schema registered with the [`crate::SchemaStore`].
    pub params_schema: &'static str,
    pub result_schema: &'static str,
}

/// One method as `session.hello` lists it, so a deck knows how careful to be
/// before calling it (e.g. hold to confirm a Destructive one).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MethodInfo {
    /// "module.method", e.g. "power.shutdown".
    pub method: String,
    pub scope: &'static str,
    pub risk: Risk,
}

/// A live stream a module offers, e.g. "telemetry" in module "system" = "system.telemetry".
#[derive(Debug, Clone, Copy)]
pub struct TopicSpec {
    pub name: &'static str,
    pub scope: &'static str,
    pub schema: &'static str,
    pub min_interval_ms: u32,
}

/// A paired device's id: hex SHA-256 of its certificate's SubjectPublicKeyInfo.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct DeviceId(pub String);

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionId(pub u64);

/// A device as the router sees it once TLS has authenticated it.
#[derive(Debug, Clone)]
pub struct Caller {
    pub device: DeviceId,
    pub name: String,
    pub scopes: BTreeSet<String>,
    pub session: SessionId,
}

impl Caller {
    pub fn may(&self, scope: &str) -> bool {
        self.scopes.contains(scope)
    }
}

/// Passed to every module call. Authorisation is already done when a module sees it.
#[derive(Clone)]
pub struct CallCtx {
    pub device: DeviceId,
    pub session: SessionId,
    /// Fires when the deck disconnects or the call times out. Check it in long calls.
    pub cancel: CancellationToken,
    /// One-shot HTTP transfers for bulk data (docs/PROTOCOL.md §2 Bulk). `None` when
    /// the agent runs without a transport (tests): return `unsupported` then.
    pub blobs: Option<Arc<dyn crate::blob::Blobs>>,
}

impl std::fmt::Debug for CallCtx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallCtx")
            .field("device", &self.device)
            .field("session", &self.session)
            .field("blobs", &self.blobs.is_some())
            .finish_non_exhaustive()
    }
}

impl CallCtx {
    /// For module tests: device "test", session 1, a fresh token, no blob store.
    pub fn for_test() -> Self {
        Self { device: DeviceId("test".into()), session: SessionId(1), cancel: CancellationToken::new(), blobs: None }
    }

    /// The same, with a blob store (see [`crate::blob::MemoryBlobs`]).
    pub fn for_test_with_blobs(blobs: Arc<dyn crate::blob::Blobs>) -> Self {
        Self { blobs: Some(blobs), ..Self::for_test() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseReason {
    /// The last session closed (e.g. the deck lost Wi-Fi).
    LastSessionClosed,
    Shutdown,
}

/// What kind of desktop session the agent runs in, detected once at start-up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopFacts {
    /// "gnome", "kde", "sway", "x11-other", "windows", "none"
    pub kind: String,
    pub version: Option<String>,
    /// "wayland", "x11", "windows", "none"
    pub server: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostFacts {
    /// "linux" or "windows"
    pub os: String,
    pub os_version: Option<String>,
    pub hostname: String,
    pub desktop: DesktopFacts,
}

/// What the core hands to modules (docs/PROTOCOL.md §3). The helper client
/// is added here when it lands.
#[derive(Debug, Clone)]
pub struct Host {
    pub facts: HostFacts,
    /// This module's section of the agent config, or `null`.
    pub config: Value,
    /// The desktop session's D-Bus (MPRIS, portals, GNOME). `None` if there is no session bus.
    #[cfg(unix)]
    pub session_bus: Option<zbus::Connection>,
    /// The system D-Bus (logind, systemd, NetworkManager). `None` if unreachable.
    #[cfg(unix)]
    pub system_bus: Option<zbus::Connection>,
}

impl Host {
    /// A host with no buses: for tests and for non-Unix builds.
    pub fn without_buses(facts: HostFacts, config: Value) -> Self {
        Self {
            facts,
            config,
            #[cfg(unix)]
            session_bus: None,
            #[cfg(unix)]
            system_bus: None,
        }
    }

    /// Connects to both buses. A bus that can't be reached is `None`, with a warning logged:
    /// modules that need it must report their capability as unsupported or degraded.
    #[cfg(unix)]
    pub async fn connect(facts: HostFacts, config: Value) -> Self {
        let session_bus = match zbus::Connection::session().await {
            Ok(c) => Some(c),
            Err(e) => {
                tracing::warn!(error = %e, "no session D-Bus");
                None
            }
        };
        let system_bus = match zbus::Connection::system().await {
            Ok(c) => Some(c),
            Err(e) => {
                tracing::warn!(error = %e, "no system D-Bus");
                None
            }
        };
        Self { facts, config, session_bus, system_bus }
    }

    /// The same host with another module's config section.
    pub fn with_config(&self, config: Value) -> Self {
        Self { config, ..self.clone() }
    }
}
