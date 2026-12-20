# driftshell

A bar, app launcher, panels, notifications, system tray and animated wallpaper
for Hyprland.

## Building

A recent stable Rust, then `cargo build --release`. Run
`target/release/driftshell` and `target/release/wallpaper` from Hyprland's
autostart. Settings are described in `config.example.toml` and
`wallpaper.example.toml`.

## What it uses

Package names differ between distributions, so these are listed by what
provides them. Only Hyprland is essential; a feature whose program or service is
missing is left out or stays blank.

| For | Needs |
|---|---|
| Workspaces, window title, panel placement | Hyprland (`hyprctl`) |
| Icons | Font Awesome 7, 6 or 5, Free and Brands |
| Text | JetBrains Mono, or set `font` |
| Clipboard history | wl-clipboard (`wl-paste`, `wl-copy`) |
| Volume | PipeWire with WirePlumber (`wpctl`) |
| Wi-Fi details | NetworkManager (`nmcli`) |
| Addresses in the network panel | iproute2 (`ip`) |
| Bluetooth | BlueZ. Pair devices with any other tool |
| Disk and memory figures | `df` and procps `ps` (BusyBox `ps` lacks `--sort`) |
| Your own buttons | `sh` and `timeout` |
| Wallpaper's settings warnings | `notify-send` |
