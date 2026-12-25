Name: muxify
Version: %{muxify_version}
Release: 1
Summary: Edit audio and subtitle tracks without re-encoding video or audio
License: LicenseRef-Muxify
URL: https://github.com/arazgray/Muxify
Source0: muxify-files.tar.gz
Requires: /usr/bin/ffmpeg, /usr/bin/ffprobe
Requires: libGL.so.1()(64bit), libEGL.so.1()(64bit), libxkbcommon.so.0()(64bit)
%global debug_package %{nil}

%description
Muxify keeps the movie's container and works with local files.

%install
mkdir -p "%{buildroot}"
tar -xzf "%{SOURCE0}" -C "%{buildroot}"

%files
%{_bindir}/muxify
%{_datadir}/applications/muxify.desktop
%{_datadir}/icons/hicolor/256x256/apps/muxify.png
%{_datadir}/icons/hicolor/scalable/apps/muxify.svg
%doc %{_datadir}/doc/muxify/README.md
