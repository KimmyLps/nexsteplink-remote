<div align="center">

<img src="src-tauri/icons/128x128@2x.png" width="112" alt="Nex Remote icon">

# Nex Remote

**One workspace. All your servers.**

A fast, lightweight desktop app for managing servers over SSH and SFTP,<br>built with Tauri 2, Rust, React and SQLite.

[![CI](https://github.com/KimmyLps/nexsteplink-remote/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/KimmyLps/nexsteplink-remote/actions/workflows/ci.yml)
[![License: Apache 2.0](https://img.shields.io/badge/license-Apache_2.0-2BB8A4)](LICENSE)
[![Platforms: Windows, macOS and Linux](https://img.shields.io/badge/platforms-Windows_%7C_macOS_%7C_Linux-21414E)](#project-status)
[![Pull requests welcome](https://img.shields.io/badge/pull_requests-welcome-FFB454)](CONTRIBUTING.md)

[Download](#download) · [Features](#features) · [Screenshots](#screenshots) · [Develop](#develop) · [Contributing](#contributing) · [Discussions](https://github.com/KimmyLps/nexsteplink-remote/discussions)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/terminals-dark.webp">
  <img alt="Three terminals side by side: a production web server, a staging API and a production database, each with its environment colour" src="docs/images/terminals-light.webp">
</picture>

</div>

## Why Nex Remote

- **You always know where you are.** Production is amber and striped, staging is violet, development is blue. The colour follows a server from the list to its tab, terminal, files and tunnels.
- **One window for the whole job.** Terminals, files, tunnels, monitoring and Docker share the same connection details, so there is nothing to set up twice.
- **Local first.** Your server list stays in a database on your computer, and there is no account to create.

## Download

| System | File | Works on |
| --- | --- | --- |
| **Windows** | [Installer (.exe)](https://github.com/KimmyLps/nexsteplink-remote/releases/latest/download/Nex-Remote-windows-x64-setup.exe) | Windows 10 and 11, 64-bit |
| **macOS** | [Disk image (.dmg)](https://github.com/KimmyLps/nexsteplink-remote/releases/latest/download/Nex-Remote-macos-universal.dmg) | macOS 13 or newer, Apple silicon and Intel |
| **Linux** | [.deb](https://github.com/KimmyLps/nexsteplink-remote/releases/latest/download/Nex-Remote-linux-x64.deb) · [.rpm](https://github.com/KimmyLps/nexsteplink-remote/releases/latest/download/Nex-Remote-linux-x64.rpm) · [AppImage](https://github.com/KimmyLps/nexsteplink-remote/releases/latest/download/Nex-Remote-linux-x64.AppImage) | Ubuntu 24.04, Debian 13, Fedora 40 or newer, 64-bit Intel and AMD |

The Windows and macOS files are not signed with a paid certificate yet, so both systems warn you the
first time.

- **Windows:** if "Windows protected your PC" appears, choose **More info**, then **Run anyway**. A PC
  with Smart App Control turned on blocks the installer completely. Please don't turn that protection
  off for this app, because Windows may not let you turn it back on without a reset.
- **macOS:** drag the app to Applications and try to open it once. Then go to **System Settings** >
  **Privacy & Security** and choose **Open Anyway**
  ([Apple's guide](https://support.apple.com/en-us/102445)).
- **AppImage:** make the file executable first: `chmod +x Nex-Remote-linux-x64.AppImage`.

Copies from this page don't update themselves. To hear about new versions, choose **Watch** >
**Custom** > **Releases** at the top of this page.

<details>
<summary>Check that a file is the one GitHub built</summary>

Every file is built from this repository by [GitHub Actions](.github/workflows/release.yml). With the
[GitHub CLI](https://cli.github.com):

```sh
gh attestation verify Nex-Remote-linux-x64.deb --repo KimmyLps/nexsteplink-remote
```

`SHA256SUMS.txt` on the [release page](https://github.com/KimmyLps/nexsteplink-remote/releases/latest)
lists the checksums.

</details>

### Code signing policy

The installers are not signed yet. We plan to have the Windows installer signed through SignPath
Foundation. If the project is accepted, this will apply from the first signed version: free code
signing provided by [SignPath.io](https://about.signpath.io/), certificate by
[SignPath Foundation](https://signpath.org/).

- Committers and reviewers: [KimmyLps](https://github.com/KimmyLps)
- Approver of each signed release: [KimmyLps](https://github.com/KimmyLps)
- [Privacy policy](https://nex-remote-privacy.vercel.app/)

## Features

- SSH and local terminals in tabs, split up to four ways, with one command sent to several servers
- Terminals with colour themes, a prompt in the colour of its environment, and the time and result of each command
- Servers brought in from `~/.ssh/config` or MobaXterm
- Servers reached through one or more jump servers, each with its own identity check
- VPNs inside the app: WireGuard, OpenVPN and FortiGate (SSL VPN and IPsec), several at once, each only for the servers that use it. The rest of the computer keeps its own connection
- Database programs on your computer reach a database behind a VPN through a port on `127.0.0.1`, and websites behind it open in a separate window of Edge, Chrome, Firefox, Brave, Vivaldi or Opera
- Commands that run by themselves on connecting, one after the other
- Saved SSH tunnels that turn on with a switch or with the app, without an open terminal
- Folders synced one way, after showing which files differ
- Work that goes on when the connection drops: the terminal comes back to the same screen, and work left running waits on the server (uses `tmux` there)
- Files edited on the server itself, with the changes shown before they are saved, the last ten versions kept, and nginx settings tested before a reload
- Files over SFTP, with a transfer queue that can pause, resume and ask before overwriting
- Passwords and passphrases kept in the operating system's keychain, never in the app's own files
- Every server's identity checked before anything is sent to it
- Live CPU, memory, disk, network and process charts for Linux servers
- Docker containers, images, volumes and networks, with logs and start, stop and restart
- Releases in one run: pull the code, build and push the image, then change its version in Rancher, with a yes before Production
- Releases can work as another user (`sudo`, `sudo su`, `su`), and the app shows any sign-in question that `sudo`, `git`, `docker` or a command asks
- New pods watched after a deploy, with their log and a way back when one fails
- Several apps released in one round, with one yes for all of them
- Logs from many servers, containers and pods on one page, in order of time
- Notifications on the desktop and in LINE, Microsoft Teams, Slack, Discord and Telegram
- One encrypted file that moves everything to another computer
- Any number of environments per app, each with its own folder, branch and image
- Rancher workloads by namespace, with their version, pods and logs, and a way back to the version before
- A shell in any pod, through Rancher
- The config of two environments side by side before a release, with what is missing first and secrets never shown
- Snippets for the commands you use often
- Dark and light themes, in English and Thai

## Screenshots

The servers, names and numbers in these pictures are made up.

### Every server in its place

Nested groups, tags and environments, with the last 30 days of connections beside each server.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/servers-dark.webp">
  <img alt="The server list with groups, tags, environments and the details of one server" src="docs/images/servers-light.webp">
</picture>

### See how a server is doing

Readings come over the SSH connection you already have. Nothing is installed on the server.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/monitor-dark.webp">
  <img alt="CPU, memory, network, disk and process charts of one server" src="docs/images/monitor-light.webp">
</picture>

### Look inside Docker

Containers are grouped by Compose project, with their health, usage, ports and recent log.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/docker-dark.webp">
  <img alt="Docker containers grouped by Compose project, with the details and log of one container" src="docs/images/docker-light.webp">
</picture>

### Move files both ways

Your computer on one side, the server on the other, and a queue below that can pause and resume.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/files-dark.webp">
  <img alt="Local and remote files side by side above the transfer queue" src="docs/images/files-light.webp">
</picture>

<details>
<summary><b>More screenshots</b>: tunnels and terminal themes</summary>

### Tunnels that explain themselves

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/tunnels-dark.webp">
  <img alt="Saved SSH tunnels drawn as a path from this computer through a server to its target" src="docs/images/tunnels-light.webp">
</picture>

### Twelve terminal themes and four prompt styles

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/look-dark.webp">
  <img alt="Terminal theme and prompt style settings with a live preview" src="docs/images/look-light.webp">
</picture>

</details>

## Project status

Nex Remote is young and changes quickly. Automated tests run on Windows, macOS and Linux. The app is
used by hand on Windows and Linux, and not yet on macOS, so reports from a Mac are especially useful.

## Develop

You need Node 22 or newer, Rust (the version is set in `rust-toolchain.toml`) and the
[Tauri system packages](https://v2.tauri.app/start/prerequisites/).

```sh
npm install
npm run tauri dev      # run the app
npm run tauri build    # make an installer in src-tauri/target/release/bundle
```

| Check | Command |
| --- | --- |
| Interface types and lint | `npm run check` |
| Interface tests | `npm test` |
| Rust tests, which start a local OpenSSH server on Linux and macOS | `cargo test` in `src-tauri` |

Running the Rust tests also rewrites the TypeScript types in `src/ipc/bindings`.

## Where things are

| Folder | Contents |
| --- | --- |
| `docs/specs` | Architecture, database, SSH, IPC and security specifications |
| `src-tauri/src` | Rust core: `domain`, `application`, `infrastructure`, and the Tauri commands in `ipc` |
| `src/state`, `src/terminal`, `src/ui` | Interface state, terminals and screens |

## Contributing

Bug reports, ideas and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first, and
report security problems privately as described in [SECURITY.md](SECURITY.md).

## License

Nex Remote is licensed under the [Apache License 2.0](LICENSE). The bundled fonts keep their own
licenses, listed in [packaging/licenses/fonts.txt](packaging/licenses/fonts.txt).
