<p align="center">
  <img src="assets/icon.png" width="96" height="96" alt="GlassCal Icon" />
</p>

<h1 align="center">GlassCal</h1>

<p align="center">
  A minimal, GPU-rendered macOS menu-bar calendar written in pure Rust (<code>egui</code> + <code>wgpu</code> + <code>tao</code> + <code>tray-icon</code> + <code>window-vibrancy</code> + <code>jiff</code>).<br />
  Built for <strong>macOS 26+ Liquid Glass</strong>, with automatic fallback to native AppKit <code>HudWindow</code> vibrancy on earlier macOS releases.
</p>

<p align="center">
  <img src="assets/calendar.png" height="215" alt="GlassCal Calendar Popover" />
  &nbsp;&nbsp;&nbsp;
  <img src="assets/settings.png" height="215" alt="GlassCal Settings Window" />
</p>

## Features

- **Native Liquid Glass & Vibrancy** — Translucent popover and Settings window backed by macOS `NSGlassEffectView` (or `NSVisualEffectView` on older macOS).
- **Procedural Retina Menu-Bar Icon** — Crisp 2x template calendar icon rendered at runtime using signed-distance fields and optically ink-centered `SF Pro` variable font numerals that update automatically at midnight.
- **Flexible Menu-Bar Display** — Show the calendar icon alone, date (`Tue Dec 22`), date & time (`Tue Dec 22  02:25`), or both.
- **Instant First Open & Near-Zero Idle CPU** — Pre-warms `egui` layout and uploads the font atlas while hidden at startup, then sleeps on `ControlFlow::Wait` between minute/day ticks.
- **Clean Calendar UX** — Monday or Sunday week start, colorized weekends, dynamic 4–6 week window sizing, click the month header to jump back to today, and multi-monitor screen-edge clamping.
- **Keyboard Shortcuts**
  - `Esc` — Dismiss calendar popover or Settings window
  - `←` / `→` — Previous / next month
  - `⌘,` — Open Settings
  - `⌘W` — Close Settings
  - `⌘Q` — Quit GlassCal

## Installation

### Prebuilt App (GitHub Releases)

Download `GlassCal-macos-universal.zip` from the [latest GitHub Release](https://github.com/alexmylonas/glass-cal/releases/latest), unzip it, and move `GlassCal.app` to `/Applications`.

### Build `.app` Bundle from Source

Requires **macOS** and Rust **1.95+**.

```sh
git clone https://github.com/alexmylonas/glass-cal.git
cd glass-cal

# Build dist/GlassCal.app for your Mac (ad-hoc signed; no Apple Developer account required)
./scripts/bundle-macos.sh
cp -R dist/GlassCal.app /Applications/
```

### Build CLI Binary via Cargo

```sh
# Build and install to ~/.cargo/bin/glasscal
cargo install --path .

# Or run directly in release mode
cargo run --release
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
