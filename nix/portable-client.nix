# Optional binary package. See portable-client.md for offline use.
{
  pkgs ? import <nixpkgs> { },
  archive ? null,
  url ? "https://dmrun.org/releases/v0.1.22/dmrun-client-linux-x86_64.tar.gz",
  sha256 ? "3fbc913c55b6a7ac450a10ad8419f43f8465f073a8d2365f98708a09db45c472",
}:
let
  inherit (pkgs) lib;
  version = "0.1.22";
  src =
    if archive != null then
      builtins.path {
        path = /. + (toString archive);
        name = "dmrun-client.tar.gz";
        recursive = false;
      }
    else if url != null && lib.hasPrefix "https://" url then
      pkgs.fetchurl { inherit url sha256; }
    else
      throw "Provide an absolute archive path or an HTTPS release URL";
  loader = pkgs.stdenv.cc.bintools.dynamicLinker;
  engineLibs = lib.makeLibraryPath [ pkgs.stdenv.cc.cc.lib ];
  guiLibs = lib.makeLibraryPath (
    with pkgs;
    [
      gtk3
      glib
      cairo
      webkitgtk_4_1
      libsoup_3
      alsa-lib
      vulkan-loader
      libglvnd
      wayland
      libxkbcommon
      libx11
      libxcursor
      libxi
      libxrandr
      libxcb
    ]
  );
  tools = lib.makeBinPath (
    with pkgs;
    [
      coreutils
      xdg-utils
      bubblewrap
      xdg-dbus-proxy
    ]
  );
  schemas = lib.concatMapStringsSep ":" (p: "${p}/share/gsettings-schemas/${p.name}") [
    pkgs.gtk3
    pkgs.gsettings-desktop-schemas
  ];
  gstPluginPath = lib.makeSearchPath "lib/gstreamer-1.0" (
    with pkgs.gst_all_1;
    [
      gstreamer
      gst-plugins-base
      gst-plugins-good
      gst-plugins-bad
      gst-libav
    ]
  );
in
assert lib.assertMsg (pkgs.stdenv.hostPlatform.system == "x86_64-linux") "Expected x86_64-linux";
assert lib.assertMsg (
  builtins.isString sha256 && builtins.match "[0-9a-f]{64}" sha256 != null
) "Provide the published lowercase hex SHA-256";
pkgs.runCommand "dmrun-client-portable-${version}"
  {
    nativeBuildInputs = [
      pkgs.patchelf
      pkgs.makeWrapper
    ];
    meta.mainProgram = "dmrun-client";
  }
  ''
    echo "${sha256}  ${src}" | sha256sum -c -
    root="$out/libexec/dmrun-client"
    mkdir -p "$root" "$out/bin"
    cd "$root"
    tar -xzf "${src}"
    sha256sum --quiet -c SHA256SUMS
    grep -Fq '"version": "${version}"' manifest.json
    test -s studio/dist/index.html
    mv share "$out/"
    rm SHA256SUMS manifest.json bin/nix-runtime.sh

    for bin in bin/dmrun bin/dmrun-client bin/dmrun-webview-host; do
      libs="${engineLibs}"
      if [[ "$bin" != bin/dmrun ]]; then
        libs="$libs:${guiLibs}:/run/opengl-driver/lib"
      fi
      patchelf --set-interpreter "${loader}" --set-rpath "$libs" "$bin"
      test "$(patchelf --print-interpreter "$bin")" = "${loader}"
    done

    # Keep the upstream GPU flags, bypass runtime scans of unrelated store paths.
    substituteInPlace run-dmrun-client.sh \
      --replace-fail '#!/usr/bin/env bash' '#!${pkgs.runtimeShell}' \
      --replace-fail 'source "$SCRIPT_DIR/bin/nix-runtime.sh"' ':'
    makeWrapper "$root/run-dmrun-client.sh" "$out/bin/dmrun-client" \
      --prefix PATH : "${tools}" \
      --prefix XDG_DATA_DIRS : "${schemas}" \
      --prefix GIO_EXTRA_MODULES : "${pkgs.glib-networking}/lib/gio/modules" \
      --prefix GST_PLUGIN_SYSTEM_PATH_1_0 : "${gstPluginPath}" \
      --set DMRUN_CLIENT_HOME "$root" \
      --set DMRUN_STUDIO_WEB_DIR "$root/studio/dist" \
      --set DMRUN_BIN "$root/bin/dmrun"

    bash ${./test-portable-client.sh} "$out"
  ''
