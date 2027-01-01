#!/bin/sh
# Installs Brusso from a freshly built repository inside a clean Debian,
# Ubuntu or Fedora container. Run as root.
#
#   test-install.sh <site-dir> <base-url-the-site-was-built-for>
set -eu

site=$(cd "$1" && pwd)
base=${2%/}
local_url="file://$site"

if command -v apt-get >/dev/null; then
    sed "s|$base|$local_url|" "$site/deb/brusso.sources" > /etc/apt/sources.list.d/brusso.sources
    apt-get update
    DEBIAN_FRONTEND=noninteractive apt-get install -y brusso
else
    sed "s|$base|$local_url|g" "$site/rpm/brusso.repo" > /etc/yum.repos.d/brusso.repo
    dnf install -y brusso
fi

if ldd /usr/bin/brusso | grep 'not found'; then
    echo "brusso is missing libraries" >&2
    exit 1
fi
brusso run --help >/dev/null
test -f /usr/share/applications/brusso.desktop
echo "brusso installed and starts"
