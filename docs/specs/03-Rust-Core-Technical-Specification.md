# Nex Remote — Rust Core Technical Specification

- **Document ID:** NR-RUST-003
- **Version:** 1.0.0
- **Status:** Engineering Draft
- **Product:** Nex Remote
- **Baseline:** Tauri 2 + Rust + Tokio + React + TypeScript + SQLite
- **Related Documents:** NR-ARCH-001, NR-DB-002

## 1. Purpose

เอกสารนี้กำหนดรายละเอียดการออกแบบและพัฒนา Rust Application Core ของ Nex Remote ซึ่งเป็นชั้นประมวลผลหลักของ Desktop Application ทำหน้าที่ควบคุม Domain Logic, Use Cases, SSH/SFTP lifecycle, Session State, Credential Vault integration, Database access, Event delivery และ Platform adapters

เป้าหมายคือให้ Rust Core เป็นแหล่งความจริงของสถานะการเชื่อมต่อและ Session โดย Frontend ทำหน้าที่แสดงผลและส่งคำสั่งผ่าน IPC ที่ผ่านการตรวจสอบแล้วเท่านั้น

## 2. Scope

### In scope
- Rust workspace and crate/module structure
- Application bootstrap and dependency composition
- Tokio runtime and task ownership
- Domain and application service boundaries
- Connection and session state management
- Internal event bus
- Cancellation and graceful shutdown
- Error model and logging
- Database and credential adapter integration
- Tauri command integration
- Testing strategy

### Out of scope
- Detailed SSH wire protocol implementation (NR-SSH-004)
- Detailed SFTP transfer implementation (NR-SSH-004)
- Pixel-level frontend design (NR-UI-005)
- Full IPC catalog and payload definitions (NR-IPC-006)
- Full security threat model (NR-SEC-007)

## 3. Core Design Principles

| ID | Principle | Requirement |
|---|---|---|
| RUST-001 | Rust owns privileged work | Networking, filesystem access, credentials and sessions remain in Rust |
| RUST-002 | Domain independence | Domain types do not depend on Tauri or SQLx |
| RUST-003 | Async by default | I/O-bound operations use async APIs |
| RUST-004 | Bounded resources | Channels, queues, buffers and concurrency have limits |
| RUST-005 | Explicit ownership | Every task and session has an owner and shutdown path |
| RUST-006 | Typed contracts | Use typed inputs, outputs and error codes |
| RUST-007 | Cancellation-aware | Long operations respond to cancellation |
| RUST-008 | No secret leakage | Secrets are redacted and excluded from events/logs |
| RUST-009 | Testable adapters | External dependencies are behind traits |
| RUST-010 | Fail closed | Security or trust failures stop the operation |

## 4. Technology Baseline

| Area | Proposed technology | Notes |
|---|---|---|
| Desktop runtime | Tauri 2 | App shell and IPC |
| Language | Rust stable | Pin toolchain in `rust-toolchain.toml` |
| Async runtime | Tokio | Use Tauri-compatible runtime integration |
| Serialization | Serde | IPC DTO serialization |
| Validation | `validator` or explicit domain constructors | Validate at boundary |
| Database | SQLx + SQLite | See NR-DB-002 |
| IDs | UUID v4 | Opaque identifiers |
| Errors | `thiserror` | Typed internal errors |
| Logging | `tracing` | Structured, redacted logs |
| Secret storage | OS-specific adapter | No plaintext fallback |
| SSH | `russh` candidate | Must pass compatibility and security PoC |
| PTY | `portable-pty` candidate | Must pass OS-specific PoC |
| Terminal UI transport | Tauri channels/events | Dedicated streaming path |
| Tests | `tokio::test`, `proptest`, integration tests | Include deterministic fakes |

Exact crate versions must be selected and locked during implementation. Review license, maintenance status, security advisories, platform support and Tauri compatibility before adopting SSH/PTY dependencies.

## 5. Rust Project Structure

Recommended initial layout:

```text
src-tauri/
├── Cargo.toml
├── Cargo.lock
├── build.rs
├── tauri.conf.json
├── capabilities/
│   └── default.json
├── migrations/
│   ├── 0001_initial_schema.sql
│   └── ...
└── src/
    ├── main.rs
    ├── lib.rs
    ├── app/
    │   ├── mod.rs
    │   ├── bootstrap.rs
    │   ├── state.rs
    │   └── shutdown.rs
    ├── domain/
    │   ├── mod.rs
    │   ├── server/
    │   ├── connection/
    │   ├── session/
    │   ├── workspace/
    │   └── transfer/
    ├── application/
    │   ├── mod.rs
    │   ├── ports/
    │   └── use_cases/
    ├── infrastructure/
    │   ├── mod.rs
    │   ├── database/
    │   ├── ssh/
    │   ├── sftp/
    │   ├── credential_vault/
    │   ├── platform/
    │   └── logging/
    ├── ipc/
    │   ├── mod.rs
    │   ├── commands/
    │   └── dto/
    ├── events/
    └── error/
```

Keep the initial product as one deployable Rust application. Split into separate crates only when compilation time, dependency isolation, reuse or ownership boundaries justify it.

## 6. Dependency Direction

```mermaid
flowchart TB
  IPC[Tauri IPC Layer]
  APP[Application Use Cases]
  DOMAIN[Domain Model]
  PORTS[Application Ports / Traits]
  INFRA[Infrastructure Adapters]
  IPC --> APP
  APP --> DOMAIN
  APP --> PORTS
  INFRA -.implements.-> PORTS
  INFRA --> DOMAIN
```

Rules:
- `domain` must not import `tauri`, `sqlx`, `tokio` or platform APIs.
- `application` may depend on domain and port traits.
- `infrastructure` implements ports.
- `ipc` converts untrusted DTOs into validated use-case inputs.
- UI-specific formatting belongs in the frontend.
- Do not expose infrastructure structs directly over IPC.

## 7. Application Bootstrap

Bootstrap must construct dependencies once and inject them into the application state.

Startup sequence:

```mermaid
sequenceDiagram
  participant Main
  participant Bootstrap
  participant DB as Database
  participant Vault as Credential Vault
  participant Core as Application Core
  participant UI as Tauri UI
  Main->>Bootstrap: initialize()
  Bootstrap->>DB: open + migrate
  DB-->>Bootstrap: pool
  Bootstrap->>Vault: initialize adapter
  Vault-->>Bootstrap: vault status
  Bootstrap->>Core: compose services
  Core-->>Bootstrap: AppState
  Bootstrap-->>UI: manage state + register commands
  UI->>Core: invoke use cases
```

Bootstrap requirements:
1. Resolve the OS application data directory.
2. Initialize structured logging with redaction.
3. Open SQLite and apply migrations.
4. Initialize platform adapters.
5. Initialize credential vault adapter and report availability.
6. Construct repositories and application services.
7. Initialize managers and bounded channels.
8. Register Tauri state and commands.
9. Restore workspace metadata only; do not reconnect servers automatically without an explicit user policy.

If the vault is unavailable, non-secret local functions may remain usable. Credential-dependent actions must fail safely and explain the issue.

## 8. Application State

Tauri-managed state should contain shared service handles, not mutable UI state.

Illustrative composition:

```rust
use std::sync::Arc;

pub struct AppState {
    pub servers: Arc<ServerService>,
    pub connections: Arc<ConnectionManager>,
    pub sessions: Arc<SessionManager>,
    pub workspaces: Arc<WorkspaceService>,
    pub transfers: Arc<TransferManager>,
    pub shutdown: ShutdownCoordinator,
}
```

Guidelines:
- Prefer `Arc<T>` for shared service ownership.
- Use `tokio::sync::Mutex` only where asynchronous mutual exclusion is needed.
- Use `std::sync::Mutex` only for short, non-awaiting critical sections.
- Never hold a lock across `.await` unless the lock design explicitly supports it and contention is bounded.
- Avoid one global mutex around all application state.
- Use per-session or per-connection state isolation.

## 9. Tokio Runtime and Task Model

### 9.1 Runtime ownership

Tauri owns the desktop runtime integration. Do not create a second global Tokio runtime unless a documented integration constraint requires it. Use the runtime facilities supported by the selected Tauri version.

### 9.2 Task categories

| Task class | Examples | Lifecycle |
|---|---|---|
| Request task | Create server, connect, list files | Ends with request |
| Session task | SSH read/write loop | Ends when session closes |
| Transfer task | Upload/download | Ends on completion/cancel/failure |
| Background task | Health checks, cleanup | Owned by manager |
| Maintenance task | History pruning, checkpoint | Scheduled and cancellable |

Every spawned task must have:
- an owner or task registry entry
- a cancellation mechanism
- a bounded communication path
- an error reporting path
- a deterministic cleanup path

Do not detach long-lived tasks without tracking their JoinHandle or equivalent lifecycle.

### 9.3 Bounded concurrency

Use semaphores or manager-level admission control for:
- simultaneous SSH connection attempts
- active terminal sessions
- concurrent SFTP transfers
- monitoring polls
- expensive filesystem operations

Initial configurable defaults (to be benchmarked):
- 4 concurrent connection handshakes
- 4 concurrent transfers
- 10 active SSH sessions per application
- 2 monitoring polls per server group

These are provisional guardrails, not hard product limits. Provide clear resource-limit errors and tune after load testing.

## 10. Domain Identifiers and Types

Use newtypes to avoid accidentally mixing IDs.

```rust
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServerId(pub uuid::Uuid);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConnectionId(pub uuid::Uuid);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionId(pub uuid::Uuid);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TransferId(pub uuid::Uuid);
```

Domain types should validate invariants at construction time.

```rust
pub struct ServerAddress {
    hostname: String,
    port: u16,
}

impl ServerAddress {
    pub fn new(hostname: String, port: u16) -> Result<Self, DomainError> {
        let hostname = hostname.trim().to_string();
        if hostname.is_empty() {
            return Err(DomainError::InvalidHostname);
        }
        Ok(Self { hostname, port })
    }
}
```

Avoid using plain strings for every domain identifier and state where accidental interchange could cause bugs.

## 11. Connection Manager

### 11.1 Responsibilities
- Establish and close SSH transports.
- Coordinate host-key verification and authentication.
- Track connection state.
- Enforce connection limits.
- Reuse transports only when security context matches.
- Notify session manager when a transport becomes unavailable.
- Cancel in-flight handshakes during shutdown.

### 11.2 State model

```rust
pub enum ConnectionState {
    Disconnected,
    Resolving,
    Connecting,
    VerifyingHost,
    Authenticating,
    Ready,
    Reconnecting,
    Closing,
    Closed,
    Failed { code: String },
}
```

Transitions must be validated centrally. Invalid transitions should return a domain error and be logged without secrets.

### 11.3 Manager contract

```rust
#[async_trait::async_trait]
pub trait ConnectionService: Send + Sync {
    async fn connect(&self, server_id: ServerId) -> Result<ConnectionId, AppError>;
    async fn disconnect(&self, id: ConnectionId) -> Result<(), AppError>;
    async fn state(&self, id: ConnectionId) -> Result<ConnectionState, AppError>;
}
```

The concrete manager may use an internal map keyed by `ConnectionId`. Protect map access briefly; do not hold the map lock while performing network I/O.

### 11.4 Connection reuse key

A reuse key should include, at minimum:
- canonical host and port
- remote username
- verified host key identity
- authentication identity/context
- proxy/jump route, if enabled
- relevant transport security options

Never reuse a connection merely because hostname and port match.

## 12. Session Manager

A Session represents one user-visible activity or protocol channel.

Session types:
- `Terminal`
- `Sftp`
- `Monitoring` (v1.x)
- `LocalTerminal` (if included in MVP)

Example:

```rust
pub enum SessionKind {
    Terminal,
    Sftp,
    Monitoring,
    LocalTerminal,
}

pub enum SessionState {
    Creating,
    Active,
    Closing,
    Closed,
    Failed { code: String },
}
```

Requirements:
- Each session has a unique `SessionId`.
- Session is associated with a server profile and, when remote, a connection.
- Closing a session closes its channel and releases buffers.
- Closing a connection closes or marks dependent sessions failed.
- UI tab closure must request session closure; it must not simply discard the frontend reference.
- Session state transitions are authoritative in Rust.

## 13. Cancellation Model

Use cancellation tokens or equivalent structured cancellation.

```rust
pub struct ManagedTask {
    pub task_id: uuid::Uuid,
    pub cancel: tokio_util::sync::CancellationToken,
}
```

Rules:
- User cancellation must be idempotent.
- Cancellation must propagate to child tasks.
- A cancelled operation must not later report success.
- Cleanup should run even after cancellation.
- Cancellation should not be treated as an unexpected application error.
- Do not abort tasks as the normal shutdown path if graceful cancellation is possible.

For transfers, preserve accurate partial progress and mark the final status as `cancelled` only after the worker has stopped.

## 14. Internal Event Bus

Use typed internal events for state changes. Events are notifications, not the source of truth.

```rust
#[derive(Debug, Clone)]
pub enum AppEvent {
    ConnectionStateChanged {
        connection_id: ConnectionId,
        state: ConnectionState,
    },
    SessionCreated {
        session_id: SessionId,
        kind: SessionKind,
    },
    SessionClosed {
        session_id: SessionId,
    },
    TransferProgress {
        transfer_id: TransferId,
        transferred_bytes: u64,
        total_bytes: Option<u64>,
    },
}
```

Requirements:
- Use bounded channels.
- Define behavior when a subscriber is slow or disconnected.
- Coalesce high-frequency progress events.
- Do not emit credentials, private key data or sensitive command output.
- Terminal byte streams must use a dedicated streaming channel, not the general event bus.
- Frontend should be able to query current state after missing an event.

## 15. Tauri IPC Boundary

Tauri commands should be thin adapters:
1. Deserialize request DTO.
2. Validate syntactic constraints.
3. Convert to domain input.
4. Invoke application service.
5. Map result to safe response DTO.

Illustrative command:

```rust
#[tauri::command]
pub async fn server_get(
    state: tauri::State<'_, AppState>,
    server_id: String,
) -> Result<ServerProfileDto, IpcError> {
    let id = ServerId::parse(&server_id)?;
    let profile = state.servers.get(id).await?;
    Ok(ServerProfileDto::from(profile))
}
```

Do not create generic commands such as `execute_shell(command: String)` or unrestricted filesystem commands. Expose narrow, purpose-specific operations.

The complete command list, schemas and streaming contracts are defined in NR-IPC-006.

## 16. Database Integration

- Repositories are infrastructure adapters.
- Application services depend on repository traits where useful for tests.
- SQLx types must not leak into domain entities.
- Map SQL errors to stable application error codes.
- Use transactions for related database writes.
- Keep transactions short and never await network I/O inside a DB transaction.
- Do not store secret values; persist only opaque vault references.

## 17. Credential Vault Integration

Define a port:

```rust
#[async_trait::async_trait]
pub trait CredentialStore: Send + Sync {
    async fn put(&self, reference: &str, secret: &[u8]) -> Result<(), VaultError>;
    async fn get(&self, reference: &str) -> Result<Option<SecretBytes>, VaultError>;
    async fn delete(&self, reference: &str) -> Result<(), VaultError>;
}
```

`SecretBytes` should minimize accidental formatting/debug output and clear memory on drop where practical. Memory zeroization is best-effort and does not guarantee elimination of all copies.

Rules:
- Never implement `Debug` that prints secret bytes.
- Avoid cloning secret buffers.
- Do not include secret values in errors.
- Do not silently fall back to plaintext files or SQLite.
- Distinguish vault unavailable, item missing and access denied.

## 18. Error Model

Use typed internal errors and stable external codes.

```rust
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("validation failed")]
    Validation(#[from] ValidationError),

    #[error("resource not found")]
    NotFound,

    #[error("operation cancelled")]
    Cancelled,

    #[error("database operation failed")]
    Database(#[from] DatabaseError),

    #[error("credential vault operation failed")]
    Vault(#[from] VaultError),

    #[error("connection operation failed")]
    Connection(#[from] ConnectionError),

    #[error("internal operation failed")]
    Internal,
}
```

External errors should contain:
- stable code
- safe user-facing message
- retryability classification where appropriate
- optional correlation/request ID

Do not expose raw library error strings directly to the UI. Preserve detailed causes only in redacted diagnostic logs.

## 19. Logging and Diagnostics

Use `tracing` with structured fields.

Recommended fields:
- timestamp
- level
- module
- operation
- request_id
- connection_id/session_id where safe
- stable error code
- elapsed_ms

Never log:
- password or passphrase
- private key bytes
- authentication challenge/response
- terminal input/output by default
- environment variables or arbitrary command output
- secret-bearing URLs or connection strings

Provide user-controlled diagnostic export with review/redaction before saving. Avoid collecting telemetry by default in the local-first MVP.

## 20. Graceful Shutdown

Shutdown coordinator responsibilities:
1. Stop accepting new connection/session/transfer requests.
2. Signal cancellation to background workers.
3. Close terminal and SFTP channels.
4. Close SSH transports.
5. Persist final transfer/history state.
6. Flush logs and database work.
7. Close database pool.
8. Allow Tauri process to exit.

Set a bounded shutdown deadline. If a remote server is unresponsive, local resources must still be released after the deadline and the user should receive a clear indication that remote work may have been interrupted.

## 21. Configuration

Use typed configuration with safe defaults.

```rust
#[derive(Debug, Clone, serde::Deserialize)]
pub struct CoreConfig {
    pub max_connections: usize,
    pub max_transfers: usize,
    pub max_sessions: usize,
    pub shutdown_timeout_ms: u64,
    pub terminal_buffer_limit_bytes: usize,
}
```

Configuration sources, in precedence order:
1. Built-in safe defaults
2. User settings stored in SQLite
3. Explicit runtime overrides for tests or diagnostics

Do not load arbitrary executable configuration or secrets from untrusted project directories.

## 22. Testing Strategy

### Unit tests
- Domain validation
- State transition rules
- Connection reuse key equality
- Error mapping
- Retention and configuration logic

### Adapter tests
- SQLite repository behavior
- Migration upgrades
- Credential vault behavior using fakes
- Platform adapter contract tests

### Async/concurrency tests
- Cancellation during connection
- Cancellation during transfer
- Concurrent session creation
- Slow event subscriber
- Shutdown with active sessions
- Connection loss while sessions are active

### Property tests
- Invalid port and timeout ranges
- State transition invariants
- Group hierarchy cycle prevention
- Path normalization edge cases

### Integration tests
- Tauri command authorization and validation
- SSH test server with known host keys
- Host key changed/unknown scenarios
- Cross-platform credential adapter tests

### Test doubles

All external dependencies should be replaceable with deterministic fakes. Do not make unit tests depend on public SSH hosts or real user credentials.

## 23. Performance Requirements

Initial engineering targets; validate with release builds on representative devices.

| Metric | Target |
|---|---:|
| Core service call overhead (local, excluding I/O) | < 5 ms typical |
| Event delivery under normal load | < 100 ms |
| UI responsiveness during SSH operations | No blocking |
| Terminal output queue | Bounded |
| Memory per idle session | Measure and establish baseline |
| Shutdown | Bounded by configured deadline |

Benchmark:
- 1, 5 and 10 concurrent terminal sessions
- burst terminal output
- multiple simultaneous SFTP transfers
- repeated connect/disconnect
- long-running idle sessions
- shutdown under load

## 24. Implementation Phases

### Phase A — Foundation
- [ ] Pin Rust toolchain
- [ ] Establish module structure
- [ ] Add typed IDs and error model
- [ ] Add tracing with redaction
- [ ] Add configuration and bootstrap
- [ ] Add shutdown coordinator

### Phase B — Persistence and adapters
- [ ] Integrate SQLx pool and migrations
- [ ] Implement repository ports
- [ ] Implement OS credential adapter interface
- [ ] Add platform adapter interfaces

### Phase C — Core lifecycle
- [ ] Implement ServerService
- [ ] Implement ConnectionManager state machine
- [ ] Implement SessionManager
- [ ] Implement bounded event bus
- [ ] Implement cancellation/task registry

### Phase D — Tauri integration
- [ ] Register managed AppState
- [ ] Implement narrow IPC commands
- [ ] Add DTO validation and mapping
- [ ] Add integration tests

### Phase E — Hardening
- [ ] Concurrency and cancellation tests
- [ ] Shutdown tests
- [ ] Memory and performance benchmarks
- [ ] Cross-platform CI
- [ ] Security review of dependencies and logging

## 25. Acceptance Criteria

| ID | Criterion | Expected result |
|---|---|---|
| RUST-AC-001 | Bootstrap | Core services initialize in deterministic order |
| RUST-AC-002 | Dependency boundaries | Domain does not depend on Tauri/SQLx |
| RUST-AC-003 | Task ownership | Every long-running task is tracked |
| RUST-AC-004 | Cancellation | Long-running operations stop and clean up |
| RUST-AC-005 | Connection state | Invalid transitions are rejected |
| RUST-AC-006 | Session state | Rust is authoritative |
| RUST-AC-007 | Event bus | Bounded and resilient to slow consumers |
| RUST-AC-008 | Error mapping | Stable safe error codes reach frontend |
| RUST-AC-009 | Secret handling | No secret in logs/events/DTOs |
| RUST-AC-010 | Shutdown | Sessions and resources close within deadline |
| RUST-AC-011 | Database | Repositories use SQLx without leaking SQLx types |
| RUST-AC-012 | Vault | No plaintext fallback |
| RUST-AC-013 | Tests | Core lifecycle and failure paths covered |
| RUST-AC-014 | Cross-platform | Core compiles and tests on all target OSes |

## 26. Open Engineering Decisions

Resolve during implementation spikes:
1. Final SSH crate selection after protocol, host-key, agent, key-format and license evaluation.
2. Tauri-compatible Tokio runtime integration details for the selected Tauri release.
3. Linux secret-store behavior when Secret Service is absent.
4. Terminal output transport choice and backpressure behavior.
5. Whether local terminal is MVP or deferred.
6. Exact concurrency defaults after memory and throughput benchmarks.
7. Whether app state uses a single manager actor or per-manager locks for each subsystem.
