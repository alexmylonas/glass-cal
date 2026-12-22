<p align="center">
  <img src="https://raw.githubusercontent.com/alexmylonas/glass-cal/main/assets/icon.png" width="96" height="96" alt="GlassCal Icon" />
</p>

<h1 align="center">GlassCal</h1>

<p align="center">
  <a href="https://github.com/alexmylonas/glass-cal/actions/workflows/ci.yml"><img src="https://github.com/alexmylonas/glass-cal/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/alexmylonas/glass-cal/releases/latest"><img src="https://img.shields.io/github/v/release/alexmylonas/glass-cal" alt="Latest Release" /></a>
  <a href="https://crates.io/crates/glasscal"><img src="https://img.shields.io/crates/v/glasscal" alt="crates.io" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
</p>

<p align="center">
  A minimal, GPU-rendered macOS menu-bar calendar written in pure Rust (<code>egui</code> + <code>wgpu</code> + <code>tao</code> + <code>tray-icon</code> + <code>window-vibrancy</code> + <code>jiff</code>).<br />
  Built for <strong>macOS 26+ Liquid Glass</strong>, with automatic fallback to native AppKit <code>HudWindow</code> vibrancy on earlier macOS releases.
</p>

<p align="center">
  <img src="https://raw.githubusercontent.com/alexmylonas/glass-cal/main/assets/calendar.png" height="215" alt="GlassCal Calendar Popover" />
  &nbsp;&nbsp;&nbsp;
  <img src="https://raw.githubusercontent.com/alexmylonas/glass-cal/main/assets/settings.png" height="215" alt="GlassCal Settings Window" />
</p>

## Features

- **Native Liquid Glass & Vibrancy** — Translucent popover and Settings window backed by macOS `NSGlassEffectView` (or `NSVisualEffectView` on older macOS).
- **Procedural Retina Menu-Bar Icon** — Crisp 2x template calendar icon rendered at runtime using signed-distance fields and optically ink-centered `SF Pro` variable font numerals that update automatically at midnight.
- **Flexible Menu-Bar Display** — Show the calendar icon alone, date (`Tue Dec 22`), date & time (`Tue Dec 22  02:25`), or both.
- **Instant First Open & Near-Zero Idle CPU** — Pre-warms `egui` layout and uploads the font atlas while hidden at startup, then sleeps on `ControlFlow::Wait` between minute/day ticks.
- **Clean Calendar UX** — Monday or Sunday week start, colorized weekends, dynamic 4–6 week window sizing, click the month header to jump back to today, and multi-monitor screen-edge clamping.
- **Launch at Login** — Native macOS `SMAppService` integration in Settings (stays synced with *System Settings → General → Login Items*), with a LaunchAgent fallback for CLI builds.
- **Keyboard Shortcuts**
  - `Esc` — Dismiss calendar popover or Settings window
  - `←` / `→` — Previous / next month
  - `⌘,` — Open Settings
  - `⌘W` — Close Settings
  - `⌘Q` — Quit GlassCal

## Installation

### Homebrew (Recommended)

```sh
brew install --cask alexmylonas/tap/glasscal
```

### Prebuilt App (GitHub Releases)

Download `GlassCal-macos-universal.dmg` (or `.zip`) from the [latest GitHub Release](https://github.com/alexmylonas/glass-cal/releases/latest), open the disk image, and drag `GlassCal.app` into **Applications**.

### Cargo (`crates.io`)

```sh
cargo install glasscal
```

### Build `.app` Bundle from Source

Requires **macOS** and Rust **1.95+**.

```sh
git clone https://github.com/alexmylonas/glass-cal.git
cd glass-cal

# Build dist/GlassCal.app for your Mac (ad-hoc signed; no Apple Developer account required)
./scripts/bundle-macos.sh
cp -R dist/GlassCal.app /Applications/
```

## Configuration

Settings can be changed from the menu-bar icon (**right-click → Settings…**) and are persisted automatically to:

```text
~/Library/Application Support/glasscal/config.toml
```

Example `config.toml`:

```toml
show_icon = true
title = "none"        # "none" | "date" | "date_time"
week_start = "monday" # "monday" | "sunday"
```

## Technical Notes

If you are building a native-feeling macOS menu-bar utility in Rust, a few implementation details in [`src/`](src/) may be useful as a reference:

- **Compositing `wgpu` over Liquid Glass / Vibrancy** ([`src/renderer.rs`](src/renderer.rs)): Hosts `wgpu`'s `CAMetalLayer` inside a child `NSView` using `CompositeAlphaMode::PostMultiplied` so native glass/vibrancy views inserted onto the window render *behind* `egui` instead of obscuring it.
- **Variable System Font Loading** ([`src/renderer.rs`](src/renderer.rs), [`src/icon.rs`](src/icon.rs)): Loads `/System/Library/Fonts/SFNS.ttf` once at runtime and applies `wght` and `opsz` variation axes directly via `epaint`.
- **Focus-Loss Popover Debouncing** ([`src/main.rs`](src/main.rs)): Prevents clicking the menu-bar icon from immediately reopening the popover after macOS fires `Focused(false)` on mouse-down.

## License

Released under the [MIT License](LICENSE).
