# Nex Remote

One workspace. All your servers.

A fast, lightweight desktop app for managing servers over SSH and SFTP, built with Tauri 2, Rust, React and SQLite.

- SSH and local terminals in tabs, split up to four ways, with one command sent to several servers
- Terminals with colour themes, a prompt in the colour of its environment, and the time and result of each command
- Servers brought in from `~/.ssh/config` or MobaXterm
- Servers reached through one or more jump servers, each with its own identity check
- Commands that run by themselves on connecting, one after the other
- Saved SSH tunnels that turn on with a switch or with the app, without an open terminal
- Folders synced one way, after showing which files differ
- Files over SFTP, with a transfer queue that can pause, resume and ask before overwriting
- Passwords and passphrases kept in the operating system's keychain, never in the app's own files
- Every server's identity checked before anything is sent to it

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
