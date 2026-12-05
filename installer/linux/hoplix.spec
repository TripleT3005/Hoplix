%global debug_package %{nil}

Name: hoplix
Version: APP_VERSION
Release: 1
Summary: File transfer client for SFTP, SCP, FTP(S), WebDAV and S3
License: GPL-3.0-or-later
URL: APP_URL
Requires: libxkbcommon.so.0()(64bit)
Requires: libwayland-client.so.0()(64bit)
Requires: libX11.so.6()(64bit)
Requires: libX11-xcb.so.1()(64bit)
Requires: libXcursor.so.1()(64bit)
Requires: libXi.so.6()(64bit)
Requires: libxkbcommon-x11.so.0()(64bit)
Recommends: ca-certificates
Recommends: libEGL.so.1()(64bit)
Recommends: libwayland-egl.so.1()(64bit)

%description
Desktop app and command line tool to browse servers, transfer files with
a queue, compare and synchronize folders, and manage saved sites.

%install
cp -a %{_sourcedir}/root/. %{buildroot}/

%files
%{_bindir}/hoplix
%{_bindir}/hoplix-cli
%{_datadir}/hoplix
%{_datadir}/applications/hoplix.desktop
%{_datadir}/icons/hicolor/*/apps/hoplix.*
%dir %{_docdir}/hoplix
%license %{_docdir}/hoplix/LICENSE
%license %{_docdir}/hoplix/THIRD-PARTY-LICENSES.txt
%license %{_docdir}/hoplix/copyright
%doc %{_docdir}/hoplix/README.md
%doc %{_docdir}/hoplix/CHANGELOG.md
