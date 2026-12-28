# DevLighten

Finds what developer projects waste on your disk, and removes only what can be rebuilt.
For macOS, Windows and Linux.

**[Illustrated guide](https://rhenardm.github.io/DevLighten/en/)**: install, first launch, cleaning.
[Version française](README.fr.md)

Covers Rust, Flutter, Gradle, Maven, Next.js, Nuxt, Angular, Turborepo, Node, PHP, CocoaPods, Python,
the usual tool caches (Xcode, Homebrew, npm, pip, Go…) and the Docker build cache.

## Install

**Mac, in one command** (no security warning, run it again to update):

```bash
curl -fsSL https://rhenardm.github.io/DevLighten/install.sh | sh
```

**Or with a file, for every system.** Download the file for your system from the **[Releases page](https://github.com/rhenardM/DevLighten/releases)**: "Latest" is the production
version, "Test version" is built from the latest commit.

| System | File | Notes |
|---|---|---|
| macOS 14+ | `.dmg` | drag DevLighten to Applications |
| Windows 10+ (64-bit) | `-setup.exe` | no administrator rights needed |
| Ubuntu 24.04+, Debian 13+ | `.deb` | `sudo apt install ./devlighten_*.deb` |
| Other Linux | `.tar.gz` | contains `devlighten` and `devlighten-gui` |

The installers are not signed. Windows SmartScreen shows a warning: More info → Run anyway.
With the `.dmg`, macOS blocks the first launch: allow it in System Settings → Privacy & Security → Open Anyway.

**Command line:** requires [Rust](https://rustup.rs). From this directory:

```bash
cargo install --path . --locked
```

## Build the installers

Each one is built on its own system, into `dist`:

```bash
scripts/make-app.sh        # macOS, needs Xcode
scripts/make-linux.sh      # Debian or Ubuntu
scripts/make-windows.ps1   # Windows, needs Inno Setup
```

On macOS, `UNIVERSAL=1` adds Intel Macs, `SIGN_IDENTITY="Developer ID Application: …"` signs with your certificate.

## Use

```bash
devlighten scan                                     # what takes space (read-only)
devlighten scan ~/code --inactive 60                # projects untouched for 60 days
devlighten clean                                    # simulation, deletes nothing
devlighten clean --apply                            # delete the safe items, after a question
devlighten clean --confirm --inactive 60 --apply    # also dependencies, one question each
devlighten clean --tech rust,flutter --apply
devlighten clean --docker --apply                   # also the Docker build cache
devlighten history
devlighten alert on                                 # weekly notification, macOS only, never deletes
```

`devlighten <command> --help` lists every option. `scan --json` is meant for scripts.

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
- Personal folders (`Pictures`, `Music`, videos) are not searched. Symbolic links are never followed. Running as root is refused.
- Docker images, containers and volumes are never touched.

## Configuration

`~/.config/devlighten/config.toml`, optional:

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
- On Windows, open files are only detected when deleting: the item is then skipped, not half-deleted.
- "Inactive" relies on file dates; `git checkout` makes a project look recent.
- A program could start using a directory in the seconds between the last check and the deletion.

## Publish a version

- **Test:** every push to `main` replaces the "Test version" pre-release.
- **Production:** set the same version in `Cargo.toml` and `gui/Cargo.toml`, run `cargo check --workspace`, commit and push
  to `main`, then `git tag v0.4.0 && git push origin v0.4.0`.

MIT license.
