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

On **NixOS**, graphics drivers and shared libraries live in `/run/opengl-driver/lib` and `/nix/store/*` rather than `/usr/lib`:

1. `run-dmrun-client.sh` automatically discovers 64-bit (`ELFCLASS64`) Vulkan, EGL/GL, Wayland, X11, and xkbcommon directories under `/run/opengl-driver/lib` and `/nix/store` and prepends them to `LD_LIBRARY_PATH`.
2. When `dmrun-client` is normalized with standard FHS `PT_INTERP` (`/lib64/ld-linux-x86-64.so.2`):
   - On NixOS with `programs.nix-ld.enable = true`: runs directly via `nix-ld`.
   - On NixOS without `nix-ld`: the installed cross-distro wrapper detects that `/lib64/ld-linux-x86-64.so.2` is absent and invokes the host NixOS glibc `ld-linux-x86-64.so.2` directly so the client still launches cleanly.
3. Never keep `/nix/store/*-glibc-*/lib` in `DT_RUNPATH` once `PT_INTERP` is set to `/lib64/ld-linux-x86-64.so.2` (`lib-elf.sh` strips `*-glibc-*` entries automatically).

## 3. Public Multi-Distro Release Builds (glibc Baseline)

Dynamic ELF binaries inherit the `GLIBC_2.xx` symbol ceiling of the build machine's glibc:
- A binary compiled on a bleeding-edge host (e.g. NixOS unstable / Arch with glibc 2.40+) will run on distros with an equal or newer glibc.
- For **public multi-distro releases** targeting Ubuntu 22.04 LTS / Debian 12 / RHEL 9 / SteamOS / Arch simultaneously, build `dist/client-linux/dmrun-client-linux-x86_64/` inside an older LTS baseline container (e.g. Debian 12 `bookworm` / glibc 2.36 or Ubuntu 22.04 `jammy` / glibc 2.35), then run `tools/build-installer-linux.sh --source <dir>` to produce universal `.run`, `.deb`, `.rpm`, `AppImage`, and Arch `PKGBUILD` artifacts.
