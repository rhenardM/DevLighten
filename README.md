# balai

Finds what developer projects waste on your Mac, and removes only what can be rebuilt.
[Version française](README.fr.md)

Covers Rust, Flutter, Gradle, Maven, Next.js, Nuxt, Angular, Turborepo, Node, PHP, CocoaPods, Python,
the usual tool caches (Xcode, Homebrew, npm, pip, Go…) and the Docker build cache.

## Install

**App:** open the `.dmg` and drag balai to Applications.
The app is not notarized by Apple: if macOS blocks the first launch, allow it in
System Settings → Privacy & Security → Open Anyway.

**Command line:** requires macOS and [Rust](https://rustup.rs). From this directory:

```bash
cargo install --path . --locked
```

## Build the installer

Requires Xcode. Creates `dist/balai.app` and `dist/balai-<version>-<arch>.dmg`:

```bash
scripts/make-app.sh
```

`UNIVERSAL=1` adds Intel Macs, `SIGN_IDENTITY="Developer ID Application: …"` signs with your certificate.

## Use

```bash
balai scan                                     # what takes space (read-only)
balai scan ~/code --inactive 60                # projects untouched for 60 days
balai clean                                    # simulation, deletes nothing
balai clean --apply                            # delete the safe items, after a question
balai clean --confirm --inactive 60 --apply    # also dependencies, one question each
balai clean --tech rust,flutter --apply
balai clean --docker --apply                   # also the Docker build cache
balai history
balai alert on                                 # weekly notification, never deletes
```

`balai <command> --help` lists every option. `scan --json` is meant for scripts.

## Safety

Nothing is deleted without `--apply`. **Deletion is permanent: there is no Trash.**

| Level | Meaning | `clean` |
|---|---|---|
| safe | rebuilt automatically, ignored by git | yes |
| confirm | must be reinstalled, or not ignored by git | only with `--confirm` |
| blocked | in use, tracked by git, no lockfile, contains a git repository… | never |

- Every item is checked again right before it is deleted.
- "In use" means: a program has a file open there, runs from the project, or a running Docker container mounts it.
- Deliverables inside build directories (APK, AAB, IPA, JAR…) are kept.
- The `Pictures`, `Music` and `Movies` folders are not searched. Symbolic links are never followed. Running as root is refused.
- Docker images, containers and volumes are never touched.

## Configuration

`~/.config/balai/config.toml`, optional:

```toml
lang = "en"                      # or "fr"
exclude = ["~/code/important"]   # never looked at

[[project]]
tech = "Elixir"
markers = ["mix.exs"]
dir = "_build"
level = "safe"
rebuild = "mix compile"
```

Custom rules use the same format as [rules.toml](rules.toml).

## Known limits

- Hand-made changes inside `node_modules` or `vendor` cannot be detected and would be lost.
- A private package that is no longer available cannot be reinstalled, even with a lockfile.
- Rust release binaries in `target` are treated as rebuildable: copy the ones you want to keep.
- Dependencies used only by a stopped Docker container are not seen as in use.
- "Inactive" relies on file dates; `git checkout` makes a project look recent.
- A program could start using a directory in the seconds between the last check and the deletion.

MIT license.
