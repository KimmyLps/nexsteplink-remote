# Nex Remote — System Architecture Specification

- **Document ID:** NR-ARCH-001
- **Version:** 1.0.0
- **Status:** Engineering Draft
- **Product:** Nex Remote
- **Platforms:** Windows, macOS, Linux
- **Baseline:** Tauri 2 + Rust + React + TypeScript + SQLite

## 1. Purpose

กำหนดสถาปัตยกรรมระบบระดับ Engineering สำหรับ Nex Remote ซึ่งเป็นโปรแกรมจัดการ Server และ Remote Workspace ที่เน้น Lightweight, Secure, Simple, Fast, Cross-platform และ Extensible

Product positioning: **One Workspace. All Your Servers.**

MVP ต้องทำงานแบบ Local-first โดยไม่ต้องพึ่ง NexStepLink Cloud หรือ Central Backend

## 2. Scope

### MVP
- Server Manager
- SSH Terminal
- SFTP
- Credential Vault integration
- Workspace and tabs
- Quick Tools / Command Snippets

### v1.x
- Agentless Monitoring
- SSH Tunneling
- Jump Host
- VPN inside the app (WireGuard, OpenVPN, FortiGate)
- RDP / VNC
- Log Viewer

### v2.x
- Team Management
- Plugin Marketplace
- AI Assistant
- Infrastructure Dashboard
- Cloud Workspace Sync

## 3. Architecture Principles

| ID | Principle | Requirement |
|---|---|---|
| AP-001 | Local-first | Core workflows work without cloud services |
| AP-002 | Secure by default | Verify host keys and protect credentials |
| AP-003 | Modular monolith | Clear module boundaries within one desktop app |
| AP-004 | Native core | Rust owns networking, sessions and privileged operations |
| AP-005 | UI separation | React owns presentation, not SSH transport state |
| AP-006 | Async I/O | Network and file operations must not block UI |
| AP-007 | Cross-platform | Platform-specific behavior isolated behind adapters |
| AP-008 | Explicit lifecycle | Every session and transfer has a defined lifecycle |
| AP-009 | Bounded resources | Terminal buffers, queues and concurrent transfers are limited |
| AP-010 | Stable contracts | Frontend communicates through versioned typed IPC contracts |
| AP-011 | Observable | Structured logs and stable error codes; never log secrets |
| AP-012 | Extensible | Future features must not bypass security boundaries |

## 4. System Context

```mermaid
flowchart LR
  User --> UI[React WebView]
  UI --> IPC[Tauri IPC]
  IPC --> Core[Rust Application Core]
  Core --> SSH[SSH / SFTP Engine]
  Core --> DB[(SQLite)]
  Core --> Vault[OS Credential Vault]
  SSH --> Remote[Remote Servers]
  Core --> FS[Local File System]
```

Trust boundaries:
1. React WebView is an untrusted presentation boundary.
2. Tauri IPC is the validated command boundary.
3. Rust Core owns privileged operations.
4. Remote servers are untrusted until host identity is verified.
5. SQLite stores metadata, never raw credentials.
6. OS Credential Vault stores secrets.

## 5. High-level Architecture

Use a **Modular Monolith** with Hexagonal Architecture and internal event-driven communication.

```mermaid
flowchart TB
  subgraph Presentation
    React[React + TypeScript]
    Zustand[Zustand UI State]
    Xterm[xterm.js]
  end
  subgraph Application
    Commands[Tauri Commands / IPC]
    UseCases[Application Use Cases]
    Events[Internal Event Bus]
  end
  subgraph Domain
    Server[Server Profiles]
    Connection[Connection Domain]
    Session[Session Domain]
    Workspace[Workspace Domain]
    Transfer[Transfer Domain]
  end
  subgraph Infrastructure
    SSH[SSH Adapter]
    SFTP[SFTP Adapter]
    DB[(SQLite / SQLx)]
    Vault[OS Credential Adapter]
    Platform[Platform Adapters]
  end
  React --> Commands
  Xterm --> Commands
  Commands --> UseCases
  UseCases --> Domain
  UseCases --> Events
  Domain --> SSH
  Domain --> SFTP
  UseCases --> DB
  UseCases --> Vault
  UseCases --> Platform
```

### Layers

- **Presentation:** React components, views, UI state and terminal rendering.
- **Application:** use cases, orchestration, validation and IPC handlers.
- **Domain:** entities, value objects, policies and domain errors.
- **Infrastructure:** SSH/SFTP libraries, SQLite, OS vault and platform APIs.

Dependency direction must point inward. Domain code must not depend on Tauri, SQLite or React.

## 6. Runtime Architecture

Main runtime responsibilities:

| Runtime | Responsibility |
|---|---|
| Tauri main process | Application lifecycle, window and IPC host |
| React WebView | UI rendering and user interaction |
| Tokio runtime | Async networking, SSH, SFTP and background tasks |
| Rust Application Core | Domain and use-case orchestration |
| SQLx pool | SQLite access |
| Platform adapters | Credential vault, PTY and OS-specific integration |

Rules:
- Do not block the UI thread with network, filesystem or database work.
- Do not create an unbounded Tokio task per output chunk.
- Use bounded channels for terminal output and event delivery.
- Cancellation must propagate to the underlying operation.
- Rust is the source of truth for active connection and session state.

## 7. Module Architecture

| Module ID | Module | Responsibility |
|---|---|---|
| MOD-001 | app | Startup, shutdown and application composition |
| MOD-002 | ipc | Tauri commands, DTOs and validation |
| MOD-003 | server_manager | Server profiles, groups and tags |
| MOD-004 | connection_manager | Connection lifecycle and reuse policy |
| MOD-005 | session_manager | Terminal and SFTP session lifecycle |
| MOD-006 | ssh | SSH transport and authentication |
| MOD-007 | terminal | PTY channel and terminal data stream |
| MOD-008 | sftp | Remote file operations and transfers |
| MOD-009 | credential_vault | OS secret storage adapter |
| MOD-010 | workspace | Workspace, tabs and layout metadata |
| MOD-011 | quick_tools | Snippets and utilities |
| MOD-012 | monitoring | Agentless metrics collection (v1.x) |
| MOD-013 | database | SQLx pool, migrations and repositories |
| MOD-014 | event_bus | Typed internal events |
| MOD-015 | platform | OS-specific abstractions |

Suggested source layout:

```text
src-tauri/src/
  app/
  application/
    use_cases/
  domain/
    server/
    connection/
    session/
    workspace/
    transfer/
  infrastructure/
    ssh/
    sftp/
    database/
    credential_vault/
    platform/
  ipc/
  events/
  error/
```

## 8. Connection and Session Architecture

Keep these concepts separate:

- **Server Profile:** persistent connection configuration.
- **Connection:** authenticated SSH transport to a remote host.
- **Session:** a channel or activity running over a connection, such as terminal or SFTP.

```mermaid
flowchart TB
  Profile[Server Profile]
  Manager[Connection Manager]
  Transport[SSH Transport]
  Terminal[Terminal Channel]
  SFTP[SFTP Channel]
  Monitor[Monitoring Channel]
  Profile --> Manager --> Transport
  Transport --> Terminal
  Transport --> SFTP
  Transport --> Monitor
```

A connection may be reused only when host identity, user identity, authentication context and security policy match. Do not reuse a transport across different trust or credential contexts.

Lifecycle:
`Disconnected → Resolving → Connecting → VerifyingHost → Authenticating → Ready → Closing → Closed`

Failure states must preserve a stable error code and must not silently bypass host verification.

Illustrative contract:

```rust
#[async_trait::async_trait]
pub trait ConnectionManager: Send + Sync {
    async fn connect(&self, profile_id: &str) -> Result<ConnectionId, AppError>;
    async fn disconnect(&self, connection_id: &str) -> Result<(), AppError>;
    async fn get_state(&self, connection_id: &str) -> Result<ConnectionState, AppError>;
}
```

### VPN inside the app (v1.x)

- A VPN exists only inside the app. It has no network card, driver or route on the computer, and needs no administrator.
- Each protocol is a `Dialer` in `infrastructure/vpn` that turns a sign-in into a `Carrier` of IP packets. A small TCP/IP stack (smoltcp) in front of it gives ordinary TCP streams.
- SSH, tunnels, jump servers and Rancher take their first connection from that stack when they use a VPN. Every VPN has a stack of its own, so the same private address behind two of them is two machines.
- A server whose VPN is gone or can't be used refuses to connect. It is never tried directly instead.
- Turning a VPN off ends everything open through it. After a drop the app connects again, and what was open goes on when the gateway gives the same address.

## 9. Terminal Architecture

- Use xterm.js for terminal rendering.
- Use an SSH PTY channel for remote terminals.
- Use a native PTY adapter for local terminal support if included.
- Rust owns the SSH channel and stream lifecycle.
- Frontend sends user input and receives bounded output chunks.
- Handle resize events explicitly.
- Support cancellation and cleanup when tabs close.
- A server can be set to keep its work. Its terminals then run in a tmux of the app's own on that server, over an exec channel in tmux's control mode, and the app attaches again after a drop. Nothing is installed on the server.
- A shell in a pod uses the WebSocket of the Kubernetes API behind Rancher, and is a terminal like any other to the rest of the app.

Data flow:

```mermaid
sequenceDiagram
  participant UI as xterm.js
  participant IPC as Tauri IPC
  participant Core as Rust Core
  participant SSH as SSH PTY
  UI->>IPC: terminal_create(session config)
  IPC->>Core: validate and create
  Core->>SSH: open PTY channel
  SSH-->>Core: channel ready
  Core-->>UI: session_id
  UI->>IPC: terminal_write(session_id, bytes)
  IPC->>Core: bounded input
  Core->>SSH: write bytes
  SSH-->>Core: output bytes
  Core-->>UI: terminal output stream
```

Terminal data is binary/byte-oriented. Do not assume arbitrary chunks are valid UTF-8. Use a dedicated streaming transport rather than placing large output in ordinary application events.

## 10. SFTP Architecture

SFTP operations should be expressed as typed use cases:
- list directory
- stat file
- create directory
- rename
- delete
- upload
- download
- cancel transfer

Transfer manager requirements:
- Streaming I/O; do not load entire files into memory.
- Bounded concurrent transfers.
- Progress reporting with throttling.
- Explicit cancellation.
- Conflict handling and overwrite confirmation.
- Retry only when operation semantics permit it.
- Resume only when server and transfer implementation can validate offsets safely.
- Validate local paths and remote paths.
- Prevent path traversal and unsafe path normalization.
- Report partial transfer state accurately.

## 11. Monitoring Architecture (v1.x)

Agentless SSH-based, read-only collection is the initial direction.

Potential metrics:
- CPU utilization
- Memory
- Disk usage
- Load average
- Uptime
- Network counters

Requirements:
- Monitoring must be opt-in per server.
- Use bounded polling intervals and concurrency.
- Do not execute privileged commands by default.
- Parse output defensively because remote OS tools differ.
- Clearly report unsupported metrics rather than fabricating values.

## 12. State Ownership

| State | Source of truth |
|---|---|
| Active SSH connections | Rust Connection Manager |
| Active sessions | Rust Session Manager |
| Persistent server profiles | SQLite |
| Workspace layout | SQLite |
| Credentials | OS Credential Vault |
| UI selection and transient dialogs | Zustand |
| Terminal rendering buffer | xterm.js, bounded |
| Transfer execution | Rust Transfer Manager |

Do not persist active session objects as if they could survive process restart. Restore workspace tabs as disconnected placeholders.

## 13. Event Architecture

Use typed events with a common envelope:

```typescript
type AppEvent<T> = {
  eventId: string;
  eventType: string;
  occurredAt: number;
  payload: T;
};
```

Example event categories:
- `connection.state_changed`
- `session.created`
- `session.closed`
- `transfer.progress`
- `transfer.completed`
- `monitoring.metrics_received`

Never include credentials, private key material or secret-bearing command output in event payloads. Terminal output uses a dedicated streaming channel.

## 14. Error Handling

Use stable error codes independent of library-specific error text.

| Code | Meaning | Retry |
|---|---|---|
| `SSH_DNS_FAILED` | Hostname resolution failed | Maybe |
| `SSH_TIMEOUT` | Connection timed out | Yes |
| `SSH_HOST_KEY_UNKNOWN` | Host key not trusted | No automatic retry |
| `SSH_HOST_KEY_CHANGED` | Host identity changed | No |
| `SSH_AUTH_FAILED` | Authentication failed | Only after user action |
| `SFTP_PERMISSION_DENIED` | Remote permission denied | No |
| `DB_BUSY` | Database temporarily locked | Bounded retry |
| `VAULT_ACCESS_DENIED` | OS vault access denied | User action |

Do not expose raw secrets or sensitive local paths in user-facing errors.

## 15. Cross-platform Adapters

Define interfaces rather than scattering OS-specific branches:

```rust
#[async_trait::async_trait]
pub trait CredentialStore: Send + Sync {
    async fn store(&self, key: &str, secret: &[u8]) -> Result<(), AppError>;
    async fn retrieve(&self, key: &str) -> Result<Option<Vec<u8>>, AppError>;
    async fn delete(&self, key: &str) -> Result<(), AppError>;
}
```

Platform implementations:
- Windows: Windows Credential Manager / supported secure credential API.
- macOS: Keychain.
- Linux: Secret Service where available; clearly communicate when unavailable.

Fail closed if a required security operation cannot be completed. Do not silently fall back to plaintext storage.

## 16. Security Integration

| ID | Control |
|---|---|
| SEC-001 | Strict Tauri capability allowlist |
| SEC-002 | Validate all IPC inputs in Rust |
| SEC-003 | Verify SSH host keys |
| SEC-004 | Store secrets only in OS vault |
| SEC-005 | No arbitrary shell execution IPC |
| SEC-006 | Validate local and remote paths |
| SEC-007 | Bound queues, buffers and concurrency |
| SEC-008 | Redact sensitive data from logs |
| SEC-009 | Restrict filesystem access |
| SEC-010 | Fail closed on trust failures |

## 17. Application Lifecycle

Startup:
1. Initialize logging with redaction.
2. Resolve application data directory.
3. Open SQLite and apply migrations.
4. Initialize OS credential adapter.
5. Build application services.
6. Restore workspace metadata.
7. Render UI.

Shutdown:
1. Stop accepting new operations.
2. Cancel or close active sessions.
3. Stop monitoring and transfer workers safely.
4. Flush persistent metadata.
5. Close database pool.
6. Exit.

On crash recovery, never assume a remote session remains valid. Reopen tabs as disconnected and require a fresh connection.

## 18. Architecture Decision Records

| ADR | Decision | Status |
|---|---|---|
| ADR-001 | Tauri 2 desktop shell | Accepted |
| ADR-002 | Rust owns networking and sessions | Accepted |
| ADR-003 | React + TypeScript frontend | Accepted |
| ADR-004 | Modular Monolith | Accepted |
| ADR-005 | SQLite local database | Accepted |
| ADR-006 | OS Credential Vault | Accepted |
| ADR-007 | xterm.js terminal UI | Accepted |
| ADR-008 | `russh` as SSH candidate | Proposed; PoC and license review required |
| ADR-009 | `portable-pty` as PTY candidate | Proposed; cross-platform PoC required |
| ADR-010 | Agentless SSH monitoring | Accepted for v1.x |
| ADR-011 | Plugin sandbox | Deferred to v2.x |

## 19. Provisional Non-functional Targets

These are engineering targets, not guarantees; benchmark on representative hardware and all target OSes.

| Metric | Initial target |
|---|---:|
| Cold start | ≤ 2.5 s |
| Idle RAM | ≤ 120 MB |
| Idle CPU | ≤ 1% |
| UI interaction | ≤ 100 ms |
| Terminal local processing latency | ≤ 50 ms |
| Initial package | ≤ 40 MB |

The system webview takes most of the memory. To keep the app's own share small:

- Pages, dialogs and the terminal are loaded when they are first opened.
- A closed terminal gives back its screen, scrollback and timers.
- On Windows the webview is asked to use less memory while the window is minimised, or has been in the background for a minute.

## 20. Acceptance Criteria

- [ ] Core MVP workflows work offline.
- [ ] No secret is stored in SQLite or logs.
- [ ] Host key verification is mandatory before authentication.
- [ ] Rust owns active connection/session lifecycle.
- [ ] Frontend cannot invoke arbitrary shell commands through a generic IPC endpoint.
- [ ] Terminal and transfer streams are bounded and cancellable.
- [ ] Windows, macOS and Linux adapters are isolated.
- [ ] Database migrations run on startup and are tested.
- [ ] Graceful shutdown closes resources.
- [ ] Architecture tests enforce module dependency boundaries.
