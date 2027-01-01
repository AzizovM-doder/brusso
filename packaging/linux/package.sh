#!/bin/bash
# Turns a built Brusso binary into a .deb and an .rpm.
#
#   package.sh <binary> <version> <release> <outdir>
#
# Needs dpkg-dev and rpm. Build the binary on the oldest distribution the
# packages should run on (CI uses Debian 12).
set -euo pipefail

binary=$(realpath "$1")
version=$2
release=$3
mkdir -p "$4"
out=$(realpath "$4")
root=$(realpath "$(dirname "$0")/../..")

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
stage=$work/stage

install -Dm755 "$binary" "$stage/usr/bin/brusso"
install -Dm644 "$root/packaging/linux/brusso.desktop" "$stage/usr/share/applications/brusso.desktop"
install -Dm644 "$root/packaging/brusso.svg" "$stage/usr/share/icons/hicolor/scalable/apps/brusso.svg"
install -Dm644 "$root/THIRD_PARTY_NOTICES.md" "$stage/usr/share/doc/brusso/THIRD_PARTY_NOTICES.md"
install -Dm644 "$root/crates/brusso-ui/assets/fonts/OFL.txt" "$stage/usr/share/doc/brusso/Inter-OFL.txt"
for licence in "$root"/crates/brusso-script/vendor/*.LICENSE; do
    install -Dm644 "$licence" "$stage/usr/share/doc/brusso/$(basename "$licence")"
done

# .deb: linked libraries are read from the binary. Vulkan, Wayland and
# xkbcommon-x11 may be loaded at run time, so they are named by hand.
mkdir -p "$work/shlibs/debian"
printf 'Source: brusso\n\nPackage: brusso\nArchitecture: amd64\n' > "$work/shlibs/debian/control"
linked=$(cd "$work/shlibs" && dpkg-shlibdeps -O "$stage/usr/bin/brusso" | sed -n 's/^shlibs:Depends=//p')
test -n "$linked"

cp -a "$stage" "$work/deb"
mkdir "$work/deb/DEBIAN"
cat > "$work/deb/DEBIAN/control" <<CONTROL
Package: brusso
Version: $version-$release
Architecture: amd64
Maintainer: AzizovM-doder <AzizovM-doder@users.noreply.github.com>
Installed-Size: $(du -ks "$stage" | cut -f1)
Depends: $linked, libvulkan1, libwayland-client0, libxkbcommon-x11-0
Recommends: mesa-vulkan-drivers, xdg-desktop-portal, git
Section: devel
Priority: optional
Homepage: https://github.com/AzizovM-doder/brusso
Description: API client for Bruno collections
 A native desktop API client that reads and writes Bruno collections.
CONTROL
dpkg-deb --root-owner-group --build "$work/deb" "$out/brusso_${version}-${release}_amd64.deb"

# .rpm: rpmbuild reads the linked libraries from the binary itself.
cat > "$work/brusso.spec" <<SPEC
%global debug_package %{nil}
%global __strip /bin/true
%global _build_id_links none

Name:       brusso
Version:    $version
Release:    $release
Summary:    API client for Bruno collections
License:    LicenseRef-NotSpecified
URL:        https://github.com/AzizovM-doder/brusso
Requires:   libvulkan.so.1()(64bit)
Requires:   libwayland-client.so.0()(64bit)
Requires:   libxkbcommon-x11.so.0()(64bit)
Recommends: mesa-vulkan-drivers
Recommends: xdg-desktop-portal
Recommends: git

%description
A native desktop API client that reads and writes Bruno collections.

%install
cp -a "$stage/." %{buildroot}/

%files
/usr/bin/brusso
/usr/share/applications/brusso.desktop
/usr/share/icons/hicolor/scalable/apps/brusso.svg
/usr/share/doc/brusso
SPEC
rpmbuild -bb "$work/brusso.spec" --target x86_64 \
    --define "_topdir $work/rpmbuild" --define "_rpmdir $out" \
    --define "_rpmfilename %%{NAME}-%%{VERSION}-%%{RELEASE}.%%{ARCH}.rpm"
