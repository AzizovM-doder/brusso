export const REPO = "https://github.com/AzizovM-doder/brusso";
export const PACKAGES = "https://azizovm-doder.github.io/brusso";

export const FEDORA = `sudo curl -fsSLo /etc/yum.repos.d/brusso.repo ${PACKAGES}/rpm/brusso.repo
sudo dnf install brusso`;

export const DEBIAN = `sudo curl -fsSLo /etc/apt/sources.list.d/brusso.sources ${PACKAGES}/deb/brusso.sources
sudo apt update && sudo apt install brusso`;
