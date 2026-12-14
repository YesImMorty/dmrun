# Cross-Distro Linux Runtime & NixOS Packaging Notes

## 1. Never Bundle Core Host Driver / libc Libraries

Linux desktop graphics and C runtime libraries are tightly coupled to the running kernel,
Mesa/NVIDIA driver stack, and host dynamic loader. **Never** bundle any of the following
inside `.run`, `.deb`, `.rpm`, or `.AppImage` packages:

- `libc.so.6`, `libm.so.6`, `libdl.so.2`, `libpthread.so.0`, `librt.so.1`, `ld-linux-x86-64.so.2`
- `libvulkan.so.1`, `libGL.so.1`, `libEGL.so.1`, `libGLX.so.0`, `libdrm.so.2`, `libgbm.so.1`
- `libwayland-client.so.0`, `libX11.so.6`

Instead:
- `.deb` / `.rpm` / Arch `PKGBUILD` declare native distro dependencies (`gtk3`, `webkit2gtk-4.1`, `alsa-lib`, `xdg-utils`).
- `.run` detects `/etc/os-release` and checks `ldd` at install/launch time, printing the exact one-line distro install command (`apt` / `dnf` / `pacman` / `zypper` / `apk`) whenever a system GUI/audio library is missing.

## 2. NixOS Runtime Compatibility

For x86-64 NixOS without `nix-ld`, use the [pinned portable client package](../../../nix/portable-client.md).
It configures the ELF loader for the launcher, WebView host and game engine together.
The launcher alone may start with a direct loader while Studio playtesting fails to start the engine.

On **NixOS**, start the client with `dmrun-client-launcher.sh` or `run-dmrun-client.sh`.

1. The launcher discovers installed 64-bit graphics libraries under `/run/opengl-driver/lib` and `/nix/store`. If dependencies are missing it also looks for ALSA and the GTK, GLib and Cairo libraries used by WebKitGTK 4.1. Existing `LD_LIBRARY_PATH` entries keep priority. Install the relevant Nix packages first. The launcher only locates libraries already present.
2. On x86-64 the launcher can use `nix-ld` or call the host glibc loader directly if `/lib64/ld-linux-x86-64.so.2` is absent. Run `./dmrun-client-launcher.sh --version` to check the effective launch environment before upgrading.
3. Never keep `/nix/store/*-glibc-*/lib` in `DT_RUNPATH` once `PT_INTERP` is set to `/lib64/ld-linux-x86-64.so.2` (`lib-elf.sh` strips `*-glibc-*` entries automatically).

## 3. Public Multi-Distro Release Builds (glibc Baseline)

Dynamic ELF binaries inherit the `GLIBC_2.xx` symbol ceiling of the build machine's glibc:
- A binary compiled on a bleeding-edge host (e.g. NixOS unstable / Arch with glibc 2.40+) will run on distros with an equal or newer glibc.
- For **public multi-distro releases** targeting Ubuntu 22.04 LTS / Debian 12 / RHEL 9 / SteamOS / Arch simultaneously, build `dist/client-linux/dmrun-client-linux-x86_64/` inside an older LTS baseline container (e.g. Debian 12 `bookworm` / glibc 2.36 or Ubuntu 22.04 `jammy` / glibc 2.35), then run `tools/build-installer-linux.sh --source <dir>` to produce universal `.run`, `.deb`, `.rpm`, `AppImage`, and Arch `PKGBUILD` artifacts.
