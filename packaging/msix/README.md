# Microsoft Store package

The Store signs the package, so no certificate is needed. Smart App Control blocks unsigned
installers, and a package signed with a home-made certificate too.

## Make the package

1. In Partner Center, open the app, then **Product identity**. Copy three values into `store.json`
   exactly as shown there:

   | Partner Center | `store.json` |
   |---|---|
   | Package/Identity/Name | `identityName` |
   | Package/Identity/Publisher | `publisher` (starts with `CN=`) |
   | Package/Properties/PublisherDisplayName | `publisherDisplayName` |

   `displayName` must be a name reserved for the app.
2. Raise `packageVersion` for every upload. The first number can't be 0 and the last must be 0, so
   it is separate from the app's own version.
3. Build the app for Windows, then the package:

   ```
   npm run tauri build -- --target x86_64-pc-windows-gnu --bundles nsis   # on Linux
   npm run tauri build                                                    # on Windows
   npm run package:msix
   ```

The `.msix` is in `src-tauri/target/msix`. Upload it as it is. `-- --trial` makes a package with the
placeholder values, only to check that packaging works. The Store refuses it.

If both Windows builds exist, the one made on Linux is used.

## What is different inside the package

| Part | In the package | Checked on Windows |
|---|---|---|
| App data | Windows sends new files under `AppData` to a private place but opens old ones where they are. A database from the ordinary installer would be split in two, so the packaged app keeps its database and WebView2 files in its own `LocalState` folder. It starts empty: move servers over with a backup. | No |
| Uninstalling | Windows deletes that folder, so the server list goes too. Make a backup first. | No |
| Saved passwords | They stay in Windows Credential Manager. No Microsoft page found says that it is separated for packages. | No |
| SSH key files | `~/.ssh` is outside `AppData` and is read as usual. | No |
| Local terminal | PowerShell starts as usual. Programs started from it may have new files under `AppData` and new `HKCU` settings kept inside the package, where other programs don't see them. Turning that off needs the `unvirtualizedResources` capability, which the Store has refused for another terminal app, so it is not requested. | No |
| WebView2 | A package can't install it. Windows 11 always has it, so the package needs Windows 11. | No |
| Icons | One size each, because there is no `resources.pri`. They can look soft on a high-resolution screen. | No |

`msix.mjs` writes the package itself, because Microsoft's `makeappx` does not run outside Windows.
Its test checks the block map. Partner Center checks the package when it is uploaded.

What the Store asks about the app is in [`store-answers.md`](store-answers.md).
