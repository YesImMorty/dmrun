# Cross-distro RPM spec for DMRun Native Desktop Client (Fedora / RHEL / Rocky / Alma / openSUSE).
#
# Built automatically by tools/installers/linux/build-rpm.sh, or standalone via:
#   rpmbuild -bb tools/installers/linux/dmrun-client.spec \
#     --define "_dmrun_version 0.1.0" \
#     --define "_dmrun_stage /path/to/staged/root"

%{!?_dmrun_version:%define _dmrun_version 0.1.0}
%{!?_dmrun_release:%define _dmrun_release 1}
%{!?_dmrun_stage:%define _dmrun_stage %{_builddir}/dmrun-stage}

%global debug_package %{nil}
# Ship the already finalized payload verbatim. Distribution-specific buildroot
# scripts may strip binaries, rewrite shebangs or byte-compile Python helpers.
%global __os_install_post %{nil}

Name:           dmrun-client
Version:        %{_dmrun_version}
Release:        %{_dmrun_release}%{?dist}
Summary:        Cross-platform desktop client for DMRun & Space Station 13
License:        MIT
URL:            https://github.com/sernseek/dmrun

# Disable automatic build-host dependency scraping so cross-host builds (e.g. NixOS)
# never emit host-specific store paths; declare standard cross-RPM library SONAMEs instead.
AutoReqProv:    no
Requires:       libgtk-3.so.0()(64bit)
Requires:       libwebkit2gtk-4.1.so.0()(64bit)
Requires:       libasound.so.2()(64bit)
Requires:       xdg-utils
Recommends:     hicolor-icon-theme

%description
DMRun Client is a hardware-accelerated Rust desktop client for DMRun and
Space Station 13 worlds featuring Vulkan/OpenGL 2D rendering, optional
2D Radiance Cascades global illumination, unified WebView TGUI integration,
spatial audio, optional local DMRun engine & Studio web UI (bin/dmrun and
studio/dist), and system-wide dmrun:// & dmruns:// URI protocol handlers.

%prep
# Payload is pre-staged by tools/installers/linux/build-rpm.sh into %{_dmrun_stage}.

%build
# Prebuilt release ELF binary staged in %{_dmrun_stage}.

%install
rm -rf %{buildroot}
mkdir -p %{buildroot}
cp -a "%{_dmrun_stage}/." %{buildroot}/

%check
cd "%{buildroot}/opt/dmrun-client"
if [ -f SHA256SUMS ]; then
    sha256sum -c --quiet SHA256SUMS
fi

%post
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q /usr/share/applications || :
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1 && [ -d /usr/share/icons/hicolor ]; then
    gtk-update-icon-cache -q -f -t /usr/share/icons/hicolor || :
fi
mkdir -p /etc/xdg
MIME_FILE="/etc/xdg/mimeapps.list"
if [ ! -f "$MIME_FILE" ]; then
    printf '[Default Applications]\nx-scheme-handler/dmrun=dmrun-client.desktop\nx-scheme-handler/dmruns=dmrun-client.desktop\n' > "$MIME_FILE"
elif ! grep -q '^x-scheme-handler/dmrun=' "$MIME_FILE" 2>/dev/null; then
    if grep -q '^\[Default Applications\]' "$MIME_FILE" 2>/dev/null; then
        awk '/^\[Default Applications\]/{print; print "x-scheme-handler/dmrun=dmrun-client.desktop"; print "x-scheme-handler/dmruns=dmrun-client.desktop"; next}1' "$MIME_FILE" > "${MIME_FILE}.tmp" && mv -f "${MIME_FILE}.tmp" "$MIME_FILE"
    else
        printf '\n[Default Applications]\nx-scheme-handler/dmrun=dmrun-client.desktop\nx-scheme-handler/dmruns=dmrun-client.desktop\n' >> "$MIME_FILE"
    fi
fi

%postun
if [ "$1" -eq 0 ]; then
    MIME_FILE="/etc/xdg/mimeapps.list"
    if [ -f "$MIME_FILE" ]; then
        grep -v -E '^x-scheme-handler/dmruns?=dmrun-client\.desktop$' "$MIME_FILE" > "${MIME_FILE}.tmp" || :
        mv -f "${MIME_FILE}.tmp" "$MIME_FILE"
    fi
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database -q /usr/share/applications || :
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1 && [ -d /usr/share/icons/hicolor ]; then
        gtk-update-icon-cache -q -f -t /usr/share/icons/hicolor || :
    fi
fi

%files
%defattr(-,root,root,-)
/opt/dmrun-client
/usr/bin/dmrun-client
%config(noreplace) /etc/profile.d/dmrun-client.sh
/usr/share/applications/dmrun-client.desktop
/usr/share/icons/hicolor/*/apps/dmrun-client.png
/usr/share/metainfo/io.dmrun.Client.appdata.xml

%changelog
* Wed Dec 09 2026 DMRun Project <maintainers@dmrun.org> - 0.1.0-1
- Initial cross-distro RPM package with desktop icons, /etc/profile.d env, and dmrun:// handlers.
