# Imposter

A native storage and memory analyzer for Apple silicon Macs, written in Rust.

Imposter scans your disk in parallel, sorts every byte into a category (caches, build
artifacts, Docker images, app data, backups, media…) and tells you how risky it is to
delete each item. It also shows a live breakdown of RAM usage.

**Website:** [imposter.sibansal.dev](https://imposter.sibansal.dev/)

![Imposter Overview: disk used, safe to clean, category breakdown and deletion risk](docs/screenshots/overview.jpg)

## Screenshots

| Categories | Space Map |
|------------|-----------|
| ![Categories view with risk badges for each item](docs/screenshots/categories.jpg) | ![Space Map treemap coloured by category](docs/screenshots/spacemap.jpg) |

**Memory (RAM)**

![Memory view with pressure, breakdown, usage history and top processes](docs/screenshots/memory.jpg)

## Features

- **Overview**: disk usage, how much is safe to clean, a category breakdown and the
  biggest "quick wins".
- **Categories**: 24 categories, each with a description, what happens if you delete it,
  and every item inside, sorted by size.
- **Risk rating for every item**:

  | Rating    | Meaning                                                            |
  |-----------|--------------------------------------------------------------------|
  | Safe      | Regenerated automatically (caches, logs, `node_modules`, DerivedData) |
  | Low risk  | Re-downloaded or rebuilt on demand (package caches, installers)    |
  | Review    | Personal files, downloads, VMs, toolchains: check before deleting  |
  | High risk | App data and libraries: deleting can lose data or break apps       |
  | Protected | Managed by macOS or an app (Photos library, Keychains, system): Imposter won't delete it |

  A folder takes the highest risk of anything inside it, so `~/Pictures` is
  "Protected" when it contains a Photos library.
- **Space Map**: zoomable treemap of any folder, coloured by category.
- **Largest Files**: the 3,000 biggest files, filterable by name and risk.
- **Memory (RAM)**: app, wired, compressed and cached memory, memory pressure, swap,
  usage history and the processes using the most memory. Each process is marked as
  safe to quit, background or part of macOS.
- **Safe deletion**: items go to the Trash, so you can restore them. Items already in
  the Trash can be deleted permanently. Protected items can't be deleted.

Sizes are allocated disk blocks, so iCloud files that are not downloaded count as ~0
and hard links are counted once.

## Install

Install the latest Apple Silicon release from GitHub into `/Applications`:

```sh
curl -fsSL https://raw.githubusercontent.com/sibansal/imposter/main/scripts/install.sh | bash
```

This downloads the latest `.dmg` release from `sibansal/imposter`, installs
`Imposter.app` into `/Applications`, clears Gatekeeper quarantine attributes, and
verifies the code signature.

## Build and run

Requires Rust (`curl https://sh.rustup.rs -sSf | sh`).

```sh
cargo run --release                 # open the app
cargo run --release -- ~/Projects   # open and scan a folder right away
cargo run --release -- --report ~/Library   # text report in the terminal, no window
```

### Make a .app or release DMG

```sh
./scripts/bundle.sh
cp -R dist/Imposter.app /Applications/

# Or package a signed .dmg, .zip, and SHA256SUMS.txt
./scripts/release.sh
```

### Full Disk Access

macOS protects Mail, Messages, Safari, other apps' containers and some system folders.
To see everything, add Imposter in **System Settings › Privacy & Security › Full Disk
Access**. The Overview shows a button to open that page when some folders couldn't be
read.

## Project layout

| File              | Purpose                                                    |
|-------------------|------------------------------------------------------------|
| `src/rules.rs`    | Categories, risk levels and the path rules that classify folders |
| `src/scanner.rs`  | Parallel scanner (rayon), size tree, cleanup items, delete bookkeeping |
| `src/ram.rs`      | RAM statistics (`vm_stat`, `sysctl`, `sysinfo`) on a background thread |
| `src/treemap.rs`  | Squarified treemap layout                                  |
| `src/theme.rs`    | Colours, style and small drawing helpers                   |
| `src/app.rs`      | The egui user interface                                    |
| `src/icon.rs`     | Renders `assets/icon.svg` for the window, sidebar and `.icns` |
| `assets/icon.svg` | App icon source (Space Map blocks under a precision loupe)    |
| `scripts/bundle.sh` | Builds `dist/Imposter.app` and compiles the `.icns` icon   |
| `scripts/release.sh` | Runs tests and packages `.dmg`, `.zip`, and SHA-256 checksums |
| `scripts/install.sh` | Downloads the latest GitHub release and installs to `/Applications` |

To add a cleanup rule, add a line to `name_rule`, `home_rule` or `abs_rule` in
`src/rules.rs`.

```sh
cargo test
```
