#!/bin/bash
# Builds the signed apt and dnf repositories that GitHub Pages serves.
#
#   repo.sh <packages-dir> <outdir> <base-url>
#
# Signs with the only secret key in the current GnuPG keyring.
# Needs rpm, createrepo-c, apt-utils and gnupg.
set -euo pipefail

packages=$(realpath "$1")
mkdir -p "$2"
out=$(realpath "$2")
base=${3%/}

keys=$(gpg --batch --list-secret-keys --with-colons | awk -F: '$1 == "sec"' | wc -l)
if [ "$keys" -ne 1 ]; then
    echo "expected exactly one secret key, found $keys" >&2
    exit 1
fi
key=$(gpg --batch --list-secret-keys --with-colons | awk -F: '$1 == "fpr" && !seen++ { print $10 }')

gpg --batch --armor --export "$key" > "$out/brusso.asc"

# apt
mkdir -p "$out/deb/pool/main" "$out/deb/dists/stable/main/binary-amd64"
cp "$packages"/*.deb "$out/deb/pool/main/"
(
    cd "$out/deb"
    apt-ftparchive packages pool > dists/stable/main/binary-amd64/Packages
    gzip -9kf dists/stable/main/binary-amd64/Packages
    apt-ftparchive \
        -o APT::FTPArchive::Release::Origin=Brusso \
        -o APT::FTPArchive::Release::Label=Brusso \
        -o APT::FTPArchive::Release::Suite=stable \
        -o APT::FTPArchive::Release::Codename=stable \
        -o APT::FTPArchive::Release::Components=main \
        -o APT::FTPArchive::Release::Architectures=amd64 \
        release dists/stable > Release.tmp
    mv Release.tmp dists/stable/Release
    gpg --batch --yes --local-user "$key" --digest-algo SHA256 \
        --clearsign --output dists/stable/InRelease dists/stable/Release
    gpg --batch --yes --local-user "$key" --digest-algo SHA256 \
        --armor --detach-sign --output dists/stable/Release.gpg dists/stable/Release
)
# One file that holds both the source and its key.
{
    printf 'Types: deb\nURIs: %s/deb\nSuites: stable\nComponents: main\nArchitectures: amd64\nSigned-By:\n' "$base"
    sed 's/^$/./; s/^/ /' "$out/brusso.asc"
} > "$out/deb/brusso.sources"

# dnf
mkdir -p "$out/rpm"
cp "$packages"/*.rpm "$out/rpm/"
rpmsign --define "__gpg $(command -v gpg)" --define "_gpg_name $key" --define "_gpg_digest_algo sha256" --addsign "$out"/rpm/*.rpm
createrepo_c "$out/rpm"
gpg --batch --yes --local-user "$key" --digest-algo SHA256 \
    --armor --detach-sign --output "$out/rpm/repodata/repomd.xml.asc" "$out/rpm/repodata/repomd.xml"
cat > "$out/rpm/brusso.repo" <<REPO
[brusso]
name=Brusso
baseurl=$base/rpm
enabled=1
gpgcheck=1
repo_gpgcheck=1
gpgkey=$base/brusso.asc
metadata_expire=1h
REPO

cat > "$out/index.html" <<HTML
<!doctype html>
<meta charset="utf-8">
<title>Brusso packages</title>
<h1>Brusso packages</h1>
<h2>Fedora</h2>
<pre>sudo curl -fsSLo /etc/yum.repos.d/brusso.repo $base/rpm/brusso.repo
sudo dnf install brusso</pre>
<h2>Debian 12+ / Ubuntu 24.04+</h2>
<pre>sudo curl -fsSLo /etc/apt/sources.list.d/brusso.sources $base/deb/brusso.sources
sudo apt update
sudo apt install brusso</pre>
HTML
