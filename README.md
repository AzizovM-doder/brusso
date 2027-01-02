<div align="center">

<a href="https://brusso.vercel.app"><img src="docs/media/banner.png" alt="Brusso: a native API client built with Rust" width="100%"></a>

### A desktop API client for `.bru` and OpenCollection YAML. No Electron, no account.

[**Download**](#download) &nbsp;·&nbsp; [**Website**](https://brusso.vercel.app) &nbsp;·&nbsp; [**Guide**](docs/GUIDE.md) &nbsp;·&nbsp; [**Compare with Bruno**](#compared-with-bruno)

<img src="website/public/logos/fedora.svg" width="18" height="18" alt=""> Fedora &nbsp; <img src="website/public/logos/debian.svg" width="18" height="18" alt=""> Debian 12+ &nbsp; <img src="website/public/logos/ubuntu.svg" width="18" height="18" alt=""> Ubuntu 24.04+

</div>

<br>

<img src="docs/media/features.png" alt="Every request type, your own .bru and YAML files, Git, tests and CI, mock server and terminal" width="100%">

## See it

<img src="docs/media/shot-light.png" alt="A GET request and its JSON response" width="100%">

<table>
<tr>
<td width="50%"><img src="docs/media/shot-graphql.png" alt="GraphQL suggestions while typing"></td>
<td width="50%"><img src="docs/media/shot-environments.png" alt="Environment variables editor"></td>
</tr>
<tr>
<td align="center"><sub>GraphQL suggestions from the server's schema</sub></td>
<td align="center"><sub>Environments and variables</sub></td>
</tr>
</table>

## Download

The Linux packages (x86_64 only: Fedora, Debian 12+, Ubuntu 24.04+) come from our own signed repository.

**Fedora**

```bash
sudo curl -fsSLo /etc/yum.repos.d/brusso.repo https://azizovm-doder.github.io/brusso/rpm/brusso.repo
sudo dnf install brusso
```

**Debian / Ubuntu**

```bash
sudo curl -fsSLo /etc/apt/sources.list.d/brusso.sources https://azizovm-doder.github.io/brusso/deb/brusso.sources
sudo apt update && sudo apt install brusso
```

Details: [packaging/linux/README.md](packaging/linux/README.md).

**macOS and Windows:** CI builds and tests them, but there is no published download yet.

## Build from source

Rust 1.94.1 or newer is required (the Anthropic SDK needs it). Tested only with Rust 1.100 on Ubuntu 24.04.

Ubuntu / Debian:

```bash
sudo apt install build-essential pkg-config cmake libxkbcommon-dev \
  libxkbcommon-x11-dev libwayland-dev libx11-xcb-dev libxcb1-dev \
  libfontconfig-dev libfreetype-dev libvulkan1 mesa-vulkan-drivers
```

Fedora (package names not tested):

```bash
sudo dnf install gcc gcc-c++ pkgconf-pkg-config cmake libxkbcommon-devel \
  libxkbcommon-x11-devel wayland-devel libxcb-devel libX11-devel \
  fontconfig-devel freetype-devel vulkan-loader mesa-vulkan-drivers
```

Build and open:

```bash
cargo build --release -p brusso-ui
./target/release/brusso examples/demo-collection
```

The first build took about 8 minutes on 4 cores. If you run out of RAM,
add `-j 2`.

To add it to the applications menu (without `sudo`, in your own home folder):

```bash
./install.sh            # install or update
./install.sh uninstall  # remove
```

To try it out, select the `demo` environment (top right). It sends to
`jsonplaceholder.typicode.com`, which is a public test server.

## Compared with Bruno

Brusso is not a 1:1 copy yet. Most of Bruno's screens exist, but **none is confirmed pixel for pixel**.

| Area | Code | Partial | Missing | Present |
|---|--:|--:|--:|---|
| Shell | 6 | 0 | 3 | `█████████████░░░░░░░` 67% |
| Tabs and request | 3 | 8 | 0 | `████████████████████` 100% |
| Response | 3 | 5 | 0 | `████████████████████` 100% |
| Screens and dialogs | 2 | 11 | 2 | `█████████████████░░░` 87% |
| **Total** | **14** | **24** | **5** | `██████████████████░░` 88% |

Part by part: [docs/PARITY.md](docs/PARITY.md).

## Good to know

- Scripts and Apps in a collection you did not write can send your variables and secrets elsewhere. Read them first.
- Secret variables are saved on your computer **without encryption**.
- The secret managers and the AI assistant have not been tested with real accounts.

Everything else is in the [guide](docs/GUIDE.md): requests, auth, import and export, protocols, Git, `brusso run`, shortcuts.

---

<sub>Brusso is an independent project, not affiliated with or endorsed by Bruno. Third-party parts: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Logos belong to their owners.</sub>
