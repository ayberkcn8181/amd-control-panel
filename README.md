# AMD Control Panel (amdcp)

A Radeon Software–style control panel for Linux, written in Rust: monitoring and tuning
for AMD Radeon GPUs (`amdgpu`) and Ryzen CPUs (`amd-pstate`), plus APU power limits
through `ryzenadj`. Turkish and English UI. Not affiliated with AMD.

```
crates/amdcp-core     Hardware layer: amdgpu sysfs, cpufreq/amd-pstate, k10temp, RAPL, ryzenadj
crates/amdcp-daemon   Root systemd service on the system bus (io.github.amdcp.Daemon), guarded by polkit
app/                  Tauri 2 + Svelte 5 GUI; runs as your user and talks to the daemon over D-Bus
packaging/            systemd units, D-Bus policy, polkit action, install script
```

The GUI never needs root. Reading metrics works without the daemon (read-only mode);
applying settings goes through the daemon, which asks polkit for each change.

## Features

| Area | What you can do |
|---|---|
| Monitoring | CPU usage/clock/Tctl/package power, per-core clocks, GPU usage/clock/temperature/power/VRAM, 2-minute history charts |
| GPU | Performance level, workload power profile, overdrive core/memory clock limits and voltage offset, power cap (whatever the GPU exposes) |
| CPU | amd-pstate mode, governor and EPP (advanced), boost, min/max frequency, taking logical CPUs offline |
| Power | power-profiles-daemon profile (shared with the desktop's power menu), ryzenadj STAPM/PPT fast/PPT slow/Tctl/skin limits with periodic re-apply |
| Games | Library scan (Steam incl. Flatpak, Lutris, Heroic: Epic/GOG/Amazon) with cover art; per-game profiles applied while the game runs |
| Persistence | Last applied settings are saved to `/etc/amdcp/config.toml` and re-applied at boot and after resume |

Controls the hardware does not expose are hidden or explained (for example, a power cap on iGPUs,
or overdrive without `amdgpu.ppfeaturemask`).

## Get the source

```sh
git clone https://github.com/ayberkcn8181/amd-control-panel
cd amd-control-panel
```

Licensed under the GNU General Public License v3.0 or later (see `LICENSE`).

## Install

Every install has the same parts: the GUI (`amdcp`), the root daemon (`amdcp-daemon`) with its
service file, a D-Bus policy and a polkit action. `ryzenadj` is optional (APU power limits); it
needs the `ryzen_smu` kernel module or `/dev/mem` access without kernel lockdown.

By default polkit asks for your password when you apply settings (cached for 5 minutes). To let
members of `wheel` apply without a prompt:

```sh
sudo cp /usr/share/doc/amdcp/49-amdcp-wheel.rules.example /etc/polkit-1/rules.d/49-amdcp-wheel.rules
```

(`/usr/local/share/doc/amdcp/...` when installed with `install.sh`, or pass `--no-password` to it.)

### Fedora / Nobara (rpm) and Debian / Ubuntu (deb)

```sh
# build dependencies
sudo dnf install webkit2gtk4.1-devel libsoup3-devel openssl-devel librsvg2-devel nodejs npm   # Fedora
sudo apt install libwebkit2gtk-4.1-dev build-essential libssl-dev librsvg2-dev nodejs npm     # Debian/Ubuntu
cargo install tauri-cli --locked

cd app && npm ci && cargo tauri build --bundles rpm,deb
sudo dnf install ../target/release/bundle/rpm/amdcp-0.2.0-1.x86_64.rpm     # Fedora / Nobara
sudo apt install ../target/release/bundle/deb/amdcp_0.2.0_amd64.deb        # Debian / Ubuntu
```

The package enables and starts `amdcp-daemon.service`. `cargo tauri build` without `--bundles`
also makes an AppImage (GUI only; it downloads `linuxdeploy` on first use).

### Arch Linux, Manjaro, EndeavourOS, CachyOS

A `PKGBUILD` that builds from this checkout is in `packaging/arch`:

```sh
sudo pacman -S --needed base-devel git
cd packaging/arch && makepkg -si
sudo systemctl enable --now amdcp-daemon.service amdcp-resume.service
```

Following Arch convention the service is not enabled automatically. `ryzenadj` and `lact` are
optional dependencies (both are in the AUR or extra).

### Distributions without a package: Gentoo, Void, Artix, Alpine, Slackware, ...

`packaging/install.sh` builds everything and installs it to `/usr/local`, detecting the init system
(systemd, OpenRC or runit) and installing the matching service plus an elogind resume hook.

1. Install the build dependencies (WebKitGTK **4.1**, libsoup 3, GTK 3, librsvg, Rust, Node.js):

   ```sh
   # Gentoo
   sudo emerge --ask net-libs/webkit-gtk:4.1 net-libs/libsoup:3.0 x11-libs/gtk+:3 gnome-base/librsvg \
       dev-lang/rust-bin net-libs/nodejs sys-auth/polkit sys-apps/dbus
   # Void
   sudo xbps-install -S base-devel rust cargo nodejs pkg-config libwebkit2gtk41-devel libsoup3-devel \
       gtk+3-devel librsvg-devel polkit dbus elogind
   # Alpine
   sudo apk add build-base rust cargo nodejs npm webkit2gtk-4.1-dev librsvg polkit dbus
   ```

   On Void, enable the bus and session tracking first (polkit needs both):
   `sudo ln -s /etc/sv/dbus /etc/sv/elogind /var/service/`.

2. Build and install as your normal user with sudo, so build files stay yours:

   ```sh
   sudo ./packaging/install.sh                 # GUI + daemon, service enabled and started
   sudo ./packaging/install.sh --no-gui        # daemon only (e.g. headless or AppImage GUI)
   sudo ./packaging/install.sh --no-password   # also install the wheel polkit rule
   sudo ./packaging/install.sh --uninstall     # remove (settings stay in /etc/amdcp)
   ```

| Init system | Service | Logs |
|---|---|---|
| systemd | `amdcp-daemon.service` | `journalctl -u amdcp-daemon` |
| OpenRC (Gentoo, Alpine, Artix) | `/etc/init.d/amdcp-daemon` | `/var/log/amdcp-daemon.log` |
| runit (Void, Artix) | `/etc/sv/amdcp-daemon` | `svlogtail amdcp-daemon` (socklog) |

`INIT=openrc|runit|systemd|none` overrides detection. On a system without systemd, conflict
detection for other services (TLP, TuneD, ...) is skipped; LACT and power-profiles-daemon
integration work the same.

### NixOS

`/usr` is read-only on NixOS, so `install.sh` refuses to run; the daemon is declared in
`configuration.nix` instead. This is **experimental and untested** — a proper Nix derivation and
module would be the next step.

1. Build in a shell with the dependencies (attribute names from the NixOS wiki's Tauri page):

   ```sh
   nix-shell -p pkg-config cargo rustc nodejs webkitgtk_4_1 librsvg --run '
     cd app && npm ci && npm run build && cd .. &&
     cargo build --release -p amdcp-daemon &&
     cargo build --release -p amdcp-app --features tauri/custom-protocol'
   sudo install -Dm755 target/release/amdcp-daemon /opt/amdcp/bin/amdcp-daemon
   sudo install -Dm755 target/release/amdcp-app /opt/amdcp/bin/amdcp
   sudo mkdir -p /etc/nixos/amdcp
   sudo cp packaging/dbus/io.github.amdcp.Daemon.conf packaging/polkit/io.github.amdcp.policy /etc/nixos/amdcp/
   ```

   The binaries reference Nix store paths from that shell; they keep working until those paths are
   garbage-collected.

2. Add to `configuration.nix` and run `sudo nixos-rebuild switch`:

   ```nix
   { pkgs, ... }:
   let
     amdcpFiles = pkgs.runCommand "amdcp-files" { } ''
       install -Dm644 ${./amdcp/io.github.amdcp.Daemon.conf} $out/share/dbus-1/system.d/io.github.amdcp.Daemon.conf
       install -Dm644 ${./amdcp/io.github.amdcp.policy} $out/share/polkit-1/actions/io.github.amdcp.policy
     '';
   in {
     security.polkit.enable = true;
     services.dbus.packages = [ amdcpFiles ];
     environment.systemPackages = [ amdcpFiles pkgs.ryzenadj ];

     systemd.services.amdcp-daemon = {
       description = "AMD Control Panel daemon";
       after = [ "dbus.service" ];
       wantedBy = [ "multi-user.target" ];
       path = [ pkgs.ryzenadj pkgs.systemd ];
       serviceConfig = {
         Type = "dbus";
         BusName = "io.github.amdcp.Daemon";
         ExecStart = "/opt/amdcp/bin/amdcp-daemon";
         ConfigurationDirectory = "amdcp";
         StateDirectory = "amdcp";
         Restart = "on-failure";
       };
     };
     powerManagement.resumeCommands = "systemctl try-restart amdcp-daemon.service";
   }
   ```

3. Start the GUI with `/opt/amdcp/bin/amdcp`.

### Packagers

`install.sh` doubles as a staging script: build first, then

```sh
DESTDIR="$pkgdir" PREFIX=/usr INIT=systemd ./packaging/install.sh --no-build
```

The GUI must be built with `--features tauri/custom-protocol` (or through `cargo tauri build`),
otherwise it tries to load the development server. The Arch `PKGBUILD` is a complete example.

## Run the GUI

```sh
cd app && cargo tauri dev           # development, with hot reload
cd app && cargo tauri build         # release binary + rpm/deb/AppImage in target/release/bundle
```

### Developing without installing the daemon

```sh
cargo run -p amdcp-daemon -- --session                  # unprivileged daemon on the session bus
cd app && AMDCP_SESSION=1 cargo tauri dev                # GUI talks to it
VITE_START_PAGE=graphics AMDCP_SESSION=1 cargo tauri dev # open on a given tab
VITE_START_PAGE=games VITE_OPEN_GAME=steam:413150 AMDCP_SESSION=1 cargo tauri dev  # open a game profile
```

Writes to sysfs fail with "Permission denied" in this mode, which is useful for testing error
paths. The development daemon keeps its config in `~/.config/amdcp-dev/`. If you are in LACT's
admin group (`wheel` by default), GPU changes through LACT do work in this mode.

## D-Bus API

Service `io.github.amdcp.Daemon`, object `/io/github/amdcp/Daemon`, interface `io.github.amdcp.Daemon1`.
Structured data is JSON (types in `crates/amdcp-core/src/model.rs`).

| Method | Polkit |
|---|---|
| `GetSystemInfo() → s`, `GetMetrics() → s`, `GetState() → s` | no |
| `ApplyCpu(s)`, `ResetCpu()` | `io.github.amdcp.apply` |
| `ApplyGpu(pci_slot s, config s)`, `ResetGpu(pci_slot s)` | `io.github.amdcp.apply` |
| `ApplyRyzenAdj(s)`, `ResetRyzenAdj()` | `io.github.amdcp.apply` |
| `SetPowerProfile(s)`, `SetApplyOnBoot(b)` | `io.github.amdcp.apply` |
| `SetGpuBackend(s)` (`auto`, `native`, `lact`) | `io.github.amdcp.apply` |
| `SetGameProfile(id s, profile s)`, `DeleteGameProfile(id s)`, `SetGamesEnabled(b)` | `io.github.amdcp.apply` |

```sh
busctl call io.github.amdcp.Daemon /io/github/amdcp/Daemon io.github.amdcp.Daemon1 GetMetrics
```

## Game profiles

The **Games** tab lists installed games from Steam (native and Flatpak, all library folders),
Lutris and Heroic, plus custom entries. Each game can have a profile that changes, while it runs:

- the power profile (power-profiles-daemon),
- CPU boost, EPP and maximum frequency,
- GPU performance level, workload profile, maximum core clock and power limit (primary AMD GPU),
- APU power limits (ryzenadj).

Every setting can be left at "don't change". The daemon checks processes every 2 seconds:

- Steam games, native or Proton, are recognised by `SteamAppId` in the process environment;
- other games by their folder (also inside Wine arguments such as `Z:\games\x\x.exe`) or by
  process name.

When the game exits, exactly the settings the profile changed are restored to the values they
had before it started. Only one profile is active at a time (the most recently started game).
Profiles are stored in `[games]` of `/etc/amdcp/config.toml`; the master switch is on the Games tab.

Tools that also react to games are flagged in the profile editor:

- **falcond** switches the power profile to performance for games it has a profile for, including
  every Proton game through its global `Proton` profile, so it can override a game profile's power
  profile;
- **GameMode** sets the CPU governor (`desiredgov`, `performance` by default), which fixes EPP, and
  optionally the GPU performance level.

## Working with other tools

amdcp detects tools that manage the same hardware and either works through them or tells you
when they will fight over a setting (Settings → Integrations).

| Tool | What amdcp does |
|---|---|
| **LACT** | GPU settings are written through LACT's API (`/run/lactd.sock`) and stored in LACT's config, so both GUIs show the same values and only LACT re-applies them. LACT's other settings (fan curves, profiles) are preserved. |
| **power-profiles-daemon / tuned-ppd** | Power profile changes go through their D-Bus API and stay in sync with the desktop's power menu. |
| **system76-power** | Profile changes use the power-profiles-daemon-compatible API it provides. |
| **falcond, GameMode** | Compatible; they act only during games and are flagged in game profiles (see above). GameMode's live state is shown on the Games tab. |
| **PowerStation** | Compatible: it only changes settings when one of its clients asks. Power limits saved in amdcp are re-applied periodically. |
| **asusctl (asusd), CoolerControl** | Compatible: they manage the platform profile and fans, which amdcp does not touch. |
| **CoreCtrl, TuxClocker, radeon-profile, amdgpu-clocks** | Reported as a conflict: they write GPU settings and offer no API amdcp could use. |
| **Handheld Daemon (hhd)** | Reported as a conflict: it applies its own TDP limits. |
| **TLP, auto-cpufreq, TuneD (without tuned-ppd)** | Reported as a conflict: they also set the CPU governor/EPP. |

The GPU backend is `auto` by default (LACT when `lactd` is reachable, otherwise built-in sysfs) and
can be forced to `native` or `lact` in Settings, or via `[integrations] gpu_backend` in
`/etc/amdcp/config.toml`.

## Tests

```sh
cargo test --workspace
cd app && npm run check
```
