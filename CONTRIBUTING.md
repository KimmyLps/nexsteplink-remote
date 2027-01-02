# Contributing to Nex Remote

Thank you for helping. Bug reports, ideas, translations, documentation and code are all welcome, in
English or Thai.

By taking part you agree to the [code of conduct](CODE_OF_CONDUCT.md).

## Before you start

- **Bug or small fix:** open an issue, or go straight to a pull request.
- **New feature, or a change to the database, IPC commands or security rules:** open an issue first,
  so that we agree on the approach before you spend time on it.
- **Security problem:** do not open an issue. Follow [SECURITY.md](SECURITY.md).

Issues marked [`good first issue`](https://github.com/KimmyLps/nexsteplink-remote/labels/good%20first%20issue)
are a good place to begin.

## Set up

You need Node 22 or newer, Rust and the
[Tauri system packages](https://v2.tauri.app/start/prerequisites/).

```sh
npm install
npm run tauri dev
```

Run these before you open a pull request:

```sh
npm run check
npm test
cd src-tauri
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

`cargo test` also rewrites the TypeScript types in `src/ipc/bindings`. Commit them if they change.

The website is in `website`. `npm run website` starts it, and a change on `main` publishes it.

## Pull requests

1. Fork the repository and make a branch from `main`.
2. Keep each pull request to one change. Small ones are reviewed sooner.
3. Give it a title that says what changes, such as "Fix terminal size after splitting". The title
   becomes the commit message on `main`.
4. Fill in the template, with screenshots for interface changes.

## How changes get merged

These rules are enforced on `main`:

- Every change goes through a pull request. Nobody pushes to `main` directly.
- CI must pass on Windows, macOS and Linux.
- The maintainer listed in [CODEOWNERS](.github/CODEOWNERS) must approve it. New commits need a new
  approval.
- Every review conversation must be resolved.
- History stays linear: pull requests are squashed or rebased, without merge commits.
- `main` cannot be force-pushed or deleted, and only maintainers create `v*` release tags.

GitHub does not let anyone approve their own pull request, so while the project has one maintainer,
the maintainer may merge their own pull requests without an approval. They still need a pull request.

## Releasing

For maintainers. The version is in `package.json`, `package-lock.json`, `src-tauri/tauri.conf.json`,
`src-tauri/Cargo.toml` and `src-tauri/Cargo.lock`. The Microsoft Store package has its own in
`packaging/msix/store.json`.

1. Raise the version in a pull request and merge it.
2. Publish a [new release](https://github.com/KimmyLps/nexsteplink-remote/releases/new) with a new tag
   on `main` that matches the version, such as `v1.2.3`.
3. The [Release workflow](.github/workflows/release.yml) builds the installers, installs and starts
   each one, and adds them to that release.

To try the installers without a release, run the workflow by hand from the Actions tab. The files are
then attached to the run.

## Who decides

[@KimmyLps](https://github.com/KimmyLps) maintains the project and has the final say on what goes in.
People who contribute well over time may be invited to become maintainers.

## License

Nex Remote is licensed under the [Apache License 2.0](LICENSE). Unless you say otherwise, what you
contribute is under the same license. The license covers the code, and gives no right to use the Nex
Remote name or logo for another product.
