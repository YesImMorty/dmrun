{
  lib,
  rustPlatform,
  pkg-config,
  wrapGAppsHook3,
  makeWrapper,
  python3,
  gtk3,
  webkitgtk_4_1,
  libsoup_3,
  glib,
  glib-networking,
  gsettings-desktop-schemas,
  gst_all_1,
  cairo,
  gdk-pixbuf,
  pango,
  atk,
  alsa-lib,
  vulkan-loader,
  libglvnd,
  wayland,
  libxkbcommon,
  libx11,
  libxcursor,
  libxi,
  libxrandr,
  libxcb,
  xdg-utils,
  bubblewrap,
  xdg-dbus-proxy,
  source ? ../.,
  enableWebview ? true,
  enableAudio ? true,
  dmrunEngine ? null,
}:

let
  cargoToml = builtins.fromTOML (builtins.readFile "${source}/native-client/Cargo.toml");

  runtimeLibs = [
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
  ++ lib.optional enableAudio alsa-lib;

  runtimeTools = [
    xdg-utils
  ]
  ++ lib.optionals enableWebview [
    glib.bin
    bubblewrap
    xdg-dbus-proxy
  ];

  gstPlugins = lib.optionals enableWebview [
    gst_all_1.gstreamer
    gst_all_1.gst-plugins-base
    gst_all_1.gst-plugins-good
    gst_all_1.gst-plugins-bad
    gst_all_1.gst-libav
  ];

  gstPluginPath = lib.makeSearchPath "lib/gstreamer-1.0" gstPlugins;
in
rustPlatform.buildRustPackage {
  pname = "dmrun-client";
  version = cargoToml.package.version;

  src = source;
  cargoRoot = "native-client";
  buildAndTestSubdir = "native-client";
  cargoLock.lockFile = "${source}/native-client/Cargo.lock";

  # Drop the repo's local fast-linker.sh / split-debuginfo cargo config so
  # nixpkgs' vendored config and stdenv linker wrapper are used in the sandbox.
  postPatch = ''
    rm -f .cargo/config.toml
  '';

  buildNoDefaultFeatures = true;
  buildFeatures = lib.optional enableWebview "webview" ++ lib.optional enableAudio "audio";

  cargoBuildFlags = [
    "--bin"
    "dmrun-client"
    "--bin"
    "dmrun-webview-host"
  ];

  # GUI/WebView/audio tests are not suited to the headless Nix sandbox and
  # release builds use thin LTO + codegen-units=1.
  doCheck = false;

  # Manually invoke makeWrapper in postFixup with gappsWrapperArgs so only the
  # public $out/bin/dmrun-client entrypoint is wrapped while keeping real
  # binaries alongside their sibling assets/ directory in libexec/.
  dontWrapGApps = true;

  nativeBuildInputs = [
    pkg-config
    makeWrapper
    python3
  ]
  ++ lib.optional enableWebview wrapGAppsHook3;

  buildInputs =
    lib.optionals enableWebview [
      gtk3
      webkitgtk_4_1
      libsoup_3
      glib
      glib-networking
      gsettings-desktop-schemas
      cairo
      gdk-pixbuf
      pango
      atk
    ]
    ++ gstPlugins
    ++ lib.optional enableAudio alsa-lib;

  postInstall = ''
        mkdir -p \
          "$out/libexec/dmrun-client/assets" \
          "$out/share/dmrun-client" \
          "$out/share/applications" \
          "$out/share/icons/hicolor/1024x1024/apps" \
          "$out/share/metainfo"

        mv "$out/bin/dmrun-client" "$out/libexec/dmrun-client/dmrun-client"
        if [ -f "$out/bin/dmrun-webview-host" ]; then
          mv "$out/bin/dmrun-webview-host" "$out/libexec/dmrun-client/dmrun-webview-host"
        fi

        install -m 0644 native-client/assets/app-icon.png \
          "$out/libexec/dmrun-client/assets/app-icon.png"
        install -m 0644 native-client/assets/hero-station.png \
          "$out/libexec/dmrun-client/assets/hero-station.png"

        if [ -d studio/dist ]; then
          mkdir -p "$out/share/dmrun-client/studio/dist"
          cp -a studio/dist/. "$out/share/dmrun-client/studio/dist/"
        fi

        if [ -f tools/installers/linux/make-icons.py ]; then
          python3 tools/installers/linux/make-icons.py \
            native-client/assets/app-icon.png \
            "$out/share/icons/hicolor" \
            --name dmrun-client \
            --sizes 32,48,64,128,256 \
            --include-original
        else
          install -m 0644 native-client/assets/app-icon.png \
            "$out/share/icons/hicolor/1024x1024/apps/dmrun-client.png"
        fi

        if [ -f tools/installers/linux/io.dmrun.Client.appdata.xml ]; then
          install -m 0644 tools/installers/linux/io.dmrun.Client.appdata.xml \
            "$out/share/metainfo/io.dmrun.Client.appdata.xml"
        fi

        cat > "$out/share/applications/dmrun-client.desktop" <<'EOF'
    [Desktop Entry]
    Type=Application
    Version=1.0
    Name=DMRun Client
    Name[zh_CN]=DMRun 客户端
    GenericName=Space Station 13 Client
    GenericName[zh_CN]=13 号空间站客户端
    Comment=Cross-platform Vulkan / wgpu desktop client for DMRun & SS13
    Comment[zh_CN]=DMRun / SS13 跨平台桌面客户端（支持 dmrun:// 与 dmruns:// 协议）
    Exec=dmrun-client %u
    Icon=dmrun-client
    Terminal=false
    Categories=Game;
    Keywords=SS13;Space Station 13;BYOND;DMRun;
    MimeType=x-scheme-handler/dmrun;x-scheme-handler/dmruns;
    StartupNotify=true
    StartupWMClass=dmrun-client
    EOF
  '';

  postFixup = ''
    wrapperArgs=(
      --prefix LD_LIBRARY_PATH : "${lib.makeLibraryPath runtimeLibs}:/run/opengl-driver/lib"
      --prefix PATH : "${lib.makeBinPath runtimeTools}"
      --set-default DMRUN_CLIENT_HOME "$out/share/dmrun-client"
      --set-default DMRUN_STUDIO_WEB_DIR "$out/share/dmrun-client/studio/dist"
    )
    ${lib.optionalString enableWebview ''
      wrapperArgs+=(
        "''${gappsWrapperArgs[@]}"
        --prefix GST_PLUGIN_SYSTEM_PATH_1_0 : "${gstPluginPath}"
      )
    ''}
    ${lib.optionalString (dmrunEngine != null) ''
      wrapperArgs+=(--set-default DMRUN_BIN "${lib.getExe dmrunEngine}")
    ''}
    makeWrapper "$out/libexec/dmrun-client/dmrun-client" "$out/bin/dmrun-client" \
      "''${wrapperArgs[@]}"
  '';

  meta = {
    description = "Cross-platform native Rust desktop client for DMRun / Space Station 13";
    homepage = "https://github.com/sernseek/dmrun";
    license = lib.licenses.mit;
    mainProgram = "dmrun-client";
    platforms = lib.platforms.linux;
  };
}
