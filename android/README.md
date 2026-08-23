# Android build

Build the Battleship **client** as an Android APK using [Dioxus 0.7](https://dioxuslabs.com/) mobile support. The game **server** still runs separately on a PC or Linux host; the phone connects over Wi‑Fi using `ws://<server-ip>:8080/ws`.

## Prerequisites

On this machine (already set up):

- Android Studio (snap) with SDK at `~/Android/Sdk`
- Dioxus CLI (`dx`) — same install as the main [README](../README.md)
- Rust stable

One-time setup from the project root:

```bash
chmod +x android/*.sh android/lib/*.sh
./android/setup.sh
```

`setup.sh` checks `ANDROID_HOME`, `JAVA_HOME`, and `NDK_HOME`, then installs the Rust Android targets.

### Android Studio components

In **SDK Manager**, ensure these are installed:

- Android SDK Platform **API 35** (Android 15)
- Android SDK Build-Tools
- Android SDK Platform-Tools
- NDK (Side by side)

Create an Android Virtual Device (AVD) in **Device Manager**, or connect a physical phone with USB debugging enabled.

## Quick start

Terminal 1 — game server (same as desktop):

```bash
cargo run -p battleship-server
```

Terminal 2 — build and install the APK:

```bash
./android/build.sh
./android/install.sh
```

On the phone, open **Battleship**, enter your name, and set the server IP to your PC’s LAN address (e.g. `192.168.1.10`), port `8080`. Do **not** use `127.0.0.1` on a physical device unless you use `adb reverse` (see below).

## Scripts

| Script | Purpose |
|--------|---------|
| `env.sh` | Export `ANDROID_HOME`, `JAVA_HOME`, `NDK_HOME` (source manually if needed) |
| `setup.sh` | Verify toolchain and install Rust Android targets |
| `build.sh` | Build **arm64** debug APK for physical phones → `android/dist/battleship-debug.apk` |
| `build.sh --emulator` | Build **x86_64** APK for the Android emulator |
| `build.sh --release` | Build signed arm64 release APK |
| `serve.sh` | `dx serve --android` for development with hot reload |
| `install.sh` | Install the latest APK from `android/dist/` via `adb` |

All scripts auto-detect the Android Studio snap JDK at `/snap/android-studio/current/jbr` and SDK at `~/Android/Sdk`.

## Development workflow

With an emulator running or a device connected:

```bash
adb devices          # should list a device
./android/serve.sh   # builds, installs, and watches for changes
```

For a USB-connected phone talking to a server on the same PC without Wi‑Fi routing:

```bash
adb reverse tcp:8080 tcp:8080
```

Then use `127.0.0.1` and port `8080` in the app lobby.

## Project layout

```
android/
  README.md           # this file
  env.sh              # SDK / Java environment
  setup.sh            # one-time prerequisite check
  build.sh            # produce APK in dist/
  serve.sh            # dev loop on device/emulator
  install.sh          # adb install
  lib/common.sh       # shared build helpers
  res/xml/
    network_security_config.xml   # allow ws:// to LAN servers
  dist/               # built APKs (gitignored)
```

Client Android settings live in [`crates/client/Dioxus.toml`](../crates/client/Dioxus.toml) (`[android]`, cleartext traffic for WebSockets).

## Connecting two players

1. Run the server on a machine reachable from both phones (LAN IP, port open in firewall).
2. Install the APK on two devices (or one phone + one desktop client).
3. Both clients use the same server IP and port; create/join a game as on desktop.

## Troubleshooting

**`JAVA_HOME is not set`** — Android Studio is installed via snap on this machine; scripts use `/snap/android-studio/current/jbr`. If you use a different install, set `JAVA_HOME` before building.

**`NDK_HOME is not set`** — Install **NDK (Side by side)** in Android Studio → SDK Manager.

**Cannot connect to server** — Use the host’s LAN IP, not `127.0.0.1`. Confirm the server log shows `0.0.0.0:8080` and the firewall allows inbound TCP on that port.

**WebSocket fails on device** — The build script patches `network_security_config.xml` so plain `ws://` works to local network hosts (Dioxus defaults only allow cleartext to localhost).

**No device for `adb`** — Start an AVD in Android Studio or enable USB debugging on a phone and accept the RSA prompt.

**App not compatible on a physical phone** — The APK was likely built for the emulator (`x86_64`) while the phone needs `arm64-v8a`. Rebuild for phones (disconnect the emulator first, or pass no emulator flag):

```bash
./android/build.sh
./android/install.sh
```

Use `./android/build.sh --emulator` only when installing on an x86_64 AVD.

**`INSTALL_PARSE_FAILED_NO_CERTIFICATES`** — The release APK was unsigned. Rebuild with `./android/build.sh --release`; release builds are now signed with the Android debug keystore for local `adb` install. Or install the debug APK instead: `./android/install.sh` (uses `battleship-debug.apk`).

**Release signing** — Local release builds are signed with `~/.android/debug.keystore` so they install over USB. For Play Store distribution, configure `[android.signing]` in `Dioxus.toml` with your own release keystore.

## Manual build (without scripts)

```bash
source android/env.sh
cd crates/client
dx build --android --release
# Patch LAN ws:// support, then rebuild APK:
APP_DIR=../../target/dx/battleship-client/release/android/app
cp ../../android/res/xml/network_security_config.xml \
   "$APP_DIR/app/src/main/res/xml/network_security_config.xml"
(cd "$APP_DIR" && ./gradlew assembleRelease)
```

Or bundle directly:

```bash
dx bundle --android --release --package-types apk --out-dir ../../android/dist
```

Then apply the same network config patch and re-run Gradle if you need LAN WebSocket access.
